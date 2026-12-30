use sh_assets::i18n as lang;
use std::ffi::c_void;
use egui::{Color32, Id, Response, Ui, Vec2};
use sh_assets::{AssetDatabase, native::{Hook, Point, abi::*}};
use sh_mods::ModRuntime;
use sh_sim::{GameWorld, PlayerCommand};
use crate::{ui::UiActions, ui_assets::UiTextures, ui_game_skin as skin};

//借用当前绘制区域。DLL 只持有不透明上下文，不能在控件绘制期间写世界。
struct Widgets<'a> {
    ui: &'a mut Ui,
    textures: &'a mut UiTextures,
    assets: &'a AssetDatabase,
    world: &'a GameWorld,
    owner: u8,
    hook: &'a Hook,
    view: sh_mods::Inspector<'a>,
    last: Option<Response>,
    pending: Vec<PlayerCommand>,
    windows: Vec<(String, bool)>,
    picker: Option<super::map::Picker>,
    detail: super::slots::Detail<'a>,
}

impl Widgets<'_> {
    //命令、窗口和存档键都限定在本模组内。
    fn key(&self, name: &str) -> Option<String> {
        (!name.is_empty() && !name.contains(':')).then(|| format!("{}:{name}", self.hook.namespace))
    }

    //同名窗口的不同实例和不同模组之间不共用输入焦点或数值。
    fn id(&self, name: &str) -> Id { self.ui.id().with((&self.hook.def.id, name)) }

    //显示控件，返回本帧的交互结果。无效参数不提交给模拟。
    fn draw(&mut self, op: u32, key: &str, label: &str, n: i64) -> Option<i64> {
        let id = self.id(key);
        //只有展示文本参与翻译，动作参数、资源路径和查询标识必须保持原值。
        let translated;
        let label = match op {
            UI_LABEL | UI_HEADING | UI_COLOR | UI_PROGRESS | UI_BUTTON | UI_CHECKBOX | UI_SECTION
            | UI_SLIDER | UI_INPUT | UI_TOOLTIP | UI_COMBO if label.starts_with('@') || label.contains("i18n(") => {
                translated = lang::resolve_text(label);
                &translated
            }
            _ => label,
        };
        let mut result = 1;
        let response = match op {
            GET => return Some(self.world.mod_counters.get(&self.key(key)?).copied().unwrap_or_default()),
            QUERY if key == "stock" => return Some(self.view.stock(self.world.resources.find(label)?).into()),
            QUERY if key == "actor_count" => return self.view.actor_count(label),
            QUERY if key == "hostiles" => return Some(self.view.hostiles().len() as i64),
            QUERY if key == "objects" => return Some(self.view.objects().len() as i64),
            QUERY => return ModRuntime::query(self.world, self.owner, key, label),
            CELL_INFO | WATER_VOLUME | FIXTURE_CAN_PLACE | SKILL_STATUS | SKILL_WAIT | STATUS_STACKS | STATUS_WAIT
            | AUTO_STATUS | AUTO_PRIORITY | AUTO_WAIT | COMP_HAS | COMP_GET | SELECT | SELECT_NTH
            | CAN_WORK | WORK_STATUS => return self.view.request(op, key, label, n),
            //异类目录可逐项试读可选属性，缺少该字段时直接返回无效值。
            FIELD => return Some(self.view.request(op, key, label, n).unwrap_or(INVALID)),
            UI_RESET if !key.is_empty() => {
                self.ui.data_mut(|d| {
                    d.remove::<bool>(id);
                    d.remove::<i64>(id);
                    d.remove::<String>(id);
                });
                return Some(1);
            }
            UI_COMBO if !key.is_empty() && !label.is_empty() => {
                let choices: Vec<_> = label.lines().collect();
                if choices.iter().any(|s| s.is_empty()) { return None; }
                let mut selected = self.ui.data(|d| d.get_temp::<i64>(id)).unwrap_or(n).clamp(0, choices.len() as i64 - 1);
                let r = egui::ComboBox::from_id_salt(id).selected_text(choices[selected as usize])
                    .width(self.ui.available_width()).show_ui(self.ui, |ui| {
                        for (i, name) in choices.iter().enumerate() { ui.selectable_value(&mut selected, i as i64, *name); }
                    }).response;
                self.ui.data_mut(|d| d.insert_temp(id, selected));
                result = selected;
                r
            }
            UI_GRID if !key.is_empty() => {
                let (r, event) = super::grid::show(self.ui, self.textures, self.assets, &self.hook.namespace, id, label, n)?;
                result = event;
                r
            }
            UI_PAGE if !key.is_empty() && n > 0 => {
                let mut page = self.ui.data(|d| d.get_temp::<i64>(id)).unwrap_or(0).clamp(0, n - 1);
                let r = self.ui.push_id(id, |ui| ui.horizontal(|ui| {
                    if ui.add_enabled(page > 0, egui::Button::new("◀")).clicked() { page -= 1; }
                    ui.label(format!("{} / {n}", page + 1));
                    if ui.add_enabled(page + 1 < n, egui::Button::new("▶")).clicked() { page += 1; }
                })).response;
                self.ui.data_mut(|d| d.insert_temp(id, page));
                result = page;
                r
            }
            UI_SCENE if !key.is_empty() => {
                let (r, hit) = unsafe { super::viewport::show(self.ui, id, n)? };
                result = hit;
                r
            }
            UI_BUTTONS if !key.is_empty() && !label.is_empty() => {
                result = 0;
                self.ui.push_id(id, |ui| ui.horizontal_wrapped(|ui| {
                    for (i, text) in label.lines().take(63).enumerate() {
                        let text = lang::resolve_text(text);
                        if ui.add_enabled(n & (1_i64 << i) == 0, egui::Button::new(text)).clicked() {
                            result = (i + 1) as i64;
                        }
                    }
                })).response
            }
            UI_LABEL => self.ui.label(label),
            UI_HEADING => self.ui.heading(label),
            UI_COLOR => {
                let [r, g, b, a] = (n as u32).to_be_bytes();
                self.ui.colored_label(Color32::from_rgba_unmultiplied(r, g, b, a), label)
            }
            UI_SEPARATOR => self.ui.separator(),
            UI_SPACE if n >= 0 => { self.ui.add_space(n as f32); return Some(1); }
            UI_PROGRESS if self.hook.def.panel == "inline" => {
                let size = egui::vec2(self.ui.available_width(), 26.0);
                skin::vanilla_progress_bar(self.ui, self.textures, self.assets, size,
                    n.clamp(0, 1000) as f32 / 1000.0, skin::VanillaBarStyle::Meter, Some(label))
            }
            UI_PROGRESS => self.ui.add(egui::ProgressBar::new(n.clamp(0, 1000) as f32 / 1000.0).text(label)),
            UI_BUTTON if !key.is_empty() => {
                let clicked = self.ui.push_id(id, |ui| {
                    if self.hook.def.panel == "inline" {
                        let size = egui::vec2(ui.available_width().min(180.0), 38.0);
                        ui.add_enabled_ui(n == 0, |ui| skin::skin_button(ui, self.textures, self.assets, label, size, false)).inner
                    } else { ui.add_enabled(n == 0, egui::Button::new(label)) }
                }).inner;
                result = i64::from(clicked.clicked());
                clicked
            }
            UI_CHECKBOX | UI_SECTION if !key.is_empty() => {
                let mut value = self.ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(n != 0);
                let resp = self.ui.push_id(id, |ui| {
                    if op == UI_CHECKBOX { ui.checkbox(&mut value, label) }
                    else {
                        let r = ui.selectable_label(value, format!("{}  {label}", if value { "▼" } else { "▶" }));
                        if r.clicked() { value = !value; }
                        r
                    }
                }).inner;
                self.ui.data_mut(|d| d.insert_temp(id, value));
                result = i64::from(value);
                resp
            }
            UI_SLIDER if !key.is_empty() && n > 0 => {
                let mut v = self.ui.data(|d| d.get_temp::<i64>(id)).unwrap_or(0).clamp(0, n);
                let r = self.ui.push_id(id, |ui| ui.add(egui::Slider::new(&mut v, 0..=n).text(label))).inner;
                self.ui.data_mut(|d| d.insert_temp(id, v));
                result = v;
                r
            }
            UI_INPUT if !key.is_empty() => {
                let mut value = self.ui.data_mut(|d| d.remove_temp::<String>(id)).unwrap_or_default();
                let r = self.ui.add(egui::TextEdit::singleline(&mut value).id(id.with("edit")).hint_text(label));
                result = i64::from(r.changed());
                self.ui.data_mut(|d| d.insert_temp(id, value));
                r
            }
            UI_IMAGE | UI_ICON_BUTTON if n > 0 => {
                let icon = self.textures.get_or_load_icon(self.ui.ctx(), self.assets, label)?;
                let image = egui::Image::new((icon.id(), Vec2::splat((n as f32).min(self.ui.available_width()))));
                if op == UI_IMAGE { self.ui.add(image) } else {
                    let r = self.ui.push_id(id, |ui| ui.add(egui::ImageButton::new(image))).inner;
                    result = i64::from(r.clicked());
                    r
                }
            }
            UI_TOOLTIP => self.last.take()?.on_hover_text(label),
            UI_OPEN => {
                let name = self.key(key)?;
                if !self.assets.ui.panels.get(&name).is_some_and(|p| p.kind == sh_assets::ui::Kind::Window && !p.replaced)
                    && !self.world.resources.native.hooks(Point::Ui).iter().any(|h| h.def.id == name && h.def.switchable()) {
                    return None;
                }
                self.windows.push((name, n != 0));
                return Some(1);
            }
            UI_ACTION | UI_CAN_ACTION | UI_MAP_PICK | UI_PLACEMENT => {
                let name = self.key(key)?;
                let allowed = self.world.resources.native.hooks(Point::Action).iter()
                    .any(|h| h.def.id == name && (self.owner == 0 || h.def.remote));
                if op == UI_CAN_ACTION { return Some(i64::from(allowed)); }
                if !allowed || label.len() > 4096 || n.unsigned_abs() > (1 << 53) { return None; }
                if op == UI_PLACEMENT {
                    self.picker = Some(super::map::Picker::placement(self.world, name, label, n)?);
                    return Some(1);
                }
                if op == UI_MAP_PICK {
                    self.picker = Some(super::map::Picker::new(name, label, n)?);
                    return Some(1);
                }
                self.pending.push(PlayerCommand::ModAction { id: name, text: label.to_owned(), value: n });
                return Some(1);
            }
            _ => return None,
        };
        self.last = Some(response);
        Some(result)
    }
}

