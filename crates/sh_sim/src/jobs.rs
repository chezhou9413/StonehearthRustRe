mod directory;
mod set;
pub(crate) use set::JobSet;

//前十七个职业保留固定编号，其余位置在加载时由职业目录分配。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
#[repr(u8)]
pub enum JobId {
    #[default]
    Worker = 0,
    Carpenter = 1,
    Mason = 2,
    Blacksmith = 3,
    Weaver = 4,
    Farmer = 5,
    Herbalist = 6,
    Trapper = 7,
    Cook = 8,
    Footman = 9,
    Archer = 10,
    Knight = 11,
    Cleric = 12,
    Shepherd = 13,
    Engineer = 14,
    Potter = 15,
    Geomancer = 16,
    Extension { slot: usize, crafter: bool, combat: bool },
}

// 原版居民名册中的 4 项工作开关（搬运 / 挖掘 / 建造 / 本职）
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WorkOrderFlags {
    pub haul: bool,
    pub mine: bool,
    pub build: bool,
    pub job: bool,
}

impl Default for WorkOrderFlags {
    fn default() -> Self {
        Self {
            haul: true,
            mine: true,
            build: true,
            job: true,
        }
    }
}

impl JobId {
    pub const ALL: [JobId; 17] = [
        JobId::Worker,
        JobId::Carpenter,
        JobId::Mason,
        JobId::Blacksmith,
        JobId::Weaver,
        JobId::Farmer,
        JobId::Herbalist,
        JobId::Trapper,
        JobId::Cook,
        JobId::Footman,
        JobId::Archer,
        JobId::Knight,
        JobId::Cleric,
        JobId::Shepherd,
        JobId::Engineer,
        JobId::Potter,
        JobId::Geomancer,
    ];

    pub const CRAFTERS: [JobId; 9] = [
        JobId::Carpenter,
        JobId::Mason,
        JobId::Potter,
        JobId::Weaver,
        JobId::Blacksmith,
        JobId::Herbalist,
        JobId::Cook,
        JobId::Engineer,
        JobId::Geomancer,
    ];

    #[inline]
    pub fn index(self) -> usize {
        match self {
            Self::Worker => 0,
            Self::Carpenter => 1,
            Self::Mason => 2,
            Self::Blacksmith => 3,
            Self::Weaver => 4,
            Self::Farmer => 5,
            Self::Herbalist => 6,
            Self::Trapper => 7,
            Self::Cook => 8,
            Self::Footman => 9,
            Self::Archer => 10,
            Self::Knight => 11,
            Self::Cleric => 12,
            Self::Shepherd => 13,
            Self::Engineer => 14,
            Self::Potter => 15,
            Self::Geomancer => 16,
            Self::Extension { slot, .. } => slot,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            JobId::Worker => "worker",
            JobId::Carpenter => "carpenter",
            JobId::Mason => "mason",
            JobId::Blacksmith => "blacksmith",
            JobId::Weaver => "weaver",
            JobId::Farmer => "farmer",
            JobId::Herbalist => "herbalist",
            JobId::Trapper => "trapper",
            JobId::Cook => "cook",
            JobId::Footman => "footman",
            JobId::Archer => "archer",
            JobId::Knight => "knight",
            JobId::Cleric => "cleric",
            JobId::Shepherd => "shepherd",
            JobId::Engineer => "engineer",
            JobId::Potter => "potter",
            JobId::Geomancer => "geomancer",
            JobId::Extension { .. } => "mod_job",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            JobId::Worker => "工人",
            JobId::Carpenter => "木匠",
            JobId::Mason => "石匠",
            JobId::Blacksmith => "铁匠",
            JobId::Weaver => "织布工",
            JobId::Farmer => "农夫",
            JobId::Herbalist => "草药师",
            JobId::Trapper => "猎人",
            JobId::Cook => "厨师",
            JobId::Footman => "步兵",
            JobId::Archer => "弓箭手",
            JobId::Knight => "骑士",
            JobId::Cleric => "牧师",
            JobId::Shepherd => "牧羊人",
            JobId::Engineer => "工程师",
            JobId::Potter => "陶工",
            JobId::Geomancer => "地术师",
            JobId::Extension { .. } => "扩展职业",
        }
    }

