use egui::{Context, FontData, FontDefinitions, FontFamily};
use ironvoxel_render::display::Display;
use winit::{event::WindowEvent, window::Window};

//界面叠加在后处理后的窗口表面，不受世界雾和阴影影响。
pub struct Overlay {
    state: egui_winit::State,
    renderer: egui_wgpu::Renderer,
    pending: Option<egui::FullOutput>,
}

impl Overlay {
    //系统中文字体按发行平台读取，不将本机字体打入游戏包。
    pub fn new(window: &Window, display: &Display) -> Result<Self, String> {
        let context = Context::default();
        let path = [
            r"C:\Windows\Fonts\msyh.ttc",
            r"C:\Windows\Fonts\simhei.ttf",
            "/System/Library/Fonts/PingFang.ttc",
            "/System/Library/Fonts/STHeiti Medium.ttc",
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
        ].into_iter().map(std::path::Path::new).find(|p| p.is_file())
            .ok_or("未找到中文字体，请安装系统中文字体或 fonts-noto-cjk")?;
        let bytes = std::fs::read(&path).map_err(|e| format!("读取 {} 失败 {e}", path.display()))?;
        let mut fonts = FontDefinitions::default();
        fonts.font_data.insert("zh".into(), FontData::from_owned(bytes).into());
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            fonts.families.get_mut(&family).unwrap().push("zh".into());
        }
        context.set_fonts(fonts);
        let state = egui_winit::State::new(context, egui::ViewportId::ROOT, window,
            Some(window.scale_factor() as f32), None, Some(display.device.limits().max_texture_dimension_2d as usize));
        let renderer = egui_wgpu::Renderer::new(&display.device, display.config.format, None, 1, false);
        Ok(Self { state, renderer, pending: None })
    }

    //输入框和拖动中的控件优先拿到鼠标与按键。
    pub fn input(&mut self, window: &Window, event: &WindowEvent) -> bool {
        let response = self.state.on_window_event(window, event);
        if response.repaint { window.request_redraw(); }
        response.consumed
    }

    //交换链暂不可用时累积纹理更新，避免下帧丢失字体。
    pub fn layout(&mut self, window: &Window, ui: impl FnMut(&Context)) {
        let input = self.state.take_egui_input(window);
        let mut output = self.state.egui_ctx().run(input, ui);
        self.state.handle_platform_output(window, std::mem::take(&mut output.platform_output));
        if self.state.egui_ctx().has_requested_repaint() { window.request_redraw(); }
        if let Some(previous) = &mut self.pending { previous.append(output); } else { self.pending = Some(output); }
    }

    //模型视口和界面共用当前帧的命令编码器。
    pub(crate) fn paint(&mut self, display: &Display, encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView) {
        let Some(output) = self.pending.take() else { return };
        let pixels_per_point = output.pixels_per_point;
        let mut tris = self.state.egui_ctx().tessellate(output.shapes, pixels_per_point);
        crate::studio::models::prepare(display, encoder, &mut self.renderer, &mut tris, pixels_per_point);
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [display.config.width, display.config.height], pixels_per_point,
        };
        for (id, image) in &output.textures_delta.set {
            self.renderer.update_texture(&display.device, &display.queue, *id, image);
        }
        self.renderer.update_buffers(&display.device, &display.queue, encoder, &tris, &screen);
        let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("studio_panel"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view, resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store } })],
            depth_stencil_attachment: None, timestamp_writes: None, occlusion_query_set: None,
        });
        self.renderer.render(&mut pass.forget_lifetime(), &tris, &screen);
        for id in output.textures_delta.free { self.renderer.free_texture(&id); }
    }
}
