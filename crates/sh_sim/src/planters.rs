use glam::IVec3;
use serde::{Deserialize, Serialize};
use sh_assets::defs::planters::{Planters, Pot, PottedCrop};
use crate::{GameWorld, PlacedFurniture, ResourceId, calendar::TICKS_PER_HOUR, storage::ItemQuality};

mod work;
pub use work::PlanterWork;

//配置与实物分开保存，选了新植株还须等工人带种子到场。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlanterOrder {
    Select(Option<usize>),
    Harvest(bool),
    Tend(bool),
    Whole(bool),
    Collect,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Planter {
    pub selected: Option<usize>,
    pub plant: Option<Plant>,
    pub harvest: bool,
    pub tend: bool,
    pub whole: bool,
    pub stored: Vec<(ResourceId, ItemQuality)>,
}

//时间以世界模拟步记录。收获后保留种子品质和一半照料增益。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Plant {
    pub crop: usize,
    pub stage: usize,
    pub next: Option<u64>,
    pub quality: f32,
    pub ready: u64,
    pub pollinated_until: u64,
    aura_until: u64,
    aura_next: u64,
    seed_quality: f32,
    decay: u64,
    chances: [f32; 4],
}

impl Planter {
    //初始植株由家具定义决定，已种植的装饰盆可以禁止清空。
    fn new(w: &mut GameWorld, owner: u8, defs: &Planters, pot: &Pot) -> Self {
        let [harvest, tend] = pot.planter_type.map_or([pot.harvest, pot.tending], |i| w.town(owner).preferences.planters[i]);
        Self {
            selected: pot.initial, plant: pot.initial.map(|crop| Plant::new(w, owner, defs, crop, 1.0)),
            harvest, tend, whole: false, stored: Vec::new(),
        }
    }
}

//只在进入下一阶段时取随机数，检查状态或打开面板都不会推进随机序列。
fn deadline(w: &mut GameWorld, [base, extra]: [f32; 2], rate: f32) -> u64 {
    let hours = if extra > 0.0 { base + w.next_rand_f32() * extra } else { base };
    w.tick_count + (hours * TICKS_PER_HOUR as f32 / rate).ceil() as u64
}

impl Plant {
    //种植也占用一次照料间隔，但不额外提高品质。
    fn new(w: &mut GameWorld, owner: u8, defs: &Planters, crop: usize, seed_quality: f32) -> Self {
        let mut plant = Self { crop, stage: 0, next: None, quality: seed_quality,
            ready: w.tick_count + (defs.cooldown * TICKS_PER_HOUR as f32).round() as u64,
            pollinated_until: 0, aura_until: 0, aura_next: 0, seed_quality, decay: deadline(w, defs.decay_interval, 1.0),
            chances: [1.0, 0.0, 0.0, 0.0] };
        plant.schedule(w, owner, &defs.crops[crop]);
        plant
    }

    //成熟后只保留额外产物的计时。
    fn schedule(&mut self, w: &mut GameWorld, owner: u8, def: &PottedCrop) {
        let period = if self.stage + 1 < def.stages.len() { Some(def.growth) } else { def.bonus };
        let rate = w.town(owner).crop_growth_mult();
        self.next = period.map(|t| deadline(w, t, rate));
    }

    //授粉与人工照料共享冷却，蜂群不覆盖工匠的品质概率。
    fn tend(&mut self, now: u64, defs: &Planters, amount: f32) {
        self.quality = (self.quality + amount * defs.crops[self.crop].tend).min(5.0);
        self.ready = now + (defs.cooldown * TICKS_PER_HOUR as f32).round() as u64;
    }

    //从高品质向低品质分配概率，不能越过照料者未开放的品质档。
    fn product_quality(&self, w: &mut GameWorld) -> ItemQuality {
        let grade = self.quality.clamp(1.0, 4.0);
        let mut roll = w.next_rand_f32();
        for n in (2..=4).rev() {
            let scale = 1.0 + 2f32.powf(1.0 + grade - n as f32) - 2f32.powi(2 - n);
            roll -= self.chances[n as usize - 1] * scale;
            if roll < 0.0 { return ItemQuality::from_u8(n as u8); }
        }
        ItemQuality::Normal
    }
}

impl PlacedFurniture {
    //读档和增量同步使用同一套容器、作物及库存边界。
    pub(crate) fn valid_planter(&self, w: &GameWorld) -> bool {
        let Some(state) = self.planter.as_deref() else { return true };
        let Some(defs) = &w.crops.planters else { return false };
        let Some(pot) = defs.pots.get(&self.uri) else { return false };
        let allowed = |id| pot.initial == Some(id) || pot.choices.contains(&id);
        state.selected.map_or(pot.clear, allowed) && state.stored.len() <= usize::from(pot.capacity)
            && state.stored.iter().all(|(id, _)| usize::from(id.0) < w.resources.len())
            && state.plant.as_ref().is_none_or(|p| allowed(p.crop) && p.stage < defs.crops[p.crop].stages.len()
                && (0.0..=5.0).contains(&p.quality) && (0.0..=4.0).contains(&p.seed_quality)
                && p.chances.iter().all(|n| (0.0..=1.0).contains(n)))
    }
}

