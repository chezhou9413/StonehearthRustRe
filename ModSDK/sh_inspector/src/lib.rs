use serde_json::{Value, json};
use sh_mod_api::*;

mod browser;
mod details;
mod edit;

//只在当前回调内借用宿主，界面状态由客户端管理。
struct Ui<'a>(&'a Call<'a>);

impl Ui<'_> {
    //所有界面操作共用同一个已授权服务。
    fn send(&self, op: u32, key: &str, value: &str, n: i64) -> i64 {
        unsafe { self.0.send(op, key, value, n) }
    }

    //返回值由 DLL 复制，宿主不持有字符串。
    fn read(&self, key: &str) -> String {
        unsafe { self.0.read_string(key) }.unwrap_or_default()
    }

    fn label(&self, text: &str) { self.send(UI_LABEL, "", text, 0); }
    fn query(&self, key: &str) -> i64 { self.send(QUERY, key, "", 0) }
    fn field(&self, key: &str) -> i64 { self.send(FIELD, key, "", 0) }
    fn actor(&self) -> i64 { self.0.actor.into() }
    fn debug(&self) -> bool { self.0.flags & UI_DEBUG != 0 }
    fn button(&self, key: &str, label: &str) -> bool { self.send(UI_BUTTON, key, label, 0) == 1 }
    fn section(&self, key: &str, label: &str) -> bool { self.send(UI_SECTION, key, label, 0) == 1 }

    //动作参数由房主复核。原始 UI 指针不会进入队列。
    fn apply(&self, data: Value, id: i64) {
        self.send(UI_ACTION, "apply", &data.to_string(), id);
    }

    //显示最近一笔操作的回执。
    fn result(&self) {
        if self.send(SELECT, "action_result", "", 0) == 1 {
            let tint = if self.field("ok") == 1 { 0x94e5baff } else { 0xff9676ff };
            self.send(UI_COLOR, "", &self.read(":message"), tint);
        }
    }
}

//原生面板和用户添加的插槽共用详情逻辑。
unsafe extern "C" fn display(ptr: *mut Call<'_>) -> i32 {
    let ui = Ui(unsafe { &*ptr });
    let Some(id) = (unsafe { ui.0.id.read() }) else { return ERROR };
    let Some((_, panel)) = id.split_once(':') else { return ERROR };
    match panel {
        "menu" => browser::show(&ui),
        "tools" => {
            if ui.debug() && ui.button("open", "打开创造栏") { ui.send(UI_OPEN, "menu", "", 1); }
        }
        "character" => details::character(&ui),
        "detail" => details::inline(&ui),
        "selection" => details::selection(&ui),
        _ => {
            let Some(kind) = panel.strip_suffix("_view") else { return ERROR };
            if ui.send(SELECT, kind, "", ui.actor()) == 1 {
                details::show(&ui, kind);
                if kind == "citizen" && ui.debug() { edit::citizen(&ui); }
            }
        }
    }
    CONTINUE
}

//点击放置时仅接受服务端目录中的类别、实物和可编辑参数。
fn action(ui: &Ui<'_>, data: &Value, actor: i64) -> Option<i64> {
    if data["cancelled"] == true { return Some(1); }
    if ui.query("mod_debug") != 1 || ui.0.owner != 0 { return None; }
    if let Some(field) = data["edit"].as_str() {
        return Some(ui.send(DEV_EDIT, field, data["value"].as_str()?, actor));
    }
    if let Some(rule) = data["rule"].as_str() {
        return Some(ui.send(DEV_RULE, rule, "", actor));
    }
    if let Some(status @ ("joy" | "swift")) = data["status"].as_str() {
        if ui.send(SELECT, "citizen", "", actor) != 1 { return None; }
        return Some(ui.send(if data["clear"] == true { STATUS_REMOVE } else { STATUS_APPLY }, status, "", actor));
    }
    let kind = data["kind"].as_str()?;
    let mut settings = data["data"].as_object()?.clone();
    settings.insert("uri".into(), data["uri"].clone());
    settings.insert("cell".into(), data["cell"].clone());
    settings.insert("yaw".into(), data["yaw"].clone());
    Some(ui.send(DEV_CREATE, kind, &Value::Object(settings).to_string(), 0))
}

//此操作没有远程权限，调试模式关闭后拒绝已排队的写入。
unsafe extern "C" fn apply(ptr: *mut Call<'_>) -> i32 {
    let ui = Ui(unsafe { &*ptr });
    let Some(text) = (unsafe { ui.0.subject.read() }) else { return ERROR };
    let Ok(data) = serde_json::from_str(text) else { return ERROR };
    match action(&ui, &data, ui.0.input as i64) { Some(1) => CONTINUE, _ => ERROR }
}

handlers! {
    "menu" => display, "citizen_panel" => display, "hostile_panel" => display,
    "building_panel" => display, "furniture_panel" => display, "object_panel" => display,
    "detail" => display, "character" => display, "selection" => display, "tools" => display,
    "apply" => apply,
}
