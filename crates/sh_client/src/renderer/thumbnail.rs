use super::VulkanRenderer;
use image::codecs::jpeg::JpegEncoder;
use wgpu::{BufferUsages, TextureFormat, TextureUsages};

//每行正好是三个 256 字节块，回读时无需剔除行尾填充。
const WIDTH: u32 = 192;

impl VulkanRenderer {
    //保存前只提交一次缩图和回读。等候显卡和压缩图片都交给存档线程。
    pub(crate) fn save_thumbnail(&mut self) -> Result<impl FnOnce() -> Result<Vec<u8>, String> + use<>, String> {
        let device = self.device.clone();
        let format = self.config.format;
        let bgra = match format {
            TextureFormat::Bgra8Unorm | TextureFormat::Bgra8UnormSrgb => true,
            TextureFormat::Rgba8Unorm | TextureFormat::Rgba8UnormSrgb => false,
            _ => return Err(format!("存档截图不支持当前色彩格式 {format:?}")),
        };
        let height = (WIDTH * self.config.height / self.config.width).clamp(1, WIDTH);
        let size = wgpu::Extent3d { width: WIDTH, height, depth_or_array_layers: 1 };
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("save_thumbnail"), size, mip_level_count: 1, sample_count: 1,
            dimension: wgpu::TextureDimension::D2, format, view_formats: &[],
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
        });
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("save_thumbnail_readback"), size: u64::from(WIDTH * height * 4),
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ, mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        self.gpu.post.thumbnail(&self.queue, &mut encoder, &target);
        encoder.copy_texture_to_buffer(target.as_image_copy(), wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout { bytes_per_row: Some(WIDTH * 4), ..Default::default() },
        }, size);
        let submitted = self.queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        Ok(move || {
            device.poll(wgpu::Maintain::WaitForSubmissionIndex(submitted));
            rx.recv().map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
            let pixels = buffer.slice(..).get_mapped_range();
            let rgb: Vec<_> = pixels.chunks_exact(4).flat_map(|p| {
                if bgra { [p[2], p[1], p[0]] } else { [p[0], p[1], p[2]] }
            }).collect();
            let mut jpeg = Vec::new();
            JpegEncoder::new_with_quality(&mut jpeg, 84).encode(&rgb, WIDTH, height, image::ExtendedColorType::Rgb8)
                .map_err(|e| e.to_string())?;
            Ok(jpeg)
        })
    }
}
