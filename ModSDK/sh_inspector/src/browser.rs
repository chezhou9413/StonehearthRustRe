use super::*;
use std::cell::RefCell;

const KINDS: [(&str, &str); 9] = [
    ("item", "resources"), ("monster", "monsters"), ("creature", "creatures"),
    ("fish", "fish"), ("plant", "plants"), ("camp_prop", "camp_props"),
    ("landmark", "landmarks"), ("job", "jobs"), ("crop", "crops"),
];
const SIZE: usize = 24;

//缓存纯目录信息。单位实例与装备词条始终按可见性重新选取。
struct Entry {
    key: String,
    icon: String,
    name: String,
    search: String,
    scores: [i64; 5],
}

#[derive(Default)]
struct Browser {
    stamp: i64,
    kind: &'static str,
    query: String,
    order: usize,
    loaded: usize,
    entries: Vec<Entry>,
    filtered: Vec<usize>,
    selected: Option<usize>,
    drops: Vec<(String, u8, u16)>,
}

//客户端插件只在当前界面线程保留翻页、搜索和掉落草稿。
thread_local! { static STATE: RefCell<Browser> = RefCell::new(Browser::default()); }

impl Browser {
    //分帧读取大目录，选定页面后不重复遍历全表。
    fn catalogue(&mut self, ui: &Ui<'_>, kind: &'static str, count: usize) {
        let stamp = ui.query("definition_stamp");
        if self.stamp != stamp || self.kind != kind {
            let drops = if self.stamp == stamp { std::mem::take(&mut self.drops) } else { Vec::new() };
            *self = Browser { kind, stamp, drops, ..Default::default() };
            ui.send(UI_RESET, "page", "", 0);
        }
        ui.send(UI_INPUT, "search", "按名称、分类或 URI 搜索", 0);
        let query = ui.read("@search").trim().to_lowercase();
        let order = if kind == "item" {
            ui.send(UI_COMBO, "order", "目录顺序\n伤害 ↓\n价值 ↓\n射程 ↓\n魅力 ↓\n饱食 ↓", 0).clamp(0,5) as usize
        } else { 0 };
        let changed = query != self.query || order != self.order;
        let old_size = self.entries.len();
        for i in self.loaded..count.min(self.loaded + 160) {
            self.loaded += 1;
            if ui.send(SELECT_NTH, kind, "", i as i64) != 1 { continue; }
            let key = ui.read(if kind == "creature" || kind == "fish" { ":key" } else { ":uri" });
            let name = ui.read(":name");
            if name.is_empty() || key.is_empty() { continue; }
            let mut icon = ui.read(":icon");
            if icon.is_empty() { icon = ui.read(":model"); }
            if kind == "landmark" { icon.insert_str(0, "landmark:"); }
            let search = format!("{name} {key} {}", ui.read(":category")).to_lowercase();
            let scores = if kind == "item" {
                [ui.field("atk_x10").max(ui.field("gizmo_damage_x10")), ui.field("worth"),
                 ui.field("range_x10").max(ui.field("gizmo_range_x10")), ui.field("appeal_x10"), ui.field("satiety_x10")]
            } else { [0; 5] };
            self.entries.push(Entry { key, name, icon, search, scores });
        }
        if changed || old_size != self.entries.len() {
            if changed {
                ui.send(UI_RESET, "page", "", 0);
                self.query = query;
                self.order = order;
            }
            self.filtered = (0..self.entries.len()).filter(|&i| self.entries[i].search.contains(&self.query)).collect();
            if order > 0 {
                self.filtered.sort_by_key(|&i| std::cmp::Reverse(self.entries[i].scores[order - 1]));
            }
        }
        if self.loaded < count {
            ui.send(UI_PROGRESS, "load", "读取目录", (self.loaded * 1000 / count) as i64);
        }
    }

