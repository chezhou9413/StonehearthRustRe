use super::{MIX_FRAMES, MIX_RATE, MIX_SAMPLES};
use std::sync::atomic::{AtomicU64, Ordering};
const RING_BUFFERS: usize = 4;
const HEADER_SIZE: u32 = std::mem::size_of::<WaveHdr>() as u32;

mod winmm {
    pub const WAVE_MAPPER: u32 = u32::MAX;
    pub const WAVE_FORMAT_PCM: u16 = 1;
    pub const CALLBACK_NULL: u32 = 0;
    pub const WHDR_DONE: u32 = 0x0000_0001;
    pub const MMSYSERR_NOERROR: u32 = 0;

    #[repr(C, packed)]
    pub struct WaveFormatEx {
        pub w_format_tag: u16,
        pub n_channels: u16,
        pub n_samples_per_sec: u32,
        pub n_avg_bytes_per_sec: u32,
        pub n_block_align: u16,
        pub w_bits_per_sample: u16,
        pub cb_size: u16,
    }

    #[repr(C)]
    pub struct WaveHdr {
        pub lp_data: *mut u8,
        pub dw_buffer_length: u32,
        pub dw_bytes_recorded: u32,
        pub dw_user: usize,
        pub dw_flags: u32,
        pub dw_loops: u32,
        pub lp_next: *mut WaveHdr,
        pub reserved: usize,
    }

    #[link(name = "winmm")]
    unsafe extern "system" {
        pub fn waveOutOpen(
            phwo: *mut isize,
            u_device_id: u32,
            pwfx: *const WaveFormatEx,
            dw_callback: usize,
            dw_instance: usize,
            fdw_open: u32,
        ) -> u32;
        pub fn waveOutPrepareHeader(hwo: isize, pwh: *mut WaveHdr, cbwh: u32) -> u32;
        pub fn waveOutUnprepareHeader(hwo: isize, pwh: *mut WaveHdr, cbwh: u32) -> u32;
        pub fn waveOutWrite(hwo: isize, pwh: *mut WaveHdr, cbwh: u32) -> u32;
        pub fn waveOutReset(hwo: isize) -> u32;
        pub fn waveOutClose(hwo: isize) -> u32;
    }
}
use winmm::*;

//区分打开设备和注册缓冲时的驱动错误。
#[derive(Debug)]
pub enum OpenError {
    Device(u32),
    Buffer(u32),
}

//驱动持有头部和音频块的指针，整个播放期间都保留固定堆地址。
pub struct Output {
    hwo: isize,
    buffers: Vec<Box<[i16; MIX_SAMPLES]>>,
    headers: Vec<Box<WaveHdr>>,
    prepared: usize,
    in_flight: [bool; RING_BUFFERS],
}

impl Output {
    //在混音线程中打开系统默认的立体声输出。
    pub fn open() -> Result<Self, OpenError> {
        let wfx = WaveFormatEx {
            w_format_tag: WAVE_FORMAT_PCM,
            n_channels: 2,
            n_samples_per_sec: MIX_RATE,
            n_avg_bytes_per_sec: MIX_RATE * 4,
            n_block_align: 4,
            w_bits_per_sample: 16,
            cb_size: 0,
        };

        let mut hwo: isize = 0;
        let open_res = unsafe { waveOutOpen(&mut hwo, WAVE_MAPPER, &wfx, 0, 0, CALLBACK_NULL) };
        if open_res != MMSYSERR_NOERROR {
            return Err(OpenError::Device(open_res));
        }

        let mut buffers: Vec<Box<[i16; MIX_SAMPLES]>> =
            (0..RING_BUFFERS).map(|_| Box::new([0i16; MIX_SAMPLES])).collect();
        let headers: Vec<Box<WaveHdr>> = buffers
            .iter_mut()
            .map(|buf| {
                Box::new(WaveHdr {
                    lp_data: buf.as_mut_ptr() as *mut u8,
                    dw_buffer_length: (MIX_SAMPLES * 2) as u32,
                    dw_bytes_recorded: 0,
                    dw_user: 0,
                    dw_flags: 0,
                    dw_loops: 0,
                    lp_next: std::ptr::null_mut(),
                    reserved: 0,
                })
            })
            .collect();
        let mut output = Self { hwo, buffers, headers, prepared: 0, in_flight: [false; RING_BUFFERS] };
        for hdr in &mut output.headers {
            let result = unsafe { waveOutPrepareHeader(hwo, hdr.as_mut(), HEADER_SIZE) };
            if result != MMSYSERR_NOERROR {
                return Err(OpenError::Buffer(result));
            }
            output.prepared += 1;
        }
        Ok(output)
    }

    //只在驱动归还缓冲后重新填充。播放时钟按已经播完的帧数更新。
    pub fn pump(&mut self, played: &AtomicU64, mut fill: impl FnMut(&mut [i16; MIX_SAMPLES])) -> Result<bool, u32> {
        let mut wrote = false;
        for i in 0..RING_BUFFERS {
            if self.in_flight[i] {
                let flags = unsafe { std::ptr::read_volatile(&raw const self.headers[i].dw_flags) };
                if flags & WHDR_DONE == 0 {
                    continue;
                }
                played.fetch_add(MIX_FRAMES as u64, Ordering::Relaxed);
                self.in_flight[i] = false;
            }
            fill(&mut self.buffers[i]);
            let code = unsafe { waveOutWrite(self.hwo, self.headers[i].as_mut(), HEADER_SIZE) };
            if code != MMSYSERR_NOERROR {
                return Err(code);
            }
            self.in_flight[i] = true;
            wrote = true;
        }
        Ok(wrote)
    }
}

impl Drop for Output {
    //先让驱动归还缓冲，再按注册数解除绑定，初始化中途失败也可释放。
    fn drop(&mut self) {
        unsafe {
            waveOutReset(self.hwo);
            for header in &mut self.headers[..self.prepared] {
                waveOutUnprepareHeader(self.hwo, header.as_mut(), HEADER_SIZE);
            }
            waveOutClose(self.hwo);
        }
    }
}
