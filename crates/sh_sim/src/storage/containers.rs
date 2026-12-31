use sh_assets::i18n as lang;
use serde::{Deserialize, Serialize};
use sh_assets::defs::{ResourceCatalog, ResourceId};

//物品品质从普通到杰作依次编号。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
#[repr(u8)]
pub enum ItemQuality {
    #[default]
    Normal = 1,
    Fine = 2,
    Excellent = 3,
    Masterwork = 4,
}

impl ItemQuality {
    pub fn from_u8(v: u8) -> Self {
        match v {
            2 => Self::Fine,
            3 => Self::Excellent,
            4 => Self::Masterwork,
            _ => Self::Normal,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => lang::tr("sim.storage.normal"),
            Self::Fine => lang::tr("sim.storage.fine"),
            Self::Excellent => lang::tr("sim.storage.excellent"),
            Self::Masterwork => lang::tr("sim.storage.master"),
        }
    }

    //先按品质对每件物品的价值取整，库存与商人共用该数值。
    pub fn net_worth(self, resources: &ResourceCatalog, base: u32) -> u32 {
        self.adjust_worth(resources, f64::from(base)) as u32
    }

    //商店先套商品倍率，精良品按品质取整后才进位到五金币。
    pub(crate) fn adjust_worth(self, resources: &ResourceCatalog, base: f64) -> f64 {
        if self == Self::Normal { return base; }
        let bonus = resources.workshop_rules().quality_worth_bonus[self as usize - 1];
        (base * (1.0 + bonus)).round()
    }

    //库存评分只给没有标价的物品一分，显式标价为零的物品保持零分。
    pub(crate) fn inventory_score(self, resources: &ResourceCatalog, meta: &sh_assets::vanilla::items::ItemMeta) -> u32 {
        if !meta.counts_toward_net_worth { return 0; }
        if !meta.has_gold_value { return 1; }
        self.net_worth(resources, meta.net_worth_gold)
    }

    //品质改善负美观值时最多抵消到零，对负数也按加半取下整。
    pub fn appeal(self, resources: &ResourceCatalog, base: f32) -> f32 {
        if self == Self::Normal { return base; }
        let bonus = resources.workshop_rules().quality_appeal_bonus[self as usize - 1];
        let adjusted = if base < 0.0 { (base + base.abs() * bonus).min(0.0) } else { base * (1.0 + bonus) };
        (adjusted + 0.5).floor()
    }

    //已摆放物品先按品质计分，植物再套用观察者所在城镇的加成。
    pub fn placed_appeal(self, resources: &ResourceCatalog, id: ResourceId, plant_mult: f32) -> f32 {
        let meta = &resources.get(id).meta;
        let value = self.appeal(resources, meta.appeal);
        if plant_mult != 1.0 && meta.raw_category == "plants" {
            (value * plant_mult + 0.5).floor()
        } else { value }
    }
}

//按固定模拟步记录保质期。零截止时间表示物品没有腐败规则。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoodState {
    pub expires_at: u64,
    pub portions: u16,
    //田间装篮时的实际收获量。非农产品没有这项记录。
    pub harvest_stacks: u16,
}

impl FoodState {
    //随机设置初始新鲜度，首次扣减与全城下一个整点对齐；shelf_mult 为经模组补丁后的品质保质倍率。
    pub(crate) fn fresh_in_biome(meta: &sh_assets::vanilla::ItemMeta, tick: u64, rate: f32, roll: f32, shelf_mult: f32) -> Self {
        use crate::calendar::TICKS_PER_HOUR;
        let portions = meta.food.as_ref().map_or(0, |spec| spec.servings);
        let expires_at = meta.decay.as_ref().filter(|_| rate > 0.0).map_or(0, |rule| {
            let [min, max] = rule.initial;
            let value = min + ((roll * (max - min + 1) as f32) as u32).min(max - min);
            let hours = ((value as f32 / rate) * shelf_mult).ceil() as u64;
            (tick / TICKS_PER_HOUR).saturating_add(hours.max(1)).saturating_mul(TICKS_PER_HOUR)
        });
        Self { portions, harvest_stacks: 0, expires_at }
    }

    //物品品质变化时按新旧保质倍率折算剩余保质期，避免先按普通品质生成后漏乘品质倍率。
    pub(crate) fn rescale_expiry(&mut self, tick: u64, old_mult: f32, new_mult: f32) {
        if self.expires_at == 0 || (old_mult - new_mult).abs() <= 1e-6 { return; }
        let remaining = self.expires_at.saturating_sub(tick) as f32;
        let ratio = if old_mult > 0.0 { new_mult / old_mult } else { 1.0 };
        self.expires_at = tick.saturating_add((remaining * ratio).round().max(1.0) as u64);
    }