    //左键查看，右键开始放置。拖入目标的内容只在本地形成待提交的掉落草稿。
    fn grid(&mut self, ui: &Ui<'_>) {
        let kind = self.kind;
        let quality = if kind == "item" { 1 + ui.send(UI_COMBO, "quality", "普通\n优良\n精良\n大师", 0) } else { 0 };
        let pages = self.filtered.len().div_ceil(SIZE);
        if pages == 0 {
            ui.label("当前没有匹配项");
            return;
        }
        let page = ui.send(UI_PAGE, "page", "", pages as i64) as usize;
        let Some(chunk) = self.filtered.chunks(SIZE).nth(page) else { return };
        let role = if kind == "item" && ui.debug() { "drag" } else { "" };
        let rows: Vec<_> = chunk.iter().map(|&i| {
            let e = &self.entries[i];
            format!("{}\t{}\t{}\t{quality}\t{role}", e.key, e.icon, e.name.replace(['\t','\r','\n'], " "))
        }).collect();
        let selected = ui.send(UI_GRID, "catalogue", &rows.join("\n"), 6);
        if selected != 0 && selected != INVALID {
            self.selected = chunk.get(selected.unsigned_abs() as usize - 1).copied();
        }
        if ui.debug() && matches!(kind, "item" | "monster") { edit::drops(ui, &mut self.drops, quality as u8); }
        let Some(e) = self.selected.and_then(|i| self.entries.get(i)) else { return };
        if ui.send(SELECT, if kind == "item" { "item_preview" } else { kind }, &e.key, quality) != 1 { return; }
        details::show(ui, kind);
        if ui.debug() && kind != "crop" {
            edit::create(ui, kind, &e.key, quality, selected < 0 && selected != INVALID, &self.drops);
        }
    }
}

//实例列表只按页读取，可见性变化时本帧自动剔除失效目标。
fn actors(ui: &Ui<'_>) {
    let types = ["citizen","hostile","pet","wildlife","livestock","visitor","furniture","building","object"];
    let index = ui.send(UI_COMBO, "actor_kind", "居民\n敌人\n战宠\n野生动物\n牲畜\n访客\n家具\n建筑\n实物", 0);
    let Some(kind) = types.get(index as usize) else { return };
    let mut ids = Vec::new();
    let mut labels = Vec::new();
    let count = match *kind {
        "citizen" => ui.query("town_citizens"), "building" => ui.query("town_buildings"),
        "hostile" => ui.query("hostiles"), "object" => ui.query("objects"), "furniture" => ui.query("furniture"),
        _ => ui.send(QUERY, "actor_count", kind, 0),
    };
    if count <= 0 { ui.label("没有可见对象"); return; }
    let page = ui.send(UI_PAGE, &format!("page_{kind}"), "", (count + 23) / 24);
    let start = page * 24;
    for i in start..(start + 24).min(count) {
        if ui.send(SELECT_NTH, kind, "", i) != 1 { break; }
        let id = ui.field("id");
        ids.push(id);
        labels.push(format!("#{id}  {}", ui.read(":name").replace('\n', " ")));
    }
    if ids.is_empty() { ui.label("本页没有可见对象"); return; }
    let at = ui.send(UI_COMBO, kind, &labels.join("\n"), 0);
    if let Some(&id) = ids.get(at as usize) && ui.send(SELECT, kind, "", id) == 1 {
        details::show(ui, kind);
        if *kind == "citizen" && ui.debug() { edit::attributes(ui, id); }
    }
}

//入口按权限展示目录、实例和调试选项。
pub(super) fn show(ui: &Ui<'_>) {
    ui.result();
    let tabs = if ui.debug() { "目录与创造\n场景实例\n调试规则" } else { "内容目录\n场景实例" };
    match ui.send(UI_COMBO, "tab", tabs, 0) {
        0 => {
            let index = ui.send(UI_COMBO, "kind", "物品\n怪物\n生物\n鱼类\n植被\n营地构件\n地标\n职业\n作物", 0);
            if let Some(&(kind, key)) = KINDS.get(index as usize) {
                STATE.with_borrow_mut(|state| {
                    state.catalogue(ui, kind, ui.query(key).max(0) as usize);
                    state.grid(ui);
                });
            }
        }
        1 => actors(ui),
        2 if ui.debug() => edit::rules(ui),
        _ => {}
    }
}