//在客户端线程即时绘制，跨边界字符串只在这次回调有效。
unsafe extern "C" fn command(ctx: *mut c_void, op: u32, a: Text<'_>, b: Text<'_>, n: i64) -> i64 {
    let widgets = unsafe { &mut *ctx.cast::<Widgets>() };
    let (Some(key), Some(label)) = (unsafe { a.read() }, unsafe { b.read() }) else { return INVALID };
    widgets.draw(op, key, label, n).unwrap_or_else(|| {
        log::error!("{}", lang::trf("ui.mods.invalid_arguments_ui_operation_control", &[format_args!("{}", widgets.hook.def.id), format_args!("{op}"), format_args!("{key}")]));
        INVALID
    })
}

//两次调用分别查询字节数、复制内容。插件不跨边界释放宿主内存。
unsafe extern "C" fn read(ctx: *mut c_void, key: Text<'_>, dest: *mut u8, cap: usize) -> usize {
    let widgets = unsafe { &*ctx.cast::<Widgets>() };
    let Some(key) = (unsafe { key.read() }) else { return 0 };
    let input;
    let field;
    let value = if key == "$slot" { Some(widgets.detail.slot) }
    else if key == "$recipe" { Some(widgets.detail.recipe) }
    else if key == "$kind" { Some(widgets.detail.kind) }
    else if let Some(name) = key.strip_prefix(':') {
        field = widgets.view.text(name);
        field.as_deref()
    } else if let Some(id) = key.strip_prefix('@') {
        input = widgets.ui.data(|d| d.get_temp::<String>(widgets.id(id)));
        input.as_deref()
    } else {
        widgets.key(key).and_then(|name| widgets.world.mod_state.text.get(&name)).map(String::as_str)
    };
    let Some(s) = value else { return 0 };
    if !dest.is_null() && cap >= s.len() { unsafe { std::ptr::copy_nonoverlapping(s.as_ptr(), dest, s.len()) }; }
    s.len()
}