    //显示阶段和模拟都按整小时计算，不让模型在小时中途提前切换。
    pub fn decaying(self, tick: u64, rate: f32, trigger: u32) -> bool {
        use crate::calendar::TICKS_PER_HOUR;
        if self.expires_at == 0 || tick >= self.expires_at { return false; }
        let hours = (self.expires_at / TICKS_PER_HOUR) - (tick / TICKS_PER_HOUR);
        hours as f32 * rate <= trigger as f32
    }

    //饮品开封后才记录余杯，未开封的非食物保持零份。
    pub(crate) fn intact(self, meta: &sh_assets::vanilla::ItemMeta) -> bool {
        meta.food.as_ref().map_or(self.portions == 0, |spec| self.portions == self.full_portions(spec))
    }

    //一篮可以未装满就离开农田，是否开封按装篮时能分出的餐数判断。
    pub fn full_portions(self, spec: &sh_assets::vanilla::items::FoodSpec) -> u16 {
        if self.harvest_stacks == 0 { spec.servings } else { self.harvest_stacks.div_ceil(spec.stacks_per_serving) }
    }

    //期限为零表示永久保鲜，排在所有有期限的物品之后。
    pub(crate) fn expiry_order(self) -> u64 {
        self.expires_at.wrapping_sub(1)
    }

    //相同口味先吃开封的餐篮，再看保质期。
    pub(crate) fn meal_order(self, spec: &sh_assets::vanilla::items::FoodSpec) -> (bool, u64) {
        (self.portions >= self.full_portions(spec), self.expiry_order())
    }

    //追加同类收获时保留第一株确定的保质期。
    pub(crate) fn add_harvest(&mut self, count: u16, food: Option<&sh_assets::vanilla::items::FoodSpec>) {
        self.harvest_stacks += count;
        if let Some(spec) = food { self.portions = self.full_portions(spec); }
    }

    //无保质期的物品不参与腐败扫描。
    pub fn expired(self, tick: u64) -> bool {
        self.expires_at != 0 && tick >= self.expires_at
    }
}

//自制品保留工匠姓名，商队精良品保留原产城镇。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ItemAuthor {
    Crafter(String),
    Town(String),
}

//背包或箱柜中的物品数量和每件内的食物份数分别保存。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CarriedItem {
    //只有保存过组件的实物才需要跨搬运的身份。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub component_id: Option<std::num::NonZeroU32>,
    pub kind_idx: u16,
    pub quality: ItemQuality,
    //指向制作时刻写下的署名，普通品质和无署名物品为空。
    pub maker: Option<u32>,
    pub stacks_left: u16,
    pub food: FoodState,
    //施工和拆除的余料记录可砌格数。零表示一件未开封的物品。
    pub build_voxels: u16,
}

impl CarriedItem {
    //只在新物品生成时抽取保质期，搬运和归还直接沿用实物。
    pub(crate) fn fresh(world: &mut crate::GameWorld, kind: ResourceId, quality: ItemQuality) -> Self {
        Self { food: crate::scheduler::fresh_food(world, kind, quality), ..Self::new(kind, quality, 1) }
    }

    //批次完成后调整品质，保留已经消耗的新鲜度。
    pub(crate) fn change_quality(&mut self, catalog: &ResourceCatalog, tick: u64, grade: ItemQuality) {
        if self.quality == grade { return; }
        let curve = catalog.modifiers.for_item(self.resource_id()).food_shelf_life;
        self.food.rescale_expiry(tick, curve[self.quality as usize - 1], curve[grade as usize - 1]);
        self.quality = grade;
    }

    //同堆中只有第一件可能已开封，后面的整件沿用该堆的保质期。
    pub(crate) fn unopened_unit(self, catalog: &ResourceCatalog) -> Self {
        let mut unit = Self { stacks_left: 1, ..self };
        unit.food.portions = catalog.get(unit.resource_id()).meta.food.as_ref().map_or(0, |f| unit.food.full_portions(f));
        unit
    }

    //构造给定数量的同类物品。
    #[inline]
    pub fn new(kind: ResourceId, quality: ItemQuality, stacks_left: u16) -> Self {
        Self {
            kind_idx: kind.0,
            component_id: None,
            quality,
            maker: None,
            stacks_left: stacks_left.max(1),
            food: FoodState::default(),
            build_voxels: 0,
        }
    }

    #[inline]
    pub fn resource_id(self) -> ResourceId {
        ResourceId(self.kind_idx)
    }
}

