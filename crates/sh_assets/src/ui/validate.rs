use super::{Catalog, Command, Control, Kind, NativeMods, Panel, Point, Theme, Widget, owned};
use crate::{error::AssetError, vfs::ModVfs};
use std::collections::HashSet;

//图片必须来自已挂载的资源包。
fn image(path: &str, vfs: &ModVfs) -> Result<(), String> {
    if !vfs.contains_file(path) { return Err(format!("找不到界面图片 {path}")); }
    Ok(())
}

impl Theme {
    //主题只覆盖声明的部分，基础皮肤由核心包提供。
    pub(super) fn merge(&mut self, next: Self, vfs: &ModVfs) -> Result<(), String> {
        if let Some(path) = next.frame { image(&path, vfs)?; self.frame = Some(path); }
        if let Some(path) = next.title_bar { image(&path, vfs)?; self.title_bar = Some(path); }
        if next.title_size.is_some_and(|n| !(8.0..=40.0).contains(&n)) { return Err("标题字号应在 8 至 40 之间".into()); }
        self.title_size = next.title_size.or(self.title_size);
        self.title_color = next.title_color.or(self.title_color);
        Ok(())
    }
}

//只给同包的嵌入式回调分配绘制入口，原生窗口继续由窗口管理器调度。
fn renderer(ns: &str, id: &str, native: &NativeMods) -> Result<Option<usize>, String> {
    if id.is_empty() { return Ok(None); }
    native.hooks(Point::Ui).iter().position(|h| h.namespace == ns && h.def.id == id && h.def.panel == "inline")
        .map(Some).ok_or_else(|| format!("找不到本包内嵌绘制回调 {id}"))
}

//同一窗口内的控件共享作用域，每组标签页独立检查。
fn bind_list(widgets: &mut [Widget], kind: Kind, ns: &str, native: &NativeMods, vfs: &ModVfs) -> Result<(), String> {
    let mut ids = HashSet::new();
    for w in widgets {
        w.bind(kind, ns, native, vfs)?;
        if !ids.insert(&w.id) { return Err(format!("重复控件 {}", w.id)); }
    }
    Ok(())
}

impl Panel {
    //窗口和接管面板都能同时包含普通控件和动态内容。
    pub(super) fn bind(&mut self, ns: &str, native: &NativeMods, vfs: &ModVfs) -> Result<(), String> {
        self.hook = renderer(ns, &self.renderer, native)?;
        bind_list(&mut self.widgets, self.kind, ns, native, vfs)
    }
}

impl Widget {
    //图标、标签和尺寸在任何补丁之后都要有效。
    pub(super) fn validate_appearance(&self, parent: Kind, vfs: &ModVfs) -> Result<(), String> {
        if self.width.is_some_and(|w| !(16.0..=1024.0).contains(&w)) {
            return Err(format!("{} · 控件宽度应在 16 至 1024 之间", self.id));
        }
        if !self.icon.is_empty() { image(&self.icon, vfs)?; }
        if self.icon.is_empty() && (matches!(parent, Kind::Menu | Kind::Unit) || self.kind == Control::Image)
            && !matches!(self.command, Some(Command::Forage | Command::Hunt)) { return Err(format!("{} · 缺少图标", self.id)); }
        if self.title.is_empty() && self.command.is_none() && self.native.is_none()
            && !matches!(self.kind, Control::Separator | Control::Image | Control::Inline) {
            return Err(format!("{} · 缺少标题", self.id));
        }
        Ok(())
    }

