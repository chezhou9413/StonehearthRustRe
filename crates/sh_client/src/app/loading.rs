use sh_assets::i18n as lang;
use super::{ActiveEventLoop, Arc, AssetDatabase, AssetPaths, GameSettings, Instant, LogicalSize, RunningState, Window, mpsc};
use crate::renderer::display::{Display, UiSurface};
use crate::ui_game_skin::configure_egui_style;
use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use sh_assets::{i18n::LocaleUpdate, loading::{BasePack, Progress}, mod_manager::ModConfig};
use std::collections::HashMap;
use std::sync::Mutex;
use winit::event::WindowEvent;
use winit::window::Fullscreen;

pub(super) type Loaded = (AssetDatabase, LocaleUpdate);

//目录协商完成后才发送玩家信息和最终定义摘要。
struct Join {
    ready: sh_net::client::ReadyConnection,
    player: String,
    town: String,
    kingdom: u8,
}

impl Join {
    fn connect(self, state: &mut RunningState, assets: &AssetDatabase) -> Result<(), String> {
        let catalog = sh_net::SessionCatalog::capture(&assets.resources, &assets.crops);
        let client = sh_net::RemoteClientSession::connect(self.ready, self.player, self.town, self.kingdom, catalog)?;
        state.remote_client = Some(client);
        Ok(())
    }
}

//编号已经一致时沿用启动时的目录，不重建渲染资源。
pub(super) fn join(state: &mut RunningState, assets: &AssetDatabase, paths: &AssetPaths,
    pending: sh_net::client::PendingConnection, player: String, town: String, kingdom: u8) -> Result<(), String> {
    let mut join = Join { ready: pending.finish()?, player, town, kingdom };
    if join.ready.order.is_empty() { return join.connect(state, assets); }
    let mut job = Job::ordered(paths, state.settings.language.clone(), Some(assets.mod_config.clone()), None,
        std::mem::take(&mut join.ready.order))?;
    job.join = Some(join);
    state.mod_job = Some(job);
    Ok(())
}

//保留本轮加载阶段，失败时可以从错误向下回看已经执行的步骤。
struct Status {
    percent: u8,
    lines: Vec<String>,
}

//只在加载期间创建线程。主线程继续处理窗口、绘制画卷和关闭请求。
pub(super) struct Job {
    status: Arc<Mutex<Status>>,
    result: mpsc::Receiver<Result<Loaded, String>>,
    pub failed: Option<String>,
    pub language_only: bool,
    join: Option<Join>,
}

impl Job {
    //启动、读档前应用模组和管理器热重载共用同一条加载路径。
    pub fn start(paths: &AssetPaths, language: String, cfg: Option<ModConfig>, base: Option<BasePack>) -> Result<Self, String> {
        Self::ordered(paths, language, cfg, base, Vec::new())
    }

    //同一后台加载器处理普通重载、本局语言切换和联机物品目录对齐。
    pub fn ordered(paths: &AssetPaths, language: String, cfg: Option<ModConfig>, base: Option<BasePack>,
        order: Vec<String>) -> Result<Self, String> {
        let paths = paths.clone();
        let status = Arc::new(Mutex::new(Status { percent: 1, lines: vec![lang::tr("client.app.reading_mod_directory").into()] }));
        let sender = status.clone();
        let (tx, result) = mpsc::channel();
        std::thread::Builder::new().name("sh-mod-loader".into()).spawn(move || {
            let mut update = |percent, text: &str| {
                let mut s = sender.lock().unwrap();
                s.percent = percent;
                s.lines.push(text.to_owned());
            };
            let mut progress = Progress::new(&mut update);
            let result = AssetDatabase::load_ordered(&paths, &language, cfg.as_ref(), base, &order, &mut progress)
                .map_err(|e| format!("{} · {e}", progress.stage));
            let _ = tx.send(result);
        }).map_err(|e| lang::trf("client.app.could_create_mode_load_thread", &[format_args!("{e}")]))?;
        Ok(Self { status, result, failed: None, language_only: false, join: None })
    }

    //失败后保留现场等玩家查看，不重复执行 DLL。
    pub fn poll(&mut self) -> Option<Result<Loaded, String>> {
        if self.failed.is_some() { return None; }
        match self.result.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err(lang::tr("client.app.mode_loads_threads_out_abnormally").into())),
        }
    }

    //当前步骤排在首行，快速完成的小包也可回看。
    fn text(&self) -> (u8, String) {
        let s = self.status.lock().unwrap();
        let lines = s.lines.iter().rev().map(String::as_str);
        let detail = if let Some(err) = &self.failed {
            let mut detail = lang::trf("client.app.loading_failed_f11_open_log", &[format_args!("{err}")]);
            //错误已经附带当前阶段，后面从上一个阶段开始列出。
            for line in lines.skip(1) {
                detail.push('\n');
                detail.push_str(line);
            }
            detail
        } else {
            lines.take(3).collect::<Vec<_>>().join("\n")
        };
        (s.percent, detail)
    }
}