impl GameWorld {
    //每十分钟复查一次已有容器。成熟后留盆的植物在内部暂存少量收获物。
    pub(crate) fn step_planters(&mut self) {
        if self.crops.planters.is_none() || !self.tick_count.is_multiple_of(TICKS_PER_HOUR / 6) { return; }
        let crops = self.crops.clone();
        let defs = crops.planters.as_ref().unwrap();
        for idx in 0..self.furniture.len() {
            let f = &self.furniture[idx];
            if !f.built || f.should_restock { continue; }
            let Some(pot) = defs.pots.get(&f.uri) else { continue };
            let (cell, owner) = (f.cell, f.owner);
            let mut state = self.furniture[idx].planter.take()
                .unwrap_or_else(|| Box::new(Planter::new(self, owner, defs, pot)));
            if let Some(p) = &mut state.plant {
                if let Some(aura) = &defs.aura && p.aura_next > 0 && p.aura_until >= self.tick_count && p.aura_next <= self.tick_count {
                    p.aura_next += u64::from(aura.interval);
                    let center = cell.as_vec3() + glam::Vec3::new(0.5, 0.0, 0.5);
                    for i in 0..self.citizens.len() {
                        let c = &self.citizens[i];
                        if c.race == crate::CitizenRace::Construct || c.pos.distance_squared(center) > aura.radius * aura.radius
                            || self.on_expedition(c) { continue; }
                        let fresh = !c.thoughts.iter().any(|t| t.key == aura.thought);
                        crate::survival::upsert_thought(&mut self.citizens[i], &aura.thought, &aura.label, aura.happiness, aura.hours);
                        if fresh { self.record_stat(i, &aura.statistic, 1); }
                    }
                }
                let d = &defs.crops[p.crop];
                if p.decay <= self.tick_count {
                    p.quality = (p.quality + defs.decay).max(0.0);
                    p.decay = deadline(self, defs.decay_interval, 1.0);
                }
                if p.next.is_some_and(|at| at <= self.tick_count) {
                    if p.stage + 1 < d.stages.len() {
                        p.stage += 1;
                    } else if state.stored.len() < usize::from(pot.capacity) {
                        //成熟植株先积存普通产物，额外掉落只占用剩余空间。
                        let quality = p.product_quality(self);
                        state.stored.push((d.item, quality));
                        let room = usize::from(pot.capacity) - state.stored.len();
                        if room > 0 && let Some(table) = &d.bonus_loot {
                            let loot = self.draw_owned_loot(owner, cell, table).0;
                            state.stored.extend(loot.into_iter().take(room));
                        }
                    }
                    p.schedule(self, owner, d);
                }
            }
            self.furniture[idx].planter = Some(state);
        }
    }

    //树种和菌种凭实物栽种，其他品种须由本城学会，隐藏品种解锁后才显示。
    pub fn can_select_planter_crop(&self, owner: u8, crop: &PottedCrop) -> bool {
        (!crop.hidden && crop.seed.is_some()) || self.crop_known(owner, &crop.key)
    }

    //联机指令须匹配所属城镇、当前容器和允许栽培的品种。
    pub fn configure_planter(&mut self, owner: u8, id: u32, order: PlanterOrder) -> bool {
        let crops = self.crops.clone();
        let Some(defs) = &crops.planters else { return false };
        let Some(i) = self.furniture.iter().position(|f| f.id == id && f.built && !f.should_restock && f.owner == owner)
            else { return false };
        let f = &self.furniture[i];
        let Some(pot) = defs.pots.get(&f.uri) else { return false };
        if let PlanterOrder::Select(choice) = order
            && !choice.map_or(pot.clear, |n| pot.choices.contains(&n)
                && self.can_select_planter_crop(owner, &defs.crops[n])) { return false; }
        if matches!(order, PlanterOrder::Whole(_)) {
            let selected = f.planter.as_ref().map_or(pot.initial, |s| s.selected);
            if !selected.is_some_and(|n| defs.crops[n].plant.is_some()) { return false; }
        }
        if order == PlanterOrder::Collect && f.planter.as_ref().is_none_or(|s| s.stored.is_empty()) {
            return false;
        }
        if f.planter.is_none() {
            self.furniture[i].planter = Some(Box::new(Planter::new(self, owner, defs, pot)));
        }
        let state = self.furniture[i].planter.as_mut().unwrap();
        match order {
            PlanterOrder::Select(v) => { state.selected = v; state.whole = false; }
            PlanterOrder::Harvest(v) => state.harvest = v,
            PlanterOrder::Tend(v) => state.tend = v,
            PlanterOrder::Whole(v) => state.whole = v,
            PlanterOrder::Collect => {
                let out = std::mem::take(&mut state.stored);
                self.drop_gathered_items(owner, self.furniture[i].cell, out);
            }
        }
        if let Some(job) = crate::JobId::by_alias(&self.resources, &defs.job) { self.request_job(owner, job); }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        true
    }

    //蜂群只访问本城有效植株，人工照料开关不影响授粉。
    pub(crate) fn pollinatable_planters(&self, owner: u8, center: IVec3, range: i32) -> impl Iterator<Item=usize> + '_ {
        self.furniture.iter().enumerate().filter_map(move |(i, f)| {
            let defs = self.crops.planters.as_ref()?;
            let p = f.planter.as_ref()?.plant.as_ref()?;
            (f.built && !f.should_restock && f.owner == owner && (f.cell - center).abs().max_element() <= range
                && self.tick_count >= p.ready && defs.crops[p.crop].pollination).then_some(i)
        })
    }

    //授粉计分按该容器的一次正常收获量计算。
    pub(crate) fn pollinate_planter(&mut self, idx: usize, grade: u8) -> u32 {
        let Some(defs) = &self.crops.planters else { return 0 };
        let f = &mut self.furniture[idx];
        let Some(p) = f.planter.as_mut().and_then(|s| s.plant.as_mut()) else { return 0 };
        if p.ready > self.tick_count || !defs.crops[p.crop].pollination { return 0; }
        p.tend(self.tick_count, defs, grade as f32);
        p.pollinated_until = self.tick_count + 16 * TICKS_PER_HOUR;
        u32::from(defs.pots[&f.uri].yield_count)
    }
}