//只调用可见窗口的处理器，回调明确成功后才接收操作。
pub(super) fn render(ui: &mut Ui, textures: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    owner: u8, actor: u32, subject: &str, hook: &Hook, actions: &mut UiActions, windows: &mut Vec<(String, bool)>) {
    render_at(ui, textures, assets, world, owner, actor, subject, hook, actions, windows, Default::default());
}

//浮窗与原生插槽共用命令检查，插槽另外提供品质、实物和配方上下文。
pub(super) fn render_at(ui: &mut Ui, textures: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    owner: u8, actor: u32, subject: &str, hook: &Hook, actions: &mut UiActions, windows: &mut Vec<(String, bool)>,
    detail: super::slots::Detail<'_>) {
    ui.push_id((&hook.def.id, owner, actor, subject), |ui| {
        let mut host = Widgets { detail, ui, textures, assets, world, owner, hook, view: sh_mods::Inspector::new(world, owner, &hook.namespace), last: None, pending: Vec::new(), windows: Vec::new(), picker: None };
        let mut call = Call::new(subject, 0.0);
        call.context = std::ptr::from_mut(&mut host).cast();
        call.owner = u32::from(owner);
        call.actor = actor;
        call.tick = world.tick_count;
        call.args[0] = f64::from(host.ui.available_width());
        call.args[1] = f64::from(detail.quality);
        call.args[2] = f64::from(detail.object);
        if owner != 0 { call.flags |= UI_REMOTE; }
        if owner == 0 && world.mod_debug { call.flags |= UI_DEBUG; }
        call.service = Some(command);
        call.read = Some(read);
        if hook.invoke(&mut call) == CONTINUE {
            if host.picker.is_some() { actions.mod_picker = host.picker; actions.clicked_ui = true; }
            if !host.pending.is_empty() { actions.clicked_ui = true; }
            actions.player_commands.extend(host.pending);
            windows.append(&mut host.windows);
        }
    });
}
