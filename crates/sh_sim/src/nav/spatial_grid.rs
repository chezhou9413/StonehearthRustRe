use glam::Vec3;
pub use ironvoxel::spatial::SpatialLayer;

//场景索引按版本和数组长度更新。插入、移动、拾取标记变更时更新版本，单独删除由长度变化识别。
#[derive(Default)]
pub struct LayoutRevisions {
    pub sight: u64,
    pub buildings: u64,
    pub nodes: u64,
    pub items: u64,
    pub plots: u64,
    pub stockpiles: u64,
    pub furniture: u64,
}

//守军只能前往同一连通区域的目击点，优先接应已经遭到攻击的居民。
pub(crate) struct RaidContact {
    pub id: u32,
    pub point: Vec3,
    pub engaged: bool,
}

//动态实体使用附近查询，低频移动的物体按各自的布局更新。
#[derive(Default)]
pub struct SpatialGrid {
    pub layout: LayoutRevisions,
    //下一次刷新时复用的地形视野，不随快照存储。
    pub(crate) next_visible: Vec<u32>,
    pub(crate) buildings: crate::building::BuildingIndex,
    //同一步的挖掘与地术施法结束后统一检查失去支撑的货位。
    pub(crate) opened_floors: std::collections::HashSet<glam::IVec3>,
    //各在建工地上次核对地基时的地形版本。
    pub(crate) foundation_revision: Option<u64>,
    //按城镇和连通区域记录最近一次目击的来袭者。
    pub(crate) raid_contacts: Vec<super::FastIdMap<RaidContact>>,
    //与当轮战斗索引同序，多名战士搜索目标时共用。
    pub(crate) battle_menace: Vec<f32>,
    //按本轮怪物下标记录感知半径，索敌、治疗和支援读取同一份物种数据。
    pub(crate) battle_sight: Vec<f32>,
    //敌军追击按怪物下标轮转，未轮到的单位下一步重新核对当前目标。
    pub(crate) hostile_route_cursor: usize,
    //近战选位和横扫共用主目标的实体半径。
    pub(crate) battle_radius: Vec<f32>,
    //同一模拟步的受击居民下标、敌人编号和实际伤害，居民移除前使用。
    pub(crate) battle_hits: Vec<(usize, u32, f32)>,
    pub(crate) encounters: Vec<crate::bulletin::EncounterNotice>,
    //敌人受到的威胁在居民全部出手后按受击者汇总，战吼也会登记。
    pub(crate) enemy_hits: Vec<(usize, u32, f32)>,
    pub(crate) battle_wildlife: super::EntityIndex,
    pub citizens: SpatialLayer,
    pub hostiles: SpatialLayer,
    pub loose_items: SpatialLayer,
    //服务端派工按物品变化更新散货和堆场目录。
    pub(crate) cargo: std::sync::OnceLock<crate::hauling::GroundCargo>,
    pub furniture: SpatialLayer,
    pub(crate) appeal_items: Option<(u64, usize)>,
    //地面餐食按物品布局维护下标，份数、归属、预订和过期状态在取餐时判断。
    pub(crate) meal_revision: Option<(u64, usize)>,
    pub(crate) meal_items: Vec<usize>,
    //有餐食却走不到时，按居民记录出发格、通行版本和下次检查时间。
    pub(crate) blocked_meals: super::FastIdMap<(glam::IVec3, u64, u64)>,
    pub(crate) meal_search_started: super::FastIdMap<u64>,
    pub(crate) appeal_furniture: Option<(u64, usize)>,
    //床位和座椅共用已安装且未搬迁的索引，占用情况在使用时核对。
    pub(crate) rest_revision: Option<(u64, usize)>,
    pub(crate) rest_fixtures: std::collections::HashMap<u32, usize>,
    //床椅的预约和实际占用共用一个反向索引，交接时替换使用者。
    pub(crate) occupied_fixtures: super::FastIdMap<usize>,
    pub(crate) beds: Vec<usize>,
    pub(crate) pasture_beds: Vec<usize>,
    pub(crate) chairs: Vec<usize>,
    pub(crate) conversation_ids: super::EntityIndex,
    //采集点以稳定的实体编号登记，交换删除不会让同一桶中的其他采集点失效。
    pub harvest_nodes: SpatialLayer,
    pub wild_critters: SpatialLayer,
}
