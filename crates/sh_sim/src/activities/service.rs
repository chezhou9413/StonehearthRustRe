use glam::IVec3;
use crate::{CitizenTask, GameWorld, PlacedFurniture, ResourceCatalog, ResourceId, storage::{FoodState, ItemQuality}};
use super::{Activity, TICKS_PER_HOUR};

impl PlacedFurniture {
    //摆上桌沿用原物的保质期，搬动已经开封的餐盘不重置份数。
    pub(crate) fn place_portions(&mut self, res: &ResourceCatalog, mut food: FoodState) {
        if self.activity.is_some() { return; }
        let Some(rule) = res.activities.service.get(&self.uri) else { return };
        food.portions = rule.count;
        self.activity = Some(Box::new(Activity::Servings(food)));
    }

    //已开封的餐盘仍可搬迁，但不能重新入库为满盘。
    pub fn open_servings(&self, res: &ResourceCatalog) -> bool {
        self.servings().is_some_and(|s| s.portions < res.activities.service[&self.uri].count)
    }

    //只有已开始供餐的设施才有可用份数。
    pub fn servings(&self) -> Option<FoodState> {
        match self.activity.as_deref()? { Activity::Servings(food) => Some(*food), _ => None }
    }
}

impl GameWorld {
    //只有可自动分杯的单格饮具能摆上桌，桶和其他大型供饮设施仍需地面支撑。
    pub fn tabletop_drink(&self, uri: &str) -> bool {
        self.resources.activities.service.get(uri).is_some_and(|s| s.cup.is_some())
            && self.resources.find(uri).and_then(|id| self.resources.get(id).meta.furniture.as_ref())
                .is_some_and(|s| s.footprint.x == 1 && s.footprint.z == 1)
    }

    //鼠标拾取和房主安装校验都只接受稳固且尚未安排搬走的桌面。
    pub fn serving_table(&self, surface: IVec3) -> Option<&PlacedFurniture> {
        self.furniture.iter().find(|f| f.built && !f.should_restock && f.cell.y <= surface.y
            && f.shape(&self.resources).is_some_and(|s| s.is_table)
            && f.covers_cell(&self.resources, surface) && !f.covers_cell(&self.resources, surface + IVec3::Y)
            && !self.fixture_relocating(f.id) && !self.dismantling_fixture(f))
    }

    //包括已下单但尚未送到的饮具，移走饮具后才可搬动或收起桌子。
    pub(crate) fn drinks_on<'a>(&'a self, table: &'a PlacedFurniture) -> impl Iterator<Item = u32> + 'a {
        let items = if table.built && table.shape(&self.resources).is_some_and(|s| s.is_table) {
            &self.furniture[..]
        } else { &[] };
        items.iter().filter(move |f| f.cell.y > table.cell.y && self.tabletop_drink(&f.uri)
            && table.covers_cell(&self.resources, f.cell - IVec3::Y)).map(|f| f.id)
    }

    //按配置初始化供餐，检查过期和耗尽。搬迁中保留余量和期限。
    pub(crate) fn step_servings(&mut self) {
        if self.resources.activities.service.is_empty() || !self.tick_count.is_multiple_of(TICKS_PER_HOUR / 6) { return; }
        let res = self.resources.clone();
        for idx in (0..self.furniture.len()).rev() {
            let f = &self.furniture[idx];
            if !f.built || f.should_restock { continue; }
            let Some(d) = res.activities.service.get(&f.uri) else { continue };
            if let Some(food) = f.servings() {
                if (!food.expired(self.tick_count) && food.portions > 0) || self.fixture_relocating(f.id)
                    || self.dismantling_fixture(f) { continue; }
                if let Some(uri) = &d.empty {
                    self.replace_fixture(idx, uri.clone());
                } else {
                    let id = res.find(&f.uri).unwrap();
                    let old = self.remove_furniture_raw(idx);
                    if d.replace { self.request_fixture_replacement(&old, id); }
                }
                self.ledger.mark_dirty();
            } else {
                let mut food = crate::scheduler::fresh_food(self, res.find(&f.uri).unwrap(), f.quality);
                food.portions = d.count;
                self.furniture[idx].activity = Some(Box::new(Activity::Servings(food)));
            }
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        }
    }

    //同一份餐食不能分给两个已在路上的居民。
    pub(crate) fn table_servings(&self, owner: u8, drinks: bool) -> impl Iterator<Item = (usize, ResourceId, FoodState)> + '_ {
        let active = !self.resources.activities.service.is_empty();
        let mut orders = std::collections::BTreeMap::<u32, u16>::new();
        if active {
            for c in &self.citizens {
                let target = match c.task {
                    CitizenTask::SeekFood { container: Some((id, _)), .. } => Some(id),
                    CitizenTask::ConsumeNeed(job) => job.box_pickup().map(|(id, ..)| id),
                    _ => None,
                };
                if let Some(id) = target { *orders.entry(id).or_default() += 1; }
            }
        }
        let tables = if active { &self.furniture[..] } else { &[] };
        tables.iter().enumerate().filter_map(move |(idx, f)| {
            let mut food = f.servings()?;
            if f.owner != owner || !f.built || f.should_restock || food.expired(self.tick_count)
                || self.dismantling_fixture(f) || self.fixture_relocating(f.id) { return None; }
            let rule = &self.resources.activities.service[&f.uri];
            if rule.cup.is_some() != drinks { return None; }
            if let Some(&n) = orders.get(&f.id) { food.portions = food.portions.saturating_sub(n); }
            (food.portions > 0).then_some((idx, rule.item.unwrap(), food))
        })
    }

    //在动作完成时取一份。后续统一撤盘，避免在遍历餐具时移动家具下标。
    pub(crate) fn serve_one(&mut self, owner: u8, id: u32, kind: ResourceId, grade: ItemQuality) -> Option<FoodState> {
        let idx = self.furniture.iter().position(|f| f.id == id && f.owner == owner && f.built && !f.should_restock
            && f.quality == grade && !self.dismantling_fixture(f) && !self.fixture_relocating(id))?;
        let f = &mut self.furniture[idx];
        let Activity::Servings(food) = f.activity.as_deref_mut()? else { return None };
        let rule = &self.resources.activities.service[&f.uri];
        if rule.item != Some(kind) || food.portions == 0 || food.expired(self.tick_count) { return None; }
        let old = *food;
        food.portions -= 1;
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        Some(old)
    }
}