//仅在首次启动时缓存画卷，游戏中的重载使用已有界面纹理。
pub(super) struct Art {
    base: Option<BasePack>,
    scroll: f32,
    textures: HashMap<&'static str, Option<TextureHandle>>,
}

impl Art {
    //首次绘制在主包交给工作线程前完成。
    pub fn draw(&mut self, ctx: &Context, surface: UiSurface<'_>, window: &Window, percent: u8, text: &str) {
        let size = window.inner_size();
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size.width as f32, size.height as f32));
        let input = egui::RawInput { screen_rect: Some(rect), ..Default::default() };
        let output = ctx.run(input, |ctx| {
            page(ctx, percent, text, &mut self.scroll, |path| self.textures.entry(path).or_insert_with(|| {
                let bytes = self.base.as_ref()?.media(path).inspect_err(|e| log::error!("{e}")).ok()?;
                let img = image::load_from_memory(&bytes).inspect_err(|e| log::error!("{}", lang::trf("client.app.decoding_failed", &[format_args!("{path}"), format_args!("{e}")]))).ok()?.into_rgba8();
                let pixels = ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
                Some(ctx.load_texture(path, pixels, TextureOptions::LINEAR))
            }).clone());
        });
        surface.loading(ctx, output);
    }
}

//使用固定的画卷，不让正在加载的模组替换自己的错误提示。
fn page(ctx: &Context, percent: u8, detail: &str, scroll: &mut f32, texture: impl FnMut(&'static str) -> Option<TextureHandle>) {
    crate::ui_settlement::loading_page(ctx, percent as f32 / 100.0, &lang::trf("client.app.loading_game_content", &[format_args!("{percent}")]), Some((detail, scroll)), 0, texture);
}

//启动成功后移交设备、窗口和字体，不再创建第二个交换链。
pub(super) struct Boot {
    pub window: Arc<Window>,
    surface_state: super::SurfaceState,
    pub settings: GameSettings,
    pub display: Display,
    pub ctx: Context,
    pub art: Art,
    pub job: Job,
}

impl Boot {
    //先显示界面，再开始读取玩家模组。
    pub fn start(event_loop: &ActiveEventLoop, paths: &AssetPaths, settings: GameSettings) -> Result<Self, String> {
        let backend = settings.backend();
        let title = lang::trf("client.app.window_title", &[format_args!("{backend:?}")]);
        let attrs = Window::default_attributes().with_title(title)
            .with_visible(false).with_inner_size(LogicalSize::new(1440.0, 860.0));
        //初始加载窗口与正式游戏共用内嵌资源，快捷方式无需引用程序。
        #[cfg(target_os = "windows")]
        let attrs = {
            use winit::platform::windows::{IconExtWindows, WindowAttributesExtWindows};
            let icon = |size| winit::window::Icon::from_resource(1, Some(winit::dpi::PhysicalSize::new(size, size)))
                .inspect_err(|err| log::warn!("{}", lang::trf("client.app.unable_read_pixels_program_icon", &[format_args!("{size}"), format_args!("{err}")]))).ok();
            attrs.with_window_icon(icon(32)).with_taskbar_icon(icon(64))
        };
        #[cfg(windows)]
        let attrs = ironvoxel_render::play::client(attrs)?;
        let window = Arc::new(event_loop.create_window(attrs).map_err(|e| e.to_string())?);
        if !super::embedded() {
            #[cfg(target_os = "windows")]
            super::window_size::fit_work_area(&window);
            if settings.fullscreen { window.set_fullscreen(Some(Fullscreen::Borderless(None))); }
        }
        log::info!(target: "gpu", "backend={backend:?} frame_limit={} vsync=FIFO", settings.frame_limit);
        let mut display = Display::new(window.clone(), backend)?;
        let base = BasePack::open(paths).map_err(|e| e.to_string())?;
        let ctx = Context::default();
        configure_egui_style(&ctx, |path| base.media(path))?;
        let mut art = Art { base: Some(base), scroll: 0.0, textures: HashMap::new() };
        window.set_visible(true);
        art.draw(&ctx, display.ui_surface(), &window, 1, lang::tr("client.app.read_list_body_mod"));
        let job = Job::start(paths, settings.language.clone(), None, art.base.take())?;
        Ok(Self { window, settings, display, ctx, art, job, surface_state: super::SurfaceState::Ready })
    }

    //错误页只在收到操作时重绘，最小化期间暂停动画。
    pub fn animating(&self) -> bool {
        self.job.failed.is_none() && self.surface_state != super::SurfaceState::Hidden
    }

    //加载失败保留原因，允许玩家修正文件后主动重试。
    pub fn event(&mut self, event_loop: &ActiveEventLoop, paths: &AssetPaths, event: WindowEvent) -> Option<Loaded> {
        use winit::{event::ElementState, keyboard::{KeyCode, PhysicalKey}};
        if let Some(size) = self.surface_state.update(&self.window, &event) {
            self.display.config.width = size.width;
            self.display.config.height = size.height;
            self.display.surface.configure(&self.display.device, &self.display.config);
        }
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::MouseWheel { delta, .. } if self.job.failed.is_some() => {
                self.art.scroll -= match delta {
                    winit::event::MouseScrollDelta::LineDelta(_, y) => y * 56.0,
                    winit::event::MouseScrollDelta::PixelDelta(p) => p.y as f32,
                };
                self.window.request_redraw();
            }
            WindowEvent::KeyboardInput { event: key, .. } if !key.repeat && key.state == ElementState::Pressed => {
                match key.physical_key {
                    PhysicalKey::Code(KeyCode::F11) => {
                        if let Err(e) = super::diagnostics::open_file() { log::error!("{}", lang::trf("client.app.failed_open_log", &[format_args!("{e}")])); }
                    }
                    PhysicalKey::Code(KeyCode::Escape) => event_loop.exit(),
                    PhysicalKey::Code(code @ (KeyCode::PageUp | KeyCode::PageDown)) if self.job.failed.is_some() => {
                        let step = self.window.inner_size().height as f32 * 0.2;
                        self.art.scroll += if code == KeyCode::PageDown { step } else { -step };
                        self.window.request_redraw();
                    }
                    PhysicalKey::Code(code @ (KeyCode::KeyR | KeyCode::KeyC)) if self.job.failed.is_some() => {
                        //仅在玩家明确选择时临时停用扩展，不写入玩家配置。
                        let config = (code == KeyCode::KeyC).then(|| {
                            log::info!(target: "mods", "{}", lang::tr("client.app.player_selects_loader_only"));
                            ModConfig { active_order: sh_assets::mod_manager::CORE_ORDER.map(str::to_owned).into(),
                                ..Default::default() }
                        });
                        match Job::start(paths, self.settings.language.clone(), config, None) {
                            Ok(job) => { self.art.scroll = 0.0; self.job = job; }
                            Err(e) => { log::error!("{e}"); self.job.failed = Some(e); }
                        }
                    }
                    _ => {}
                }
            }
            WindowEvent::RedrawRequested if self.surface_state == super::SurfaceState::Ready => {
                if let Some(result) = self.job.poll() {
                    match result {
                        Ok(loaded) => return Some(loaded),
                        Err(e) => {
                            log::error!(target: "mods", "{e}");
                            self.job.failed = Some(e);
                        }
                    }
                }
                let (percent, text) = self.job.text();
                self.art.draw(&self.ctx, self.display.ui_surface(), &self.window, percent, &text);
            }
            _ => {}
        }
        None
    }
}