//箱柜按实物保管库存和预约，链接组只共享筛选条件。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ContainerStorage {
    pub fuel: Option<Box<super::fuel::FuelBin>>,
    pub capacity: usize,
    pub is_input_bin: bool,
    #[serde(default)]
    pub is_output_box: bool,
    pub is_pet_bowl: bool,
    pub single_filter: bool,
    //一般仓储按目录编号选货，未指定分类时接受本目录全部物资。
    pub filter_list: u16,
    pub limit_all: bool,
    pub categories: Option<Vec<u16>>,
    //炉具的燃料种类由工位定义单独限制。
    pub filter_mask: u64,
    pub items: Vec<CarriedItem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub installation_claims: Vec<(u32, CarriedItem)>,
    pub reserved_slots: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_group: Option<u32>,
}

impl ContainerStorage {
    pub fn new(capacity: usize, is_input_bin: bool) -> Self {
        Self::new_with_flags(capacity, is_input_bin, false, is_input_bin)
    }

    //输入箱等待玩家选择目标原料，输出箱与普通箱柜默认全收。
    pub fn new_with_flags(capacity: usize, is_input_bin: bool, is_output_box: bool, single_filter: bool) -> Self {
        Self {
            fuel: None,
            capacity,
            is_input_bin,
            is_output_box,
            is_pet_bowl: false,
            single_filter,
            filter_list: 0,
            limit_all: false,
            categories: (is_input_bin || single_filter).then(Vec::new),
            filter_mask: 0,
            items: Vec::new(),
            installation_claims: Vec::new(),
            reserved_slots: 0,
            link_group: None,
        }
    }

    //从已核对过的货位取一整件。开过的食物留在原堆，只取后面的完整份。
    pub(crate) fn take_unit_at(&mut self, slot: usize, catalog: &ResourceCatalog) -> CarriedItem {
        let unit = self.items[slot].unopened_unit(catalog);
        self.items[slot].stacks_left -= 1;
        if self.items[slot].stacks_left == 0 { self.items.swap_remove(slot); }
        unit
    }

    //食物每件独立占槽，保留各自的保质期和剩余份数。
    pub fn push_unit(&mut self, item: CarriedItem) -> bool {
        if self.used_slots() >= self.capacity {
            return false;
        }
        let unit = CarriedItem { stacks_left: 1, ..item };
        //燃料从尾部取用，后送到的实物排在已预约的燃料之后。
        match &mut self.fuel {
            Some(bin) => bin.items.insert(0, unit),
            None => self.items.push(unit),
        }
        true
    }

    //专用燃料与普通货物共用搬运容量和在途预约。
    pub fn used_slots(&self) -> usize {
        self.items.len() + self.installation_claims.len() + self.fuel.as_ref().map_or(0, |bin| bin.items.len())
    }

    //预约安装的实物仍在箱中，未送到的预留空位不显示物品。
    pub fn stored_items(&self) -> impl Iterator<Item = &CarriedItem> {
        self.items.iter().chain(self.installation_claims.iter().map(|(_, item)| item))
            .chain(self.fuel.iter().flat_map(|bin| &bin.items))
    }

    #[inline]
    pub fn free_slots(&self) -> usize {
        self.capacity.saturating_sub(self.used_slots() + self.reserved_slots)
    }

    //空选的输入箱不占用搬运工的寻路时间。
    pub(crate) fn receiving(&self) -> bool {
        self.fuel.is_some() || self.categories.as_ref().is_none_or(|v| !v.is_empty())
    }

    //工匠可向对应职业的输出箱交货，输出桶等按物资收货的容器仍核对成品材质。
    pub(crate) fn accepts_product(&self, kind: ResourceId, catalog: &ResourceCatalog, job_filters: &[u16]) -> bool {
        if self.is_output_box && let Some(ids) = &self.categories
            && job_filters.iter().any(|id| ids.binary_search(id).is_ok()) { return true; }
        self.accepts(kind, catalog)
    }

    //燃料只认本机型的可燃物，专用仓储全选时也不能收取目录外的物资。
    pub fn accepts(&self, kind: ResourceId, catalog: &ResourceCatalog) -> bool {
        if let Some(bin) = &self.fuel {
            if let Some(filters) = catalog.fuel_filters.get(&bin.station) {
                return filters.masks.get(&kind).is_some_and(|bits| self.filter_mask & bits != 0);
            }
            return catalog.fuels[&bin.station].units.contains_key(&kind);
        }
        let matches = &catalog.get(kind).meta.input_filters;
        if let Some(categories) = &self.categories {
            return match categories.as_slice() {
                [] => false,
                [one] => matches.binary_search(one).is_ok(),
                _ => matches.iter().any(|id| categories.binary_search(id).is_ok()),
            };
        }
        if !self.limit_all || self.is_output_box { return true; }
        let Some(list) = catalog.vanilla.as_ref().and_then(|v| v.materials.storage_lists.get(self.filter_list as usize))
            else { return false };
        matches.iter().any(|id| list.indices.contains(id))
    }
}
