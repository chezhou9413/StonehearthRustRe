use sh_assets::i18n as lang;
use super::{VulkanRenderer, diagnostics::Diagnostics};
use std::time::Instant;
use std::sync::Arc;
use winit::window::Window;

//先建立交换链和画卷，加载完定义后再创建三维场景。
pub(crate) struct Display {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub surface: wgpu::Surface<'static>,
    pub config: wgpu::SurfaceConfiguration,
    pub gpu_name: String,
    pub diagnostics: Diagnostics,
    pub egui_renderer: egui_wgpu::Renderer,
}

impl Display {
    //加载画面、菜单和正式游戏共用选定的图形设备。
    pub fn new(window: Arc<Window>, backend: wgpu::Backend) -> Result<Self, String> {
        use ironvoxel_render::display::{Display as Surface, DisplayError};
        let Surface { device, queue, surface, config, gpu_name, driver, driver_info } =
            Surface::with_backend(window, backend).map_err(|error| match error {
                DisplayError::Surface(e) => lang::trf("client.renderer.surface_failed", &[format_args!("{backend:?}"), format_args!("{e}")]),
                DisplayError::Adapter => lang::trf("client.renderer.adapter_missing", &[format_args!("{backend:?}")]),
                DisplayError::Backend(actual) => lang::trf("client.renderer.backend_mismatch", &[format_args!("{backend:?}"), format_args!("{actual:?}")]),
                DisplayError::Device(e) => lang::trf("client.renderer.device_failed", &[format_args!("{backend:?}"), format_args!("{e}")]),
            })?;
        log::info!(target: "gpu", "backend={backend:?} adapter={gpu_name:?} driver={driver:?} driver_info={driver_info:?} size={}x{} format={:?}",
            config.width, config.height, config.format);
        let diagnostics = Diagnostics::new(&device, backend);
        let gpu_name = format!("{gpu_name} · {backend:?}");
        let output_format = config.format;
        let egui_renderer = egui_wgpu::Renderer::new(&device, output_format, None, 1, false);
        Ok(Self { device, queue, surface, config, gpu_name, diagnostics, egui_renderer })
    }

    //加载期间不需要地形和阴影通道。
    pub fn ui_surface(&mut self) -> UiSurface<'_> {
        UiSurface { device: &self.device, queue: &self.queue, config: &self.config, surface: &self.surface,
            egui_renderer: &mut self.egui_renderer, diagnostics: &mut self.diagnostics }
    }
}

impl VulkanRenderer {
    //重载和正常帧使用同一套纹理缓存。
    pub(crate) fn ui_surface(&mut self) -> UiSurface<'_> {
        UiSurface { device: &self.device, queue: &self.queue, config: &self.config, surface: &self.surface,
            egui_renderer: &mut self.egui_renderer, diagnostics: &mut self.diagnostics }
    }
}

//只借用提交界面所需的渲染资源。
pub(crate) struct UiSurface<'a> {
    device: &'a wgpu::Device,
    queue: &'a wgpu::Queue,
    config: &'a wgpu::SurfaceConfiguration,
    surface: &'a wgpu::Surface<'static>,
    egui_renderer: &'a mut egui_wgpu::Renderer,
    diagnostics: &'a mut Diagnostics,
}

impl UiSurface<'_> {
    //先同步纹理，再取得可绘制的帧。
    pub(super) fn begin(&mut self, egui_output: &egui::FullOutput) -> Result<wgpu::SurfaceTexture, wgpu::SurfaceError> {
        let _timing = sh_assets::profile::subsystem("client.renderer.waiting_exchange_chain", concat!(module_path!(), "::begin"));
        //最小化、切屏或重建交换链时，字体和页面贴图的增量仍需上传，否则后续帧不会重发。
        for (id, delta) in &egui_output.textures_delta.set {
            self.egui_renderer.update_texture(self.device, self.queue, *id, delta);
        }
        let start = Instant::now();
        let frame = self.surface.get_current_texture();
        self.diagnostics.wait_ms = start.elapsed().as_secs_f32() * 1000.0;
        let frame_tex = match frame {
            Ok(frame) => frame,
            Err(error) => {
                self.diagnostics.surface_error(&error);
                for id in &egui_output.textures_delta.free {
                    self.egui_renderer.free_texture(id);
                }
                return Err(error);
            }
        };
        Ok(frame_tex)
    }

    //只绘制加载画面，交换链失效时按当前窗口尺寸重建。
    pub fn loading(mut self, ctx: &egui::Context, output: egui::FullOutput) {
        if self.diagnostics.failed() { return; }
        let frame = match self.begin(&output) {
            Ok(frame) => frame,
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) if !self.diagnostics.failed() => {
                self.surface.configure(self.device, self.config);
                return;
            }
            Err(_) => return,
        };
        let view = frame.texture.create_view(&Default::default());
        let encoder = self.device.create_command_encoder(&Default::default());
        self.present(ctx, output, encoder, frame, &view, wgpu::LoadOp::Clear(wgpu::Color::BLACK));
    }

    //主场景已经绘制时保留底图，启动画面直接清屏。
    pub(super) fn present(self, egui_ctx: &egui::Context, egui_output: egui::FullOutput,
        mut encoder: wgpu::CommandEncoder, frame_tex: wgpu::SurfaceTexture, color_view: &wgpu::TextureView, load: wgpu::LoadOp<wgpu::Color>) {
        let _timing = sh_assets::profile::subsystem("client.renderer.interface_drawing_presentation", concat!(module_path!(), "::present"));
        //文字、裁剪区和绘制顶点都沿用该帧布局采用的像素密度。
        let pixels_per_point = egui_output.pixels_per_point;
        let mut tris = egui_ctx.tessellate(egui_output.shapes, pixels_per_point);
        crate::ui_mods::viewport::prepare(self.device, self.queue, &mut encoder,
            self.egui_renderer, &mut tris, pixels_per_point);
        let screen_desc = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [self.config.width, self.config.height],
            pixels_per_point,
        };
        self.egui_renderer
            .update_buffers(self.device, self.queue, &mut encoder, &tris, &screen_desc);
        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("egui_ui_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            self.egui_renderer
                .render(&mut pass.forget_lifetime(), &tris, &screen_desc);
        }
        let commands = encoder.finish();
        if self.diagnostics.failed() { return; }
        let start = Instant::now();
        self.queue.submit(std::iter::once(commands));
        self.diagnostics.submit_ms = start.elapsed().as_secs_f32() * 1000.0;
        for id in &egui_output.textures_delta.free {
            self.egui_renderer.free_texture(id);
        }
        let suboptimal = frame_tex.suboptimal;
        let start = Instant::now();
        frame_tex.present();
        self.diagnostics.present_ms = start.elapsed().as_secs_f32() * 1000.0;
        if suboptimal && !self.diagnostics.failed() {
            self.surface.configure(self.device, self.config);
        }
    }
}