//重载阶段不推进模拟，避免新旧词典被同一帧混用。
pub(super) fn draw_reload(state: &mut RunningState, assets: &AssetDatabase, percent: u8, text: &str) {
    if state.background_tick() {
        state.last_frame = Instant::now();
        return;
    }
    let input = state.egui_winit.take_egui_input(&state.window);
    let output = state.egui_ctx.run(input, |ctx| {
        page(ctx, percent, text, &mut 0.0, |path| state.ui_textures.get_or_load_icon(ctx, assets, path))
    });
    state.renderer.ui_surface().loading(&state.egui_ctx, output);
}

//应用失败时丢弃待加载的目录，保留当前世界和原模组配置。
pub(super) fn reload(state: &mut RunningState, assets: &mut AssetDatabase) {
    let job = state.mod_job.as_mut().unwrap();
    if let Some(loaded) = job.poll() {
        let language_only = job.language_only;
        let join = job.join.take();
        state.mod_job = None;
        if let Some(join) = join {
            let result = loaded.and_then(|db| {
                sh_assets::mod_manager::check_mod_errors(&db.0.mod_issues)?;
                let book = state.world.prepare_recipe_book(&db.0.resources)?;
                super::mods::install(state, assets, db, Some(book), false)?;
                join.connect(state, assets)
            });
            state.ui_state.mp_status_error = result.err();
        } else {
            let result = loaded.and_then(|db| super::mods::apply(state, assets, db, language_only));
            super::mods::feedback(state, result);
        }
        state.last_frame = Instant::now();
    } else {
        let (percent, detail) = job.text();
        draw_reload(state, assets, percent, &detail);
    }
}
