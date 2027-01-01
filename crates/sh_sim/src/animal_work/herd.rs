use sh_assets::i18n::ExpectText as _;
use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};
use sh_assets::{defs::ResourceCatalog, vanilla::PastureAnimalDef};

use super::{LivestockAnimal, LivestockKind, PastureZone};
use crate::SimEvent;
use crate::calendar::TICKS_PER_HOUR;
use crate::nav::TopologyRegions;
use crate::scheduler::adjacent_or_self_cells;
use crate::voxel_world::VoxelWorld;

//饲料堆属于牧场，不能再被搬运工当作整袋饲料入库。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FeedPile {
    pub cell: IVec3,
    pub servings: u8,
    #[serde(default)]
    pub alternate: Option<crate::ResourceId>,
}

impl FeedPile {
    //默认饲料由牧场指定，替代饲料保留原袋的资源编号。
    pub(super) fn open(cell: IVec3, def: &PastureAnimalDef, kind: crate::ResourceId) -> Self {
        Self { cell, servings: def.feeds[&kind].servings, alternate: (Some(kind) != def.feed_resource).then_some(kind) }
    }

    //取食和渲染共用本堆饲料的定义。
    pub fn food(self, def: &PastureAnimalDef) -> &sh_assets::vanilla::PastureFeed {
        &def.feeds[&self.alternate.or(def.feed_resource).unwrap()]
    }
}

//被牧羊人接管的动物不会同时执行觅食和闲逛。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum HerdAction {
    Roam,
    SeekFeed,
    Eating,
    Waiting,
    Following(u32),
    AwaitingChange(u32),
    Chat { friend: u32, stage: crate::pets::ChatStage },
    ToBed { bed: u32, cell: IVec3 },
    Sleeping { bed: u32, cell: IVec3, warm: bool },
    Relocating,
}

impl LivestockKind {
    //选择前预览和入栏后的模拟读取同一份畜种定义。
    pub fn pasture_definition(self, resources: &ResourceCatalog) -> &PastureAnimalDef {
        let ecology = &resources.vanilla.as_ref().expect_text("sim.animal_work.rangelands_lacked_loaded_species_catalogues").ecology;
        &ecology.pasture_animals[ecology.pasture_indices[self.index()]]
    }

    //引种时检查本城牧羊人的最高等级，已有的畜群不因人员变动而被释放。
    pub fn can_introduce(self, world: &crate::GameWorld, owner: u8) -> bool {
        let def = self.pasture_definition(&world.resources);
        self.habitat(world).pasture && def.feed_resource.is_some()
            && (def.level_requirement == 0 || world.job_staff_stats(owner, crate::JobId::Shepherd).1 >= def.level_requirement)
    }

    //引种、繁育和收获共用当前群系的物种条件。
    pub fn habitat(self, world: &crate::GameWorld) -> sh_assets::habitats::Rule {
        world.resources.habitats.pastures[world.biome.slot as usize][self.index()]
    }

    //按当前季节显示周期范围，固定周期的上下限一致。
    pub fn renewal_hours(self, world: &crate::GameWorld) -> Option<[f32; 2]> {
        let (_, hours) = self.habitat(world).renewable?;
        Some(self.pasture_definition(&world.resources).products.as_ref()
            .map_or([f32::from(hours); 2], |p| p.interval_hours(world.season)))
    }
}

impl PastureZone {
    //小牧场的容量至少能容纳该物种的最低种群。
    pub fn capacity_for(&self, resources: &ResourceCatalog, kind: LivestockKind) -> Option<u32> {
        let def = kind.pasture_definition(resources);
        def.feed_resource?;
        let area = (self.max_xz[0] - self.min_xz[0] + 1) * (self.max_xz[1] - self.min_xz[1] + 1);
        let count = (area as f32 / 100.0 * def.max_per_100_sq).round() as u32;
        Some(count.clamp(def.min_population, def.max_population.unwrap_or(u32::MAX)))
    }

