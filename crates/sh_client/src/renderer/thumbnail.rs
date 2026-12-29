use super::VulkanRenderer;
use image::codecs::jpeg::JpegEncoder;
use wgpu::{BufferUsages, TextureFormat, TextureUsages};

//存档卡片保持固定宽度，反馈截图使用实际窗口尺寸。
const WIDTH: u32 = 192;

impl VulkanRenderer {
    //保存前只提交一次缩图和回读。等候显卡和压缩图片都交给存档线程。
    pub(crate) fn save_thumbnail(&mut self) -> Result<impl FnOnce() -> Result<Vec<u8>, String> + use<>, String> {
        self.read_scene(None)
    }

    //在独立纹理中重放本帧的后处理，既不读取桌面也不读取绘制过 egui 的交换链。
    pub(crate) fn read_scene(&mut self, projection: Option<glam::Mat4>)
        -> Result<impl FnOnce() -> Result<Vec<u8>, String> + use<>, String> {
        let device = self.device.clone();
        let format = self.config.format;
        let bgra = match format {
            TextureFormat::Bgra8Unorm | TextureFormat::Bgra8UnormSrgb => true,
            TextureFormat::Rgba8Unorm | TextureFormat::Rgba8UnormSrgb => false,
            _ => return Err(format!("截图不支持当前色彩格式 {format:?}")),
        };
        let (width, height) = if projection.is_some() { (self.config.width, self.config.height) }
            else { (WIDTH, (WIDTH * self.config.height / self.config.width).clamp(1, WIDTH)) };
        let stride = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let size = wgpu::Extent3d { width, height, depth_or_array_layers: 1 };
        let buffer_size = u64::from(stride) * u64::from(height);
        if buffer_size > device.limits().max_buffer_size { return Err("截图超过显卡回读限制".into()); }
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("save_thumbnail"), size, mip_level_count: 1, sample_count: 1,
            dimension: wgpu::TextureDimension::D2, format, view_formats: &[],
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
        });
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("scene_readback"), size: buffer_size,
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ, mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        if let Some(projection) = projection {
            self.gpu.post.draw(&self.queue, &mut encoder, &target.create_view(&Default::default()),
                self.graphics.into(), projection, [width, height]);
        } else {
            self.gpu.post.thumbnail(&self.queue, &mut encoder, &target);
        }
        encoder.copy_texture_to_buffer(target.as_image_copy(), wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout { bytes_per_row: Some(stride), ..Default::default() },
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
            let rgb: Vec<_> = pixels.chunks_exact(stride as usize)
                .flat_map(|row| row[..width as usize * 4].chunks_exact(4)).flat_map(|p| {
                if bgra { [p[2], p[1], p[0]] } else { [p[0], p[1], p[2]] }
            }).collect();
            let mut jpeg = Vec::new();
            let quality = if projection.is_some() { 94 } else { 84 };
            JpegEncoder::new_with_quality(&mut jpeg, quality).encode(&rgb, width, height, image::ExtendedColorType::Rgb8)
                .map_err(|e| e.to_string())?;
            Ok(jpeg)
        })
    }
}
