use std::cmp::Reverse;

use super::Planner;
use crate::{ResolvedIngredient, ResolvedRecipe, ResourceId};

//候选配方的排序键，按字段顺序升序优先。
#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
struct CandidateRank<'a> {
    paused: bool,
    full: bool,
    staff_missing: bool,
    bench_missing: bool,
    materials_missing: bool,
    byproduct: bool,
    min_level: u8,
    neg_net: Reverse<u32>,
    job_index: usize,
    recipe_id: &'a str,
    item_id: usize,
}

//为指定原料挑选最优的一键备料配方及对应产出物品。
pub(super) fn choose<'a>(
    planner: &Planner<'a>, choices: &[ResourceId], need: u32,
) -> Option<(&'a ResolvedRecipe, ResourceId)> {
    let (world, owner) = (planner.world, planner.owner);
    let (ancestors, stock) = (&planner.ancestors, &planner.stock);
    let mut crews = vec![None; world.workshops.len()];
    let mut best: Option<(CandidateRank<'a>, &'a ResolvedRecipe, ResourceId)> = None;

    for &item in choices {
        for recipe in world.workshop_producers(owner, item) {
            if recipe.ignore_recycling || is_ancestor(recipe, ancestors) {
                continue;
            }
            let net = recipe.net_output(item);
            if net == 0 || is_unstartable_cycle(recipe, ancestors, stock) {
                continue;
            }

            let level = *crews[recipe.job.index()].get_or_insert_with(|| world.available_crafter_level(owner, recipe.job));
            let staff_ready = level.is_some_and(|n| n >= recipe.min_level);
            let bench_ready = recipe
                .workshop_uri
                .as_deref()
                .is_none_or(|uri| world.workshop_count(owner, uri) > 0);
            let materials_ready = world
                .ingredient_shortages(owner, &recipe.ingredients, None, stock)
                .into_iter()
                .all(|shortage| shortage == 0);
            let byproduct = recipe.produces.first().is_none_or(|&(pid, _)| pid != item);

            let rank = CandidateRank {
                full: !planner.queues.fits(&planner.plan, recipe, need.div_ceil(net), planner.before(recipe.job)),
                staff_missing: !staff_ready,
                bench_missing: !bench_ready,
                paused: world.workshops[recipe.job.index()].paused(owner),
                materials_missing: !materials_ready,
                byproduct,
                min_level: recipe.min_level,
                neg_net: Reverse(net),
                job_index: recipe.job.index(),
                recipe_id: recipe.id.as_str(),
                item_id: item.0 as usize,
            };

            if best
                .as_ref()
                .is_none_or(|(best_rank, _, _)| &rank < best_rank)
            {
                best = Some((rank, recipe, item));
            }
        }
    }

    best.map(|(_, recipe, item)| (recipe, item))
}

//返回原料允许使用的全部候选物品。
fn ing_choices(ing: &ResolvedIngredient) -> &[ResourceId] {
    ing.candidates.as_deref().unwrap_or(ing.exact_res.as_slice())
}

//判断配方是否已出现在当前配方及其父链中。
fn is_ancestor(recipe: &ResolvedRecipe, ancestors: &[&ResolvedRecipe]) -> bool {
    ancestors
        .iter()
        .any(|anc| anc.job == recipe.job && anc.id == recipe.id)
}

//判断配方是否必须消耗自身或祖先产物且库存不足以起步。
fn is_unstartable_cycle(
    recipe: &ResolvedRecipe,
    ancestors: &[&ResolvedRecipe],
    stock: &[u32],
) -> bool {
    recipe.ingredients.iter().any(|sub_ing| {
        if sub_ing.amount == 0 {
            return false;
        }
        let choices = ing_choices(sub_ing);
        if choices.is_empty()
            || choices
                .iter()
                .any(|&id| !is_cycle_output(id, recipe, ancestors))
        {
            return false;
        }
        let available = choices
            .iter()
            .enumerate()
            .filter(|&(i, id)| !choices[..i].contains(id))
            .map(|(_, &id)| stock[id.0 as usize])
            .fold(0u32, u32::saturating_add);
        available < sub_ing.amount
    })
}

//判断物品是否为候选配方或其祖先配方的正产出。
fn is_cycle_output(
    item: ResourceId,
    recipe: &ResolvedRecipe,
    ancestors: &[&ResolvedRecipe],
) -> bool {
    produces_item(recipe, item) || ancestors.iter().any(|anc| produces_item(anc, item))
}

//判断配方是否正产出指定物品。
fn produces_item(recipe: &ResolvedRecipe, item: ResourceId) -> bool {
    recipe
        .produces
        .iter()
        .any(|&(pid, qty)| qty > 0 && pid == item)
}
