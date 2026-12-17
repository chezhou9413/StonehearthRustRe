use glam::IVec3;
use sh_assets::vanilla::animal_products::{AnimalProducts, HuntSpecies, Product, Renewal};
use sh_assets::vanilla::treasure::LootTable;

use crate::{CritterKind, GameWorld};

impl CritterKind {
    //只登记有狩猎掉落的野生物种，商店宠物和放归畜种不参与。
    pub(crate) fn hunt_species(self, products: &AnimalProducts) -> Option<&HuntSpecies> {
        Some(match self {
            Self::Rabbit => &products.hunted_rabbit,
            Self::Fox => &products.hunted_fox,
            Self::Raccoon => &products.hunted_raccoon,
            Self::Squirrel => &products.hunted_squirrel,
            Self::Deer => &products.deer,
            Self::Caribou => &products.caribou,
            Self::Boar => &products.boar,
            Self::DuckDuck => &products.duckduck,
            Self::Ostrich => &products.ostrich,
            _ => return None,
        })
    }
}

impl GameWorld {
    //固定周期不消耗随机数，随机时长和基础时长合计后应用物种倍率，至少一游戏秒。
    pub(crate) fn animal_renewal_hours(&mut self, rule: &Renewal) -> f32 {
        let spread = rule.jitter_seconds;
        let seconds = if spread == 0 { 0 } else { 1 + self.next_rand_u32() % spread };
        ((rule.hours * 3600.0 + seconds as f32) * rule.rate).round().max(1.0) / 3600.0
    }

    //剪毛专长增加主产物数量，附加产物仍按一次作业抽取。
    pub(crate) fn collect_animal_product(&mut self, owner: u8, cell: IVec3, product: &Product, count: usize) {
        self.drop_animal_products(owner, cell, product.item, count);
        if let Some(extra) = &product.extra {
            self.drop_animal_loot(Some(owner), cell, extra);
        }
    }

    //牧场和职业产物归作业城镇，野鸟的散货跟随落点所在领地。
    pub(crate) fn drop_animal_loot(&mut self, owner: Option<u8>, cell: IVec3, table: &LootTable) {
        let city = owner.unwrap_or_else(|| self.territory_at(cell.as_vec3()));
        let (items, _) = self.draw_owned_loot(city, table);
        for item in items {
            if let Some(town) = owner {
                self.drop_animal_products(town, cell, item, 1);
            } else {
                crate::scheduler::spawn_drops_around(self, cell, item, 1);
            }
        }
    }

    //额外收获重新抽取整张表，保留每组的次数范围、空项和不同的物品权重。
    pub(crate) fn collect_wild_products(&mut self, kind: CritterKind, cell: IVec3, town: u8, rolls: u8) {
        let data = self.resources.vanilla.clone().expect("野外收获需要物种定义");
        let products = &data.animal_products;
        let table = match kind {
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
