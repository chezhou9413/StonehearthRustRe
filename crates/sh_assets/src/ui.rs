use crate::{error::{AssetError, Result}, manifest::ModRegistry, native::{NativeMods, Point}, vfs::ModVfs};
use serde::Deserialize;
use std::collections::BTreeMap;

mod patch;
mod validate;

//原生指令的语义由客户端实现，图标、次序和所在菜单由核心包决定。
#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Command {
    Town, Citizens, Build, Place, Harvest, Zone, Crafter, Fight, Multiplayer, Bulletins, Assignments,
    Furniture, Ladder, Fence, Loot, PackFurniture, Uproot, Cancel, Gather, MineTunnel, MineCustom, Clear, Forage, Hunt,
    Stockpile, Farm, Trapping, Pasture, LayGrass, Carpenter, Weaver, Mason, Blacksmith, Cook, Potter,
    Herbalist, Engineer, Geomancer, Alert, Red, Blue, Green, Yellow,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Menu, Tabs, Unit, Native,
    #[default] Window,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Control {
    #[default] Button,
    Label, Heading, Separator, Image, Inline, Tab,
}

//模组的内容区可复用宿主皮肤，也能单独设置背景、边框、文字与间距。
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Style {
    pub size: Option<[f32; 2]>,
    pub position: Option<[f32; 2]>,
    pub spacing: Option<f32>,
    pub font_size: Option<f32>,
    pub background: Option<[u8; 4]>,
    pub border: Option<[u8; 4]>,
    pub text_color: Option<[u8; 4]>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Theme {
    pub frame: Option<String>,
    pub title_bar: Option<String>,
    pub title_color: Option<[u8; 4]>,
    pub title_size: Option<f32>,
}

//只有核心包能指定原生页码。扩展页可以完全由数据组成，也可以交给本包的绘制回调。
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Widget {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: Control,
    #[serde(alias = "tooltip")]
    pub title: String,
    pub icon: String,
    pub width: Option<f32>,
    pub subject: Vec<String>,
    pub command: Option<Command>,
    pub native: Option<u8>,
    pub action: String,
    pub open: String,
    pub text: String,
    pub value: Option<i64>,
    pub renderer: String,
    pub widgets: Vec<Widget>,
    #[serde(skip)] pub hook: Option<usize>,
    #[serde(skip)] pub remote: bool,
}

impl Widget {
    //空筛选匹配所有职业或实体。
    pub fn matches(&self, subject: &str) -> bool {
        self.subject.is_empty() || self.subject.iter().any(|s| s == subject)
    }

    //底栏默认保留原版图标高度。
    pub fn menu_width(&self) -> f32 { self.width.unwrap_or(60.0) }
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Panel {
    pub id: String,
    pub title: String,
    pub kind: Kind,
    pub style: Style,
    pub widgets: Vec<Widget>,
    pub renderer: String,
    #[serde(skip)] pub hook: Option<usize>,
    #[serde(skip)] pub replaced: bool,
}

impl Panel {
    //菜单排布以同一份间距计算命中框和预留宽度。
    pub fn gap(&self) -> f32 { self.style.spacing.unwrap_or(4.0) }
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Document {
    panels: Vec<Panel>,
    patches: Vec<patch::Patch>,
    theme: Theme,
}

#[derive(Default)]
pub struct Catalog {
    pub panels: BTreeMap<String, Panel>,
    pub theme: Theme,
    pub events: Vec<usize>,
    //按注册顺序为同一位置保留多个回调。
    pub slots: BTreeMap<String, Vec<usize>>,
}

impl Catalog {
    //跟随模组加载顺序合并。所有绘制和操作引用在切换内容包前完成校验。
    pub(crate) fn load(vfs: &ModVfs, registry: &ModRegistry, native: &NativeMods) -> Result<Self> {
        let mut out = Self::default();
        for package in registry.summaries() {
            let Some(path) = &package.ui_defs else { continue };
            let doc: Document = registry.definition(vfs, path)?;
            let ns = &package.namespace;
            out.merge(doc, ns, native, vfs)
                .map_err(|msg| AssetError::Definition(format!("{path} · {msg}")))?;
        }
        for (index, hook) in native.hooks(Point::Ui).iter().enumerate() {
            if hook.def.panel == "inline" && hook.def.subject.starts_with("slot:") {
                for slot in hook.def.subject.split('|') {
                    if !matches!(slot, "slot:citizen_header" | "slot:equipment" | "slot:morale"
                        | "slot:workshop_output" | "slot:storage_hover" | "slot:selection" | "slot:developer") {
                        return Err(AssetError::Definition(format!("{} · 未登记的界面插入位置 {slot}", hook.def.id)));
                    }
                    out.slots.entry(slot.to_owned()).or_default().push(index);
                }
            }
            if hook.def.panel != "event" { continue; }
            for target in hook.def.subject.split('|') {
                if !out.panels.contains_key(target) {
                    return Err(AssetError::Definition(format!("{} · 未注册的界面事件目标 {target}", hook.def.id)));
                }
            }
            out.events.push(index);
        }
        out.finish(native)?;
        Ok(out)
    }

    //先登记本包窗口，再依次修改已加载的面板。
    fn merge(&mut self, doc: Document, ns: &str, native: &NativeMods, vfs: &ModVfs) -> std::result::Result<(), String> {
        self.theme.merge(doc.theme, vfs)?;
        for mut panel in doc.panels {
            if ns != "sh_core" && (panel.kind != Kind::Window || !owned(&panel.id, ns)) {
                return Err(format!("{} · 自定义窗口必须使用本包命名空间", panel.id));
            }
            if panel.id.is_empty() || self.panels.contains_key(&panel.id) {
                return Err(format!("窗口标识为空或重复 {}", panel.id));
            }
            panel.bind(ns, native, vfs)?;
            self.panels.insert(panel.id.clone(), panel);
        }
        for patch in doc.patches {
            let name = &patch.target;
            let panel = self.panels.get_mut(name).ok_or_else(|| format!("找不到面板 {name}"))?;
            panel.patch(patch.change, ns, native, vfs).map_err(|msg| format!("{name} · {msg}"))?;
        }
        Ok(())
    }
}

//绑定在当前包名下的回调和控件才能接收本包的操作。
fn owned(id: &str, ns: &str) -> bool {
    id.split_once(':').is_some_and(|(prefix, key)| prefix == ns && !key.is_empty())
}
