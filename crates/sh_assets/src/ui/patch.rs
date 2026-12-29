use super::{Control, Kind, NativeMods, Panel, Style, Widget, owned};
use crate::vfs::ModVfs;
use serde::Deserialize;

#[derive(Deserialize)]
pub(super) struct Patch {
    pub target: String,
    #[serde(flatten)]
    pub change: Change,
}

//锚点只在目标面板内查找，多个包可以在同一列表里分别插入和移动控件。
#[derive(Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Change {
    Append { widget: Widget },
    InsertBefore { anchor: String, widget: Widget },
    InsertAfter { anchor: String, widget: Widget },
    MoveBefore { id: String, anchor: String },
    MoveAfter { id: String, anchor: String },
    Hide { anchor: String },
    Replace { anchor: String, widget: Widget },
    Update { anchor: String, title: Option<String>, icon: Option<String>, width: Option<f32> },
    AddTab { tab: Widget },
    Style { style: Style },
    ReplacePanel {
        title: String,
        #[serde(default)] widgets: Vec<Widget>,
        #[serde(default)] renderer: String,
        #[serde(default)] style: Style,
    },
}

impl Panel {
    //锚点拼错或已被其他包移除时停止加载，避免界面静默落到错误位置。
    fn index(&self, id: &str) -> Result<usize, String> {
        self.widgets.iter().position(|w| w.id == id).ok_or_else(|| format!("找不到控件 {id}"))
    }

    //新控件保留命名空间，替换可以沿用原来的锚点。
    fn insert(&mut self, index: usize, mut widget: Widget, ns: &str, native: &NativeMods, vfs: &ModVfs) -> Result<(), String> {
        if !owned(&widget.id, ns) { return Err(format!("{} · 新控件必须使用本包命名空间", widget.id)); }
        widget.bind(self.kind, ns, native, vfs)?;
        if self.widgets.iter().any(|w| w.id == widget.id) { return Err(format!("重复控件 {}", widget.id)); }
        self.widgets.insert(index, widget);
        Ok(())
    }

    //样式修改只写明确提供的属性，接管面板时保留原有的打开与关闭入口。
    pub(super) fn patch(&mut self, change: Change, ns: &str, native: &NativeMods, vfs: &ModVfs) -> Result<(), String> {
        use Change::*;
        let after = matches!(change, InsertAfter { .. } | MoveAfter { .. });
        match change {
            Append { widget } => self.insert(self.widgets.len(), widget, ns, native, vfs)?,
            AddTab { mut tab } => {
                if self.kind != Kind::Tabs { return Err("此面板没有标签栏".into()); }
                tab.kind = Control::Tab;
                self.insert(self.widgets.len(), tab, ns, native, vfs)?;
            }
            InsertBefore { anchor, widget } | InsertAfter { anchor, widget } => {
                let index = self.index(&anchor)? + usize::from(after);
                self.insert(index, widget, ns, native, vfs)?;
            }
            MoveBefore { id, anchor } | MoveAfter { id, anchor } => {
                if id == anchor { return Err(format!("{id} 不能以自身为锚点")); }
                let widget = self.widgets.remove(self.index(&id)?);
                let index = self.index(&anchor)? + usize::from(after);
                self.widgets.insert(index, widget);
            }
            Hide { anchor } => { self.widgets.remove(self.index(&anchor)?); }
            Replace { anchor, mut widget } => {
                let index = self.index(&anchor)?;
                if widget.id.is_empty() { widget.id.clone_from(&anchor); }
                if widget.id != anchor && (!owned(&widget.id, ns) || self.widgets.iter().any(|w| w.id == widget.id)) {
                    return Err(format!("替换控件标识无效 {}", widget.id));
                }
                widget.bind(self.kind, ns, native, vfs)?;
                self.widgets[index] = widget;
            }
            Update { anchor, title, icon, width } => {
                let index = self.index(&anchor)?;
                let w = &mut self.widgets[index];
                if let Some(title) = title { w.title = title; }
                if let Some(icon) = icon { w.icon = icon; }
                if width.is_some() { w.width = width; }
                w.validate_appearance(self.kind, vfs)?;
            }
            Style { style } => self.style.merge(style),
            ReplacePanel { title, widgets, renderer, style } => {
                if self.kind == Kind::Menu || self.replaced {
                    return Err("菜单只能修改单个按钮，其他面板只允许一次完整接管".into());
                }
                self.replaced = true;
                self.kind = Kind::Window;
                self.title = title;
                self.widgets = widgets;
                self.renderer = renderer;
                self.style.merge(style);
                self.bind(ns, native, vfs)?;
            }
        }
        Ok(())
    }
}

impl Style {
    //后加载的包可独立调整颜色、间距和窗口尺寸。
    fn merge(&mut self, patch: Self) {
        self.size = patch.size.or(self.size);
        self.position = patch.position.or(self.position);
        self.spacing = patch.spacing.or(self.spacing);
        self.font_size = patch.font_size.or(self.font_size);
        self.background = patch.background.or(self.background);
        self.border = patch.border.or(self.border);
        self.text_color = patch.text_color.or(self.text_color);
    }
}