    //已入栏和在途的动物各计一次。牧羊人只补到最低数量，多余栏位留给自然繁育。
    pub(super) fn needs_stock(&self, resources: &ResourceCatalog, herd: &[LivestockAnimal], incoming: usize) -> bool {
        let Some(def) = self.definition(resources) else { return false };
        let residents = herd.iter().filter(|a| a.pasture_id == self.id && a.hp > 0).count();
        residents + incoming < def.min_population.min(self.max_animals) as usize
    }

    //读取当前畜种的地面饲料、热量和繁育周期。
    pub fn definition<'a>(&self, resources: &'a ResourceCatalog) -> Option<&'a PastureAnimalDef> {
        Some(self.animal_kind?.pasture_definition(resources))
    }

    //牧场地面和抬高一格的畜舍地板属于同一栏，实际通行仍由寻路检查。
    pub(crate) fn contains(&self, cell: IVec3) -> bool {
        cell.x >= self.min_xz[0] && cell.x <= self.max_xz[0]
            && cell.z >= self.min_xz[1] && cell.z <= self.max_xz[1]
            && (self.center.y..=self.center.y + 1).contains(&cell.y)
    }

    //归栏后才能取食。栏外个体由牧羊人先找回，避免送去一袋无人取用的饲料。
    pub fn waiting_for_feed(&self, a: &LivestockAnimal, resources: &ResourceCatalog) -> bool {
        a.pasture_id == self.id && a.hp > 0 && a.hungry(resources) && !a.stray && !a.following()
            && self.contains(Vec3::from_array(a.pos).floor().as_ivec3())
    }

    //取货途中只检查是否还有牲畜等着吃，选择落点时再核对栏内通路。
    pub(crate) fn has_hungry_animals(&self, animals: &[LivestockAnimal], resources: &ResourceCatalog) -> bool {
        animals.iter().any(|a| self.waiting_for_feed(a, resources))
    }

    //中心暂时被占用时选离中心最近的栏内落脚点。
    pub(crate) fn destination(&self, terrain: &VoxelWorld) -> Option<IVec3> {
        let center = self.center;
        if terrain.is_walkable(center.x, center.y, center.z) { return Some(center); }
        (self.min_xz[1]..=self.max_xz[1]).flat_map(|z| (self.min_xz[0]..=self.max_xz[0])
            .map(move |x| IVec3::new(x, center.y, z))).filter(|p| terrain.is_walkable(p.x, p.y, p.z))
            .min_by_key(|p| (*p - center).length_squared())
    }

    //优先在同连通域内取中心，受阻或隔离时选离中心最近的可达栏内格。
    pub(super) fn reachable_destination_for(
        &self,
        terrain: &VoxelWorld,
        topology: &TopologyRegions,
        start: IVec3,
        companion: Option<IVec3>,
    ) -> Option<IVec3> {
        let region = match shared_region(terrain, topology, start, companion) {
            Some(0) => return None,
            Some(r) => r,
            None => return self.destination(terrain),
        };
        let center = self.center;
        if terrain.is_walkable(center.x, center.y, center.z) && topology.region_of(center) == region {
            return Some(center);
        }
        (self.min_xz[1]..=self.max_xz[1])
            .flat_map(|z| (self.min_xz[0]..=self.max_xz[0]).map(move |x| IVec3::new(x, center.y, z)))
            .filter(|&p| terrain.is_walkable(p.x, p.y, p.z) && topology.region_of(p) == region)
            .min_by_key(|p| (*p - center).length_squared())
    }

    //收集牧场内与起点同连通域的可达落脚点，供中心寻路受阻时回退。
    pub(super) fn reachable_cells_for(
        &self,
        terrain: &VoxelWorld,
        topology: &TopologyRegions,
        start: IVec3,
        companion: Option<IVec3>,
        exclude: Option<IVec3>,
    ) -> Vec<IVec3> {
        let region = match shared_region(terrain, topology, start, companion) {
            Some(0) => return Vec::new(),
            other => other,
        };
        let y = self.center.y;
        (self.min_xz[1]..=self.max_xz[1])
            .flat_map(|z| (self.min_xz[0]..=self.max_xz[0]).map(move |x| IVec3::new(x, y, z)))
            .filter(|&p| exclude != Some(p)
                && terrain.is_walkable(p.x, p.y, p.z)
                && region.is_none_or(|r| topology.region_of(p) == r))
            .collect()
    }

    //按模拟时钟计算繁育进度与剩余游戏小时，出生位置受阻时保持满进度。
    pub fn breeding_progress(&self, now: u64) -> Option<(f32, f32)> {
        let cycle = self.breeding.as_ref()?;
        let left = cycle.end.saturating_sub(now);
        let progress = 1.0 - left as f32 / (cycle.end - cycle.start) as f32;
        Some((progress, left as f32 / TICKS_PER_HOUR as f32))
    }

    //按登记数量判断繁育条件，已认领的在途牲畜、幼畜和蛋都在册。
    pub(super) fn can_breed(&self, count: u32) -> bool {
        count >= 2 && count < self.max_animals
    }

    //已有计时到期才复核存栏。全栏受阻时每个游戏小时再尝试一次。
    pub(super) fn birth_due(&mut self, now: u64, count: u32) -> bool {
        let Some(cycle) = &self.breeding else { return false };
        if now < cycle.end { return false; }
        if !self.can_breed(count) {
            self.breeding = None;
            return false;
        }
        (now - cycle.end) % TICKS_PER_HOUR == 0
    }

    //开轮时按全栏平均倍率确定周期。蛋没有属性组件，只计入分母。
    pub(super) fn start_breeding<'a>(&mut self, now: u64, count: u32, herd: impl Iterator<Item = &'a LivestockAnimal>,
        def: &PastureAnimalDef, resources: &ResourceCatalog, breeding: u16) {
        if breeding == 0 { return; }
        let rules = &resources.herding;
        let default_rate = resources.animal_care().default_reproduction_rate;
        let mut sum = 0.0;
        for a in herd.filter(|a| a.hp > 0) {
            let Some(stats) = &def.stages.stage(a.growth_left).animal else { continue };
            let mut rate = stats.reproduction_rate.unwrap_or(default_rate);
            if let Some(effect) = a.climate { rate *= effect.reproduction; }
            if a.calories <= stats.malnourished { rate *= rules.starving_reproduction; }
            if a.care_hours > 0.0 { rate *= rules.shepherd(a.improved_care).reproduction_multiplier; }
            sum += rate;
        }
        let seconds = (def.base_repro_hours * 3600.0 * sum / count as f32).round();
        let hours = (seconds / 3600.0 / (f32::from(breeding) / 1000.0)).max(def.min_repro_hours);
        let ticks = (hours * TICKS_PER_HOUR as f32).ceil() as u64;
        self.breeding = Some(now..now + ticks);
    }
}