    // 随当前激活语言文件动态返回译名（自动支持中/英及外部 Mod 语言包）
    pub fn localized_label(self) -> String {
        let key = match self {
            JobId::Worker => "job.worker",
            JobId::Carpenter => "job.carpenter",
            JobId::Mason => "job.mason",
            JobId::Blacksmith => "job.blacksmith",
            JobId::Weaver => "job.weaver",
            JobId::Farmer => "job.farmer",
            JobId::Herbalist => "job.herbalist",
            JobId::Trapper => "job.trapper",
            JobId::Cook => "job.cook",
            JobId::Footman => "job.footman",
            JobId::Archer => "job.archer",
            JobId::Knight => "job.knight",
            JobId::Cleric => "job.cleric",
            JobId::Shepherd => "job.shepherd",
            JobId::Engineer => "job.engineer",
            JobId::Potter => "job.potter",
            JobId::Geomancer => "job.geomancer",
            JobId::Extension { .. } => "job.mod_job",
        };
        sh_assets::i18n::t_or(key, self.label())
    }

    pub fn description(self) -> &'static str {
        match self {
            JobId::Worker => "城镇的基石，负责采集伐木、矿道挖掘、搬运物资与营建房屋。",
            JobId::Carpenter => "精通木工技艺，打造木制家具、工作台与多种基础转职工具。",
            JobId::Mason => "雕琢原石与大理石，打造石制设施、石墙建材与高阶工匠工具。",
            JobId::Blacksmith => "熔炼矿石铸造金属锭、武器甲胄以及骑士与工程师徽记。",
            JobId::Weaver => "纺纱织布，制作精良布匹、床褥、挂毯与轻甲装束。",
            JobId::Farmer => "开垦农田、播撒各类作物种子并高效照料收获城镇口粮。",
            JobId::Herbalist => "研习草药炼制治疗药剂与绷带，守护开拓团成员健康。",
            JobId::Trapper => "在野外划定狩猎区布设陷阱，获取毛皮、肉干与野外补给。",
            JobId::Cook => "用农田与狩猎食材烹制炖菜、玉米面包与盛宴蛋糕提升士气。",
            JobId::Footman => "手持利剑巡逻城镇，在警戒响起时第一时间集结迎敌。",
            JobId::Archer => "远程精准射手，从高台与防线后方压制来犯之敌。",
            JobId::Knight => "身披重甲手持盾牌的前排铁壁，为全镇分担致命攻击。",
            JobId::Cleric => "施展神圣治愈光环与鼓舞祝福，在战场上维系小队生命线。",
            JobId::Shepherd => "驯养与照料羊群家畜，稳定产出羊毛与优质农场物资。",
            JobId::Engineer => "制造精密齿轮、机械大门与自动炮塔的顶尖机关大师。",
            JobId::Potter => "拉坯烧窑的陶艺大师，制作陶砖、彩釉陶罐、储物缸与地术师信物。",
            JobId::Geomancer => "掌控大地灵脉的大师，可召唤石魔像助手、重塑地形并制作地标徽章。",
            JobId::Extension { .. } => "由扩展模组定义的职业。",
        }
    }

    //判断该职业是否拥有生产工单队列。
    pub fn is_crafter(self) -> bool {
        if let Self::Extension { crafter, .. } = self { return crafter; }
        matches!(
            self,
            JobId::Carpenter
                | JobId::Mason
                | JobId::Potter
                | JobId::Weaver
                | JobId::Blacksmith
                | JobId::Herbalist
                | JobId::Cook
                | JobId::Engineer
                | JobId::Geomancer
        )
    }

    pub fn is_combat(self) -> bool {
        if let Self::Extension { combat, .. } = self { return combat; }
        matches!(self, JobId::Footman | JobId::Archer | JobId::Knight | JobId::Cleric)
    }

    // 映射到原版 jobs/index.json 中的规范化职业别名
    pub fn vanilla_alias(self) -> &'static str {
        match self {
            JobId::Worker => "stonehearth:jobs:worker",
            JobId::Carpenter => "stonehearth:jobs:carpenter",
            JobId::Mason => "stonehearth:jobs:mason",
            JobId::Blacksmith => "stonehearth:jobs:blacksmith",
            JobId::Weaver => "stonehearth:jobs:weaver",
            JobId::Farmer => "stonehearth:jobs:farmer",
            JobId::Herbalist => "stonehearth:jobs:herbalist",
            JobId::Trapper => "stonehearth:jobs:trapper",
            JobId::Cook => "stonehearth:jobs:cook",
            JobId::Footman => "stonehearth:jobs:footman",
            JobId::Archer => "stonehearth:jobs:archer",
            JobId::Knight => "stonehearth:jobs:knight",
            JobId::Cleric => "stonehearth:jobs:cleric",
            JobId::Shepherd => "stonehearth:jobs:shepherd",
            JobId::Engineer => "stonehearth:jobs:engineer",
            JobId::Potter => "stonehearth:jobs:potter",
            JobId::Geomancer => "stonehearth:jobs:geomancer",
            JobId::Extension { .. } => "",
        }
    }

    //职业图标用于居民名册和职业树。
    pub fn icon_path(self) -> &'static str {
        match self {
            JobId::Worker => "stonehearth/jobs/worker/images/icon.png",
            JobId::Carpenter => "stonehearth/jobs/carpenter/images/icon.png",
            JobId::Mason => "stonehearth/jobs/mason/images/icon.png",
            JobId::Blacksmith => "stonehearth/jobs/blacksmith/images/icon.png",
            JobId::Weaver => "stonehearth/jobs/weaver/images/icon.png",
            JobId::Farmer => "stonehearth/jobs/farmer/images/icon.png",
            JobId::Herbalist => "stonehearth/jobs/herbalist/images/icon.png",
            JobId::Trapper => "stonehearth/jobs/trapper/images/icon.png",
            JobId::Cook => "stonehearth/jobs/cook/images/icon.png",
            JobId::Footman => "stonehearth/jobs/footman/images/icon.png",
            JobId::Archer => "stonehearth/jobs/archer/images/icon.png",
            JobId::Knight => "stonehearth/jobs/knight/images/icon.png",
            JobId::Cleric => "stonehearth/jobs/cleric/images/icon.png",
            JobId::Shepherd => "stonehearth/jobs/shepherd/images/icon.png",
            JobId::Engineer => "stonehearth/jobs/engineer/images/icon.png",
            JobId::Potter => "stonehearth/jobs/potter/images/icon.png",
            JobId::Geomancer => "stonehearth/jobs/geomancer/images/icon.png",
            JobId::Extension { .. } => JobId::Worker.icon_path(),
        }
    }

    // 真实原版 3D 职业服装体素模型路径（转职后实时换装）
    pub fn outfit_qb_path(self) -> &'static str {
        match self {
            JobId::Worker => "stonehearth/jobs/worker/worker_outfit/worker_outfit.qb",
            JobId::Carpenter => "stonehearth/jobs/carpenter/carpenter_outfit/carpenter_outfit.qb",
            JobId::Mason => "stonehearth/jobs/mason/mason_outfit/mason_outfit.qb",
            JobId::Blacksmith => "stonehearth/jobs/blacksmith/blacksmith_outfit/blacksmith_outfit.qb",
            JobId::Weaver => "stonehearth/jobs/weaver/weaver_outfit/weaver_outfit.qb",
            JobId::Farmer => "stonehearth/jobs/farmer/farmer_outfit/farmer_outfit.qb",
            JobId::Herbalist => "stonehearth/jobs/herbalist/herbalist_outfit/herbalist_outfit.qb",
            JobId::Trapper => "stonehearth/jobs/trapper/trapper_outfit/trapper_outfit.qb",
            JobId::Cook => "stonehearth/jobs/cook/cook_outfit/cook_outfit.qb",
            JobId::Footman => "stonehearth/jobs/footman/footman_outfit/footman_outfit.qb",
            JobId::Archer => "stonehearth/jobs/archer/archer_outfit/archer_outfit.qb",
            JobId::Knight => "stonehearth/jobs/knight/knight_outfit/knight_outfit.qb",
            JobId::Cleric => "stonehearth/jobs/cleric/cleric_outfit/cleric_outfit.qb",
            JobId::Shepherd => "stonehearth/jobs/shepherd/shepherd_outfit/shepherd_outfit.qb",
            JobId::Engineer => "stonehearth/jobs/engineer/engineer_outfit/engineer_outfit.qb",
            JobId::Potter => "stonehearth/jobs/potter/potter_outfit/potter_outfit.qb",
            JobId::Geomancer => "stonehearth/jobs/geomancer/geomancer_outfit/geomancer_outfit.qb",
            JobId::Extension { .. } => JobId::Worker.outfit_qb_path(),
        }
    }
}
