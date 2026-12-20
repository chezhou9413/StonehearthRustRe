use sh_assets::i18n as lang;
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

//居民名册中的 4 项工作开关（搬运 / 挖掘 / 建造 / 本职）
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
            JobId::Worker => lang::tr("sim.jobs.worker"),
            JobId::Carpenter => lang::tr("sim.jobs.carpenter"),
            JobId::Mason => lang::tr("sim.jobs.mason"),
            JobId::Blacksmith => lang::tr("sim.jobs.blacksmith"),
            JobId::Weaver => lang::tr("sim.jobs.weaver"),
            JobId::Farmer => lang::tr("sim.jobs.farmer"),
            JobId::Herbalist => lang::tr("sim.jobs.herbalist"),
            JobId::Trapper => lang::tr("sim.jobs.trapper"),
            JobId::Cook => lang::tr("sim.jobs.cook"),
            JobId::Footman => lang::tr("sim.jobs.footman"),
            JobId::Archer => lang::tr("sim.jobs.archer"),
            JobId::Knight => lang::tr("sim.jobs.knight"),
            JobId::Cleric => lang::tr("sim.jobs.cleric"),
            JobId::Shepherd => lang::tr("sim.jobs.shepherd"),
            JobId::Engineer => lang::tr("sim.jobs.engineer"),
            JobId::Potter => lang::tr("sim.jobs.potter"),
            JobId::Geomancer => lang::tr("sim.jobs.geomancer"),
            JobId::Extension { .. } => lang::tr("sim.jobs.expansion_employment"),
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
            JobId::Worker => lang::tr("sim.jobs.cornerstones_town_which_responsible_logging"),
            JobId::Carpenter => lang::tr("sim.jobs.expertise_carpentry_building_wood_furniture"),
            JobId::Mason => lang::tr("sim.jobs.sculpting_stone_marble_building_stone"),
            JobId::Blacksmith => lang::tr("sim.jobs.smelting_ore_casting_metal_ingots"),
            JobId::Weaver => lang::tr("sim.jobs.wearing_fabric_making_fine_cloths"),
            JobId::Farmer => lang::tr("sim.jobs.reclamation_agricultural_land_seeding_various"),
            JobId::Herbalist => lang::tr("sim.jobs.study_herbs_refining_therapeutic_agents"),
            JobId::Trapper => lang::tr("sim.jobs.set_trap_hunting_areas_wild"),
            JobId::Cook => lang::tr("sim.jobs.cooking_stew_corn_bread_feast"),
            JobId::Footman => lang::tr("sim.jobs.patrol_town_sword_assemble_meet"),
            JobId::Archer => lang::tr("sim.jobs.long_range_precision_shooters_suppressing"),
            JobId::Knight => lang::tr("sim.jobs.front_wall_shield_heavy_armor"),
            JobId::Cleric => lang::tr("sim.jobs.sacred_healing_ring_blessing_keep"),
            JobId::Shepherd => lang::tr("sim.jobs.rotation_care_sheep_livestock_stabilize"),
            JobId::Engineer => lang::tr("sim.jobs.top_board_machine_masters_who"),
            JobId::Potter => lang::tr("sim.jobs.pottery_master_platinum_making_bricks"),
            JobId::Geomancer => lang::tr("sim.jobs.master_who_controls_earth_s"),
            JobId::Extension { .. } => lang::tr("sim.jobs.occupations_defined_extended_mod_groups"),
        }
    }

    pub fn is_combat(self) -> bool {
        if let Self::Extension { combat, .. } = self { return combat; }
        matches!(self, JobId::Footman | JobId::Archer | JobId::Knight | JobId::Cleric)
    }

    //返回职业在目录中的完整别名。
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

    //按职业选择服装模型。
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