    //模组只能提交自己的操作，实际权限仍由房主校验。
    pub(super) fn bind(&mut self, parent: Kind, ns: &str, native: &NativeMods, vfs: &ModVfs) -> Result<(), String> {
        let error = |msg: &str| format!("{} · {msg}", self.id);
        if self.id.is_empty() { return Err("控件标识不能为空".into()); }
        if (parent == Kind::Tabs) != (self.kind == Control::Tab)
            || matches!(parent, Kind::Menu | Kind::Unit) && self.kind != Control::Button
            || parent == Kind::Native {
            return Err(error("此面板不支持该控件类型"));
        }
        if self.native.is_some() && (ns != "sh_core" || parent != Kind::Tabs) {
            return Err(error("原生页码由核心包声明"));
        }
        if self.command.is_some() && parent != Kind::Menu { return Err(error("原生命令仅适用于菜单")); }
        let commands = usize::from(self.command.is_some()) + usize::from(!self.action.is_empty()) + usize::from(!self.open.is_empty());
        if commands != usize::from(self.kind == Control::Button) {
            return Err(error("每个按钮必须且只能声明一项 command、action 或 open"));
        }
        if !self.action.is_empty() {
            let hook = native.hooks(Point::Action).iter().find(|h| h.namespace == ns && h.def.id == self.action)
                .ok_or_else(|| error(&format!("找不到本包操作 {}", self.action)))?;
            self.remote = hook.def.remote;
            if self.text.len() > 4096 || self.value.is_some_and(|v| v.unsigned_abs() > (1 << 53)) {
                return Err(error("操作参数超出范围"));
            }
        }
        if !self.open.is_empty() && !owned(&self.open, ns) { return Err(error("只能打开本包的窗口")); }
        self.hook = renderer(ns, &self.renderer, native)?;
        if self.kind == Control::Inline && self.hook.is_none()
            || !matches!(self.kind, Control::Inline | Control::Tab) && self.hook.is_some()
            || self.kind != Control::Tab && !self.widgets.is_empty()
            || self.kind == Control::Tab && self.native.is_none() && self.hook.is_none() && self.widgets.is_empty() {
            return Err(error("绘制回调或子控件与控件类型不匹配"));
        }
        self.validate_appearance(parent, vfs)?;
        bind_list(&mut self.widgets, Kind::Window, ns, native, vfs)
    }
}

impl Catalog {
    //合并后检查引用，允许同一包的前一个窗口打开后一个窗口。
    pub(super) fn finish(&self, native: &NativeMods) -> Result<(), AssetError> {
        if self.theme.frame.is_none() || self.theme.title_bar.is_none()
            || self.theme.title_color.is_none() || self.theme.title_size.is_none() {
            return Err(AssetError::Definition("核心界面主题缺少窗框、标题栏、标题颜色或字号".into()));
        }
        for (kind, names) in [
            (Kind::Menu, &["menu:root", "menu:place", "menu:harvest", "menu:zone", "menu:crafter", "menu:fight"][..]),
            (Kind::Tabs, &["citizen", "workshop", "town"][..]),
            (Kind::Unit, &["unit", "furniture", "building", "hostile", "object"][..]),
            (Kind::Native, &["citizens", "placement", "build", "stockpile", "farm", "pasture", "filling"][..]),
        ] {
            for name in names {
                let id = format!("stonehearth:ui:{name}");
                if !self.panels.get(&id).is_some_and(|p| p.kind == kind || p.replaced) {
                    return Err(AssetError::Definition(format!("核心界面未注册或类型错误 {id}")));
                }
            }
        }
        for p in self.panels.values() {
            let error = |msg: &str| AssetError::Definition(format!("{} · {msg}", p.id));
            let s = &p.style;
            if s.spacing.is_some_and(|n| !(0.0..=64.0).contains(&n))
                || s.size.is_some_and(|size| size.iter().any(|n| !(128.0..=4096.0).contains(n)))
                || s.font_size.is_some_and(|n| !(8.0..=72.0).contains(&n)) {
                return Err(error("窗口尺寸、字号或间距越界"));
            }
            if p.kind == Kind::Window && (p.title.is_empty() || p.hook.is_none() && p.widgets.is_empty()) {
                return Err(error("窗口必须有标题和内容"));
            }
            if !p.replaced && native.hooks(Point::Ui).iter().any(|h| h.def.id == p.id) {
                return Err(error("窗口标识和 DLL 界面回调重复"));
            }
            if p.kind == Kind::Tabs && (p.widgets.is_empty() || p.widgets.len() > 32) {
                return Err(error("标签页数量必须为 1 至 32"));
            }
            if p.kind == Kind::Tabs {
                let count = match p.id.as_str() {
                    "stonehearth:ui:citizen" => 6,
                    "stonehearth:ui:town" => 5,
                    _ => 2,
                };
                if !p.widgets.iter().any(|w| w.subject.is_empty() && w.native.is_none_or(|n| n < count)) {
                    return Err(error("至少保留一个所有玩家都能打开的标签页"));
                }
            }
            if p.kind == Kind::Menu && p.widgets.iter().any(|w| matches!(w.command, Some(Command::Forage | Command::Hunt)))
                && p.id != "stonehearth:ui:menu:harvest" {
                return Err(error("采集指令只能放入采集菜单"));
            }
            for w in p.widgets.iter().chain(p.widgets.iter().flat_map(|w| &w.widgets)) {
                if !w.open.is_empty() && !self.panels.get(&w.open).is_some_and(|p| p.kind == Kind::Window && !p.replaced)
                    && !native.hooks(Point::Ui).iter().any(|h| h.def.id == w.open && h.def.switchable()) {
                    return Err(error(&format!("找不到窗口 {}", w.open)));
                }
            }
        }
        Ok(())
    }
}
