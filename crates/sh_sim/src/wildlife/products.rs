use sh_assets::i18n::{self as lang, ExpectText as _};
use glam::IVec3;
use sh_assets::vanilla::animal_products::{AnimalProducts, HuntSpecies, Product, Renewal};
use sh_assets::vanilla::treasure::LootTable;

use crate::{CritterKind, GameWorld, ResourceCatalog, WildCritter};

impl CritterKind {
    //只登记有狩猎掉落的野生物种，商店宠物和放归畜种不参与。
    pub(crate) fn hunt_species(self, products: &AnimalProducts) -> Option<&HuntSpecies> {
        Some(match self.base_kind() {
            Self::Game(index) => &products.trapping.game[index as usize].hunt,
            Self::Rabbit => &products.hunted_rabbit,
            Self::Fox => &products.hunted_fox,
            Self::Raccoon => &products.hunted_raccoon,
            Self::Squirrel => &products.hunted_squirrel,
            Self::Beetle => &products.hunted_beetle,
            Self::BitsyAnt => &products.hunted_bitsy_ant,
            Self::Doodles => &products.hunted_doodles,
            Self::Deer => &products.deer,
            Self::Caribou => &products.caribou,
            Self::Boar => &products.boar,
            Self::DuckDuck => &products.duckduck,
            Self::Ostrich => &products.ostrich,
            _ => return None,
        })
    }
}

impl WildCritter {
    //野外、赴饵和放归时按当前实体阶段取速度，减速箭仅影响命中的个体。
    pub(crate) fn wild_move_speed(&self, resources: &ResourceCatalog) -> f32 {
        let animals = &resources.vanilla.as_ref().expect_text("sim.wildlife.animal_movement_requires_species_definition").animal_products;
        let speed = match self.kind {
            CritterKind::Grazing(kind) => kind.pasture_definition(resources).stages.stage(self.growth_left)
                .animal.as_ref().expect_text("sim.wildlife.they_don_t_move_until").speed,
            CritterKind::TownOstrich(_) if self.growth_left > 0.0 => animals.ostrich_family.young_speed,
            CritterKind::TownOstrich(_) => animals.ostrich.speed,
            CritterKind::ShopPet(..) | CritterKind::CopperWhelp => return self.pet_move_speed(resources),
            CritterKind::Aquatic { species, fry, .. } =>
                f32::from(resources.activities.aquatic[species as usize].stages[fry as usize].speed),
            kind => kind.hunt_species(animals).expect_text("sim.wildlife.wildlife_species_missing_moving_properties").speed,
        };
        speed * crate::animal_work::SPEED_UNIT * self.hunt.as_ref().map_or(1.0, |s| s.buffs.move_speed_mult(resources))
    }
}

impl GameWorld {
    //孵化、成长和产蛋的浮动时长在各自阶段开始时按游戏秒抽取一次。
    pub(crate) fn animal_interval(state: &mut u32, (hours, spread): (f32, u32), rate: f32) -> f32 {
        let seconds = if spread == 0 { 0 } else { 1 + Self::draw_u32(state) % spread };
        ((hours * 3600.0 + seconds as f32) * rate).round().max(1.0) / 3600.0
    }

    //固定周期不消耗随机数，产物的更新周期使用物种倍率。
    pub(crate) fn animal_renewal_hours(&mut self, rule: &Renewal) -> f32 {
        Self::animal_interval(&mut self.rng_state, (rule.hours, rule.jitter_seconds), rule.rate)
    }

    //屠宰和剪毛各产生一件主产物，附加产物按一次作业抽取。
    pub(crate) fn collect_animal_product(&mut self, owner: u8, cell: IVec3, product: &Product) {
        self.drop_animal_product(owner, cell, product.item, crate::storage::ItemQuality::Normal);
        if let Some(extra) = &product.extra {
            self.drop_animal_loot(Some(owner), cell, extra);
        }
    }

    //牧场和职业产物归作业城镇，野鸟的散货跟随落点所在领地。
    pub(crate) fn drop_animal_loot(&mut self, owner: Option<u8>, cell: IVec3, table: &LootTable) {
        let city = owner.unwrap_or_else(|| self.territory_at(cell.as_vec3()));
        let (items, _) = self.draw_owned_loot(city, cell, table);
        for (item, quality) in items {
            if let Some(town) = owner {
                self.drop_animal_product(town, cell, item, quality);
            } else if let Some(p) = crate::scheduler::drop_cells(self, cell, 1, None).first().copied() {
                let index = crate::scheduler::place_owned_resource(self, item, p, None, None);
                self.dropped_items[index].quality = quality;
            } else {
                log::warn!("{}", lang::trf("sim.wildlife.yes_s_place_animal_products", &[format_args!("{cell}")]));
            }
        }
    }

    //额外收获重新抽取整张表，保留每组的次数范围、空项和不同的物品权重。
    pub(crate) fn collect_wild_products(&mut self, kind: CritterKind, cell: IVec3, town: u8, rolls: u8) {
        let data = self.resources.vanilla.clone().expect_text("sim.wildlife.wild_harvests_require_species_definitions");
        let products = &data.animal_products;
        let table = match kind.base_kind() {
            CritterKind::Rabbit => &products.wild_rabbit,
            CritterKind::Fox => &products.fox,
            CritterKind::Raccoon => &products.raccoon,
            CritterKind::Squirrel => &products.squirrel,
            CritterKind::Beetle => &products.beetle,
            CritterKind::Doodles => &products.doodles,
            CritterKind::BitsyAnt => &products.bitsy_ant,
            _ => {
                let Some(species) = kind.hunt_species(products) else { return };
                &species.loot
            }
        };
        for _ in 0..rolls {
            self.drop_animal_loot(Some(town), cell, table);
        }
    }
}
