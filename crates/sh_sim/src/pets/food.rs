use sh_assets::i18n::{self as lang, ExpectText as _};
use std::collections::{HashMap, HashSet};

use super::{CritterKind, GameWorld, IVec3, MaterialMask, PetAction, ResourceCatalog, ResourceId, Source};
use crate::pathfinder::find_path_to_any;
use crate::scheduler::adjacent_or_self_cells;
use crate::storage::FoodState;
use sh_assets::vanilla::animal_products::PetDiet;

//认主、走动、进食和交流按同一物种索引读取已编译的属性。
pub(super) fn pet_profile(kind: CritterKind, resources: &ResourceCatalog) -> &PetDiet {
    let pets = &resources.vanilla.as_ref().expect_text("sim.pets.animal_domestication_requires_species_definition").animal_products.pet_diets;
    match kind.base_kind() {
        CritterKind::Rabbit => &pets.rabbit,
        CritterKind::Fox => &pets.fox,
        CritterKind::Raccoon => &pets.raccoon,
        CritterKind::Squirrel => &pets.squirrel,
        CritterKind::Beetle => &pets.beetle,
        CritterKind::BitsyAnt => &pets.bitsy_ant,
        CritterKind::ShopPet(id, _) => &resources.get(id).meta.pet.as_ref().expect_text("sim.pets.s_definition_species_merchant_pets").profile,
        CritterKind::Koda => &pets.koda,
        CritterKind::Jacko => &pets.jacko,
        CritterKind::CopperWhelp => &pets.copper_whelp,
        CritterKind::Deer => &pets.deer,
        CritterKind::Caribou => &pets.caribou,
        CritterKind::Doodles => &pets.doodles,
        _ => unreachable!("{}", lang::trf("sim.pets.species_registered_pets", &[format_args!("{kind:?}")])),
    }
}

//同柜同品种同品质的餐篮可互换，按总份数分流正在赶来的宠物。
struct FoodSource {
    cell: IVec3,
    cabinet: Option<usize>,
    bowl: bool,
    portions: u32,
    order: (bool, u64),
    sequence: usize,
}

impl GameWorld {
    //宠物只避让同伴，不占用居民或工坊的预约。到达时仍按当下实物扣除一份。
    pub(super) fn pet_meal(&self, owner: u8, start: IVec3, diet: MaterialMask) -> Option<(PetAction, Vec<IVec3>)> {
        let mut offers = HashMap::new();
        let mut add = |source: Source, kind: ResourceId, cell, cabinet: Option<usize>, food: FoodState, portions| {
            let Some(spec) = &self.resources.get(kind).meta.food else { return };
            if spec.pet_satisfaction <= 0.0 || !spec.diet.contains_all(diet) { return; }
            let bowl = cabinet.is_some_and(|i| self.furniture[i].storage.as_ref().is_some_and(|s| s.is_pet_bowl));
            //专用粮可以从地上或食盆取食，普通箱里的粮留给搬运工补盆。
            if cabinet.is_some() && !bowl && spec.satisfaction <= 0.0 { return; }
            let order = food.meal_order(spec);
            let sequence = offers.len();
            let offer = offers.entry((source, kind)).or_insert(FoodSource { cell, cabinet, bowl, portions: 0, order, sequence });
            offer.portions += portions;
            offer.order = offer.order.min(order);
        };
        for d in &self.dropped_items {
            if d.reserved_by.is_none() && d.food.portions > 0 && d.build_voxels == 0
                && !d.food.expired(self.tick_count) && self.drop_owner(d) == Some(owner) {
                add(Source::Ground(d.id), d.kind, d.cell, None, d.food, u32::from(d.food.portions));
            }
        }
        for lot in self.free_box_meals(owner).filter(|lot| !lot.opened_reserved) {
            let f = &self.furniture[lot.furniture];
            add(Source::Container(f.id, lot.quality), lot.kind, f.cell, Some(lot.furniture), lot.meal_food(self), lot.portions);
        }
        for w in &self.wild_critters {
            if let Some(PetAction::Meal { source, kind, .. }) = w.pet.map(|p| p.action)
                && let Some(offer) = offers.get_mut(&(source, kind)) {
                offer.portions = offer.portions.saturating_sub(1);
            }
        }
        let mut candidates: Vec<_> = offers.into_iter().filter(|(_, offer)| offer.portions > 0).collect();
        //优先使用可达的宠物食盆，同距离先吃开封、临期的餐篮。
        candidates.sort_unstable_by_key(|(_, offer)| (!offer.bowl, (offer.cell - start).length_squared(), offer.order, offer.sequence));
        let mut tried = HashSet::new();
        for ((source, kind), offer) in candidates {
            let cell = offer.cell;
            if !tried.insert((cell, offer.cabinet)) { continue; }
            let goals = match offer.cabinet {
                Some(idx) => self.installation_stands(&self.furniture[idx]),
                None => adjacent_or_self_cells(&self.terrain, cell),
            };
            if self.topology.any_connected(start, &goals)
                && let Some(path) = find_path_to_any(&self.terrain, start, &goals) {
                return Some((PetAction::Meal { source, kind, cell }, path));
            }
        }
        None
    }
}