impl LivestockAnimal {
    //野外领回的成畜保留编号与产毛进度，幼畜和受精蛋使用同一套成长逻辑。
    pub(super) fn new(id: u32, pasture_id: u32, kind: LivestockKind, pos: [f32; 3], growth_left: f32,
                      resources: &ResourceCatalog, seed: u32) -> Self {
        let stage = kind.pasture_definition(resources).stages.stage(growth_left);
        //在册个体以零生命标记死亡，未孵化的蛋只保留存活标识。
        let (hp, calories) = stage.animal.as_ref().map_or((1, 0.0), |a| (a.health, a.max_calories));
        Self {
            id, pasture_id, kind, pos, yaw: 0.0, growth_left, hp,
            renewal_left: 0.0, climate: None, climate_left: 0.0, climate_pulse: 0.0, care_hours: 0.0,
            improved_care: false, care_pulse: 0.0,
            calories, burn_timer: Self::calorie_interval(resources, seed, id),
            social: crate::pets::AnimalSocial::new(stage.animal.as_ref().map_or(0.0, |a| a.social.initial(id))),
            stray: false, activity: HerdAction::Roam,
            idle_timer: 1.5, anim_time: 0.0, moving: false, slaughter_marked: false, path: Default::default(),
        }
    }

    //剪毛不消耗牲畜，只有成年且羊毛长齐的绵羊才能收获。
    pub fn wool_ready(&self, resources: &ResourceCatalog) -> bool {
        self.kind == LivestockKind::Sheep && self.can_slaughter(resources) && self.renewal_left == 0.0
    }

