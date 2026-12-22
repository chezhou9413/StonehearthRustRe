use std::{io::Cursor, sync::Arc};

use symphonia::core::{
    audio::{AudioBufferRef, Signal},
    codecs::{CODEC_TYPE_VORBIS, Decoder, DecoderOptions},
    errors::Error,
    formats::{FormatOptions, FormatReader},
    io::MediaSourceStream,
    meta::MetadataOptions,
    probe::Hint,
};

use super::MIX_RATE;

//打开失败直接返回，播放中遇到损坏数据时通过调用方的诊断函数报告。
#[derive(Debug)]
pub enum DecodeError {
    Container(Error),
    MissingTrack,
    Decoder(Error),
    Empty,
    Packet(Error),
    SampleFormat,
    Corrupt(&'static str),
    Decode(Error),
}

//按输出帧计时，音乐和短音共用相同的 Vorbis 去填充和重采样逻辑。
pub struct OggVoice {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track: u32,
    pcm: Vec<[f32; 2]>,
    position: f64,
    step: f64,
    eof: bool,
    report: fn(DecodeError),
    pub frames: Option<u64>,
}

impl OggVoice {
    //容器给出有效长度时，可提前安排下一首的交叉淡化。
    pub fn new(bytes: Arc<[u8]>, report: fn(DecodeError)) -> Result<Self, DecodeError> {
        let stream = MediaSourceStream::new(Box::new(Cursor::new(bytes)), Default::default());
        let options = FormatOptions { enable_gapless: true, ..Default::default() };
        let format = symphonia::default::get_probe()
            .format(Hint::new().with_extension("ogg"), stream, &options, &MetadataOptions::default())
            .map_err(DecodeError::Container)?
            .format;
        let track = format
            .tracks()
            .iter()
            .find(|t| t.codec_params.codec == CODEC_TYPE_VORBIS)
            .ok_or(DecodeError::MissingTrack)?;
        let decoder = symphonia::default::get_codecs()
            .make(&track.codec_params, &DecoderOptions::default())
            .map_err(DecodeError::Decoder)?;
        let native_frames = track.codec_params.n_frames;
        let mut voice = Self {
            track: track.id,
            format,
            decoder,
            pcm: Vec::new(),
            position: 0.0,
            step: 1.0,
            eof: false,
            frames: None,
            report,
        };
        if !voice.refill() {
            return Err(DecodeError::Empty);
        }
        voice.frames = native_frames.map(|n| (n as f64 / voice.step).ceil() as u64);
        Ok(voice)
    }

    //复用缓冲区并保留上一包的最后一帧，跨包插值时能取到下一包的首帧。
    fn refill(&mut self) -> bool {
        loop {
            let packet = match self.format.next_packet() {
                Ok(packet) if packet.track_id() == self.track => packet,
                Ok(_) => continue,
                Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => return false,
                Err(err) => {
                    (self.report)(DecodeError::Packet(err));
                    return false;
                }
            };
            let decoded = match self.decoder.decode(&packet) {
                Ok(AudioBufferRef::F32(buf)) => buf,
                Ok(_) => {
                    (self.report)(DecodeError::SampleFormat);
                    return false;
                }
                Err(Error::DecodeError(reason)) => {
                    (self.report)(DecodeError::Corrupt(reason));
                    continue;
                }
                Err(err) => {
                    (self.report)(DecodeError::Decode(err));
                    return false;
                }
            };
            if decoded.frames() == 0 {
                continue;
            }
            self.step = decoded.spec().rate as f64 / MIX_RATE as f64;
            if let Some(&last) = self.pcm.last() {
                self.position -= (self.pcm.len() - 1) as f64;
                self.pcm.clear();
                self.pcm.push(last);
            }
            let left = decoded.chan(0);
            let right = if decoded.spec().channels.count() == 1 { left } else { decoded.chan(1) };
            self.pcm.extend(left.iter().zip(right).map(|(&l, &r)| [l, r]));
            return true;
        }
    }

    //只写实际解码的立体声帧，片尾余下的空间由下一段接着填。
    pub fn read(&mut self, out: &mut [f32]) -> usize {
        for (i, frame) in out.chunks_exact_mut(2).enumerate() {
            while !self.eof && self.position as usize + 1 >= self.pcm.len() {
                self.eof = !self.refill();
            }
            let index = self.position as usize;
            let Some(a) = self.pcm.get(index) else { return i };
            let b = self.pcm.get(index + 1).unwrap_or(a);
            let fraction = (self.position - index as f64) as f32;
            for ch in 0..2 {
                frame[ch] = a[ch] + (b[ch] - a[ch]) * fraction;
            }
            self.position += self.step;
        }
        out.len() / 2
    }
}
