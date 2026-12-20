use sh_assets::components::{ComponentDef, Kind, Values};
use sh_mod_api::{COMP_ADD, COMP_ATTACH, COMP_GET, COMP_HAS, COMP_REMOVE, COMP_SET, COMP_TEXT, INVALID};
use sh_sim::mod_components::{Object, key};
use super::{Inspector, Selected};

impl<'a> Inspector<'a> {
    //同一回调复用清单，按实物编号排序，搬运交接时一个编号只列一次。
    pub fn objects(&self) -> &[Object] {
        self.objects.get_or_init(|| {
            let mut objects = Vec::new();
            self.world.visit_mod_objects(Some(self.owner), |o| objects.push(o));
            objects.sort_unstable_by_key(|o| o.id);
            objects.dedup_by_key(|o| o.id);
            objects
        })
    }

    //只允许定义包写入，其他包可用完整名称查询与当前实体匹配的组件。
    fn resolve(&self, name: &str, write: bool) -> Option<(u64, &'a ComponentDef)> {
        let full;
        let name = if let Some((ns, _)) = name.split_once(':') {
            if write && ns != self.ns { return None; }
            name
        } else {
            full = format!("{}:{name}", self.ns);
            &full
        };
        let r = &self.world.resources;
        let d = r.components.get(name)?;
        let (kind, id, subject) = match self.selection? {
            Selected::Citizen(c) => {
                if let Some(id) = &d.race && id != c.race.id(r.vanilla.as_ref()?) { return None; }
                (Kind::Citizen, c.id, c.job.alias(r))
            }
            Selected::Building(b) => (Kind::Building, b.id, ""),
            Selected::Station(f) => (Kind::Furniture, f.id, f.uri.as_str()),
            Selected::Object(o) => (Kind::Object, o.id, r.get(o.kind).uri.as_str()),
            _ => return None,
        };
        (kind == d.entity && (d.subject.is_empty() || subject == d.subject)).then(|| (key(kind, id), d))
    }

    //同一回调可以读到自己刚写入的值，已移除的组件不能读回旧记录。
    fn current(&self, entity: u64, d: &ComponentDef) -> Option<&Values> {
        if !self.edits.is_empty() && let Some(value) = self.edits.get(&(entity, d.id.clone())) {
            return value.as_ref();
        }
        self.world.mod_state.components.read(entity, &d.id)
    }

    //未挂载的手动组件没有字段，自动组件即使没有记录也可直接读默认值。
    pub(super) fn read_component(&self, op: u32, name: &str, field: &str) -> Option<i64> {
        let Some((entity, d)) = self.resolve(name, false) else { return (op == COMP_HAS).then_some(0) };
        let row = self.current(entity, d);
        let present = row.is_some() || d.automatic;
        if op == COMP_HAS { return Some(present.into()); }
        if op != COMP_GET || !present { return None; }
        let default = d.defaults.numbers.get(field)?;
        Some(*row.and_then(|r| r.numbers.get(field)).unwrap_or(default))
    }

    //文本通过现有的长度查询与缓冲区拷贝接口返回。
    pub(super) fn component_text(&self, path: &str) -> Option<&str> {
        let (name, field) = path.split_once('/')?;
        let (entity, d) = self.resolve(name, false)?;
        let row = self.current(entity, d);
        if row.is_none() && !d.automatic { return None; }
        let default = d.defaults.texts.get(field)?;
        Some(row.and_then(|r| r.texts.get(field)).unwrap_or(default))
    }

    //只暂存和默认值不同的字段。手动组件即使没有覆盖值，也要记住挂载状态。
    pub(crate) fn write_component(&mut self, op: u32, a: &str, b: &str, n: i64) -> Option<i64> {
        let (name, field) = if op == COMP_TEXT { a.split_once('/')? } else { (a, b) };
        let (entity, d) = self.resolve(name, true)?;
        let old = self.current(entity, d);
        let present = d.automatic || old.is_some();
        let next = match op {
            COMP_ATTACH if present => return Some(1),
            COMP_ATTACH => Some(Values::default()),
            COMP_REMOVE => None,
            COMP_SET | COMP_ADD | COMP_TEXT if present => {
                let mut row = old.cloned().unwrap_or_default();
                if op == COMP_TEXT {
                    let default = d.defaults.texts.get(field)?;
                    if b == default { row.texts.remove(field); }
                    else { row.texts.insert(field.to_owned(), b.to_owned()); }
                } else {
                    let default = *d.defaults.numbers.get(field)?;
                    let value = if op == COMP_ADD {
                        row.numbers.get(field).copied().unwrap_or(default).checked_add(n)?
                    } else { n };
                    if value == INVALID { return None; }
                    if value == default { row.numbers.remove(field); }
                    else { row.numbers.insert(field.to_owned(), value); }
                }
                if d.automatic && row.numbers.is_empty() && row.texts.is_empty() { None } else { Some(row) }
            }
            _ => return None,
        };
        self.edits.insert((entity, d.id.clone()), next);
        Some(1)
    }
}