    //蛋尚未挂载动物进食和移动行为。
    pub fn is_egg(&self, resources: &ResourceCatalog) -> bool {
        self.growth_left > 0.0 && self.stage(resources).animal.is_none()
    }

    //由接管者停止当前路径并重置本次动作时钟。
    pub(super) fn stop_for(&mut self, activity: HerdAction) {
        //壁挂寝具离地，起身后要回到入寝时实际走到的栏内格。
        if let HerdAction::Sleeping { cell, .. } = self.activity {
            self.pos = (cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5)).to_array();
        }
        self.activity = activity;
        self.path.clear();
        self.moving = false;
        self.anim_time = 0.0;
    }

    //长大后使用成畜的生命和热量，营养不良时停止产毛。
    pub(super) fn grow(&mut self, hours: f32, events: &mut Vec<SimEvent>, resources: &ResourceCatalog, seed: u32) {
        let was_egg = self.is_egg(resources);
        let before = self.growth_left;
        self.growth_left = (before - hours).max(0.0);
        let mature = before > 0.0 && self.growth_left == 0.0;
        let hatch = was_egg && !self.is_egg(resources);
        if mature || hatch {
            let stats = self.stage(resources).animal.as_ref().expect_text("sim.animal_work.hatched_animal_must_have_physical");
            self.hp = stats.health;
            self.calories = stats.max_calories;
            self.social = crate::pets::AnimalSocial::new(stats.social.initial(self.id));
            self.burn_timer = Self::calorie_interval(resources, seed, self.id);
            self.care_hours = 0.0;
            self.improved_care = false;
            self.care_pulse = 0.0;
            self.anim_time = 0.0;
            if matches!(self.activity, HerdAction::Eating | HerdAction::SeekFeed | HerdAction::Chat { .. }) || self.bed().is_some() {
                self.stop_for(HerdAction::Roam);
                self.idle_timer = 0.0;
            }
        }
        let mut regrown = false;
        if self.kind == LivestockKind::Sheep && self.growth_left <= 0.0 && !self.malnourished(resources) {
            let growing = self.renewal_left > 0.0;
            let renewal = self.climate.map_or(1.0, |effect| effect.renewal);
            self.renewal_left = (self.renewal_left - hours / renewal).max(0.0);
            regrown = growing && self.renewal_left == 0.0;
        }
        if mature || hatch || regrown {
            events.push(SimEvent::AnimalRenewed { pos: Vec3::from_array(self.pos) });
        }
    }
}

//提取起点所在连通域；刚被遮挡时借用邻格连通域，拓扑未建立时交由寻路核实。
fn start_region(terrain: &VoxelWorld, topology: &TopologyRegions, start: IVec3) -> Option<u32> {
    let region = topology.region_of(start);
    if region != 0 { return Some(region); }
    if terrain.is_walkable(start.x, start.y, start.z) { return None; }
    adjacent_or_self_cells(terrain, start)
        .into_iter()
        .map(|cell| topology.region_of(cell))
        .find(|&r| r != 0)
        .or(Some(0))
}

//同时校验牧羊人与随行动物是否处于同一连通域，避免隔墙或跨断崖领取。
fn shared_region(
    terrain: &VoxelWorld,
    topology: &TopologyRegions,
    start: IVec3,
    companion: Option<IVec3>,
) -> Option<u32> {
    let first = start_region(terrain, topology, start);
    let Some(other) = companion else { return first };
    let second = start_region(terrain, topology, other);
    match (first, second) {
        (Some(0), _) | (_, Some(0)) => Some(0),
        (Some(a), Some(b)) if a != b => Some(0),
        (Some(a), _) | (_, Some(a)) => Some(a),
        (None, None) => None,
    }
}

//在拓扑已建立时先过滤不连通的候选目标，避免无效寻路。
pub(super) fn topology_can_reach_any(
    terrain: &VoxelWorld,
    topology: &TopologyRegions,
    start: IVec3,
    goals: &[IVec3],
) -> bool {
    match start_region(terrain, topology, start) {
        Some(0) => false,
        Some(region) => goals.iter().any(|&g| topology.region_of(g) == region),
        None => true,
    }
}
