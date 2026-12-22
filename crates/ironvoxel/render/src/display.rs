use std::sync::Arc;
use winit::{
    application::ApplicationHandler,
    event_loop::{ControlFlow, EventLoop},
    window::Window,
};

//调用方可以分别报告创建事件循环和运行期间的错误。
#[derive(Debug)]
pub enum RunError {
    Create(winit::error::EventLoopError),
    Run(winit::error::EventLoopError),
}

//持续处理窗口事件，帧率由交换链垂直同步和应用调度决定。
pub fn run(app: &mut impl ApplicationHandler) -> Result<(), RunError> {
    let events = EventLoop::new().map_err(RunError::Create)?;
    events.set_control_flow(ControlFlow::Poll);
    events.run_app(app).map_err(RunError::Run)
}

//保留底层错误，便于应用使用自己的日志和语言显示。
#[derive(Debug)]
pub enum DisplayError {
    Surface(wgpu::CreateSurfaceError),
    Adapter,
    Backend(wgpu::Backend),
    Device(wgpu::RequestDeviceError),
}

//窗口对应的图形设备和交换链，在加载画面和场景之间复用。
pub struct Display {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub surface: wgpu::Surface<'static>,
    pub config: wgpu::SurfaceConfiguration,
    pub gpu_name: String,
    pub driver: String,
    pub driver_info: String,
}

impl Display {
    pub const DEFAULT_BACKEND: wgpu::Backend = if cfg!(target_os = "macos") { wgpu::Backend::Metal } else { wgpu::Backend::Vulkan };

    //编辑器和未指定后端的应用沿用平台默认设备。
    pub fn new(window: Arc<Window>) -> Result<Self, DisplayError> {
        Self::with_backend(window, Self::DEFAULT_BACKEND)
    }

    //只初始化所选后端，避免排查驱动故障时又加载另一套图形接口。
    pub fn with_backend(window: Arc<Window>, backend: wgpu::Backend) -> Result<Self, DisplayError> {
        let size = window.inner_size();
        let backends = wgpu::Backends::from(backend);
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor { backends, ..Default::default() });

        let surface = instance.create_surface(window).map_err(DisplayError::Surface)?;

        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
        }))
        .ok_or(DisplayError::Adapter)?;

        let info = adapter.get_info();
        if info.backend != backend {
            return Err(DisplayError::Backend(info.backend));
        }

        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("ironvoxel_device"),
                required_features: adapter.features() & crate::timing::FEATURES,
                required_limits: wgpu::Limits::default(),
                memory_hints: wgpu::MemoryHints::Performance,
            },
            None,
        ))
        .map_err(DisplayError::Device)?;

        let caps = surface.get_capabilities(&adapter);
        let output_format = caps
            .formats
            .iter()
            .copied()
            .find(|f| matches!(f, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm))
            .unwrap_or(caps.formats[0]);

        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: output_format,
            width: size.width.max(1),
            height: size.height.max(1),
            //使用 FIFO 垂直同步，避免窗口合成时闪屏。
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&device, &config);
        Ok(Self { device, queue, surface, config, gpu_name: info.name, driver: info.driver, driver_info: info.driver_info })
    }
}
