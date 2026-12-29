use crate::i18n as lang;
use std::collections::HashMap;
pub use ironvoxel::modding::PatchOrder;
use super::{Hook, Phase, Point, Result, invalid};

//明确的先后关系优先。无约束时前置从高到低，后置从低到高，同优先级保留玩家加载顺序。
pub(super) fn sort(groups: &mut [Vec<Hook>]) -> Result<()> {
    let mut owners = HashMap::new();
    for hook in groups.iter().flatten() {
        let d = &hook.def;
        if owners.insert(d.id.as_str(), (d.target, d.phase)).is_some() {
            return Err(invalid(lang::trf("assets.native.duplicate_native_def_marker", &[format_args!("{}", d.id)])));
        }
        if matches!(d.target, Point::Experience | Point::CareerThreshold | Point::Damage | Point::CraftTime | Point::MiningYield
            | Point::CraftYield | Point::Promotion | Point::AttackDamage | Point::JobAllowed | Point::CitizenAttribute
            | Point::MaxHp | Point::MoveSpeed | Point::AttackSpeed | Point::AttackRange | Point::ArmorPierce
            | Point::FoodShelfLife | Point::FoodSatiety | Point::FoodBuffDuration
            | Point::GizmoAmmo | Point::GizmoDamage | Point::GizmoRange) == (d.phase == Phase::Event) {
            return Err(invalid(lang::trf("assets.native.objectives_phase_do_match", &[format_args!("{}", d.id), format_args!("{:?}", d.target), format_args!("{:?}", d.phase)])));
        }
    }
    for h in groups.iter().flatten() {
        let d = &h.def;
        for other in d.before.iter().chain(&d.after) {
            if let Some(pair) = owners.get(other.as_str()) {
                if *pair != (d.target, d.phase) { return Err(invalid(lang::trf("assets.native.same_goal_phase", &[format_args!("{}", d.id), format_args!("{other}")]))); }
            } else if !other.contains(':') {
                return Err(invalid(lang::trf("assets.native.sort_references_missing_namespace", &[format_args!("{}", d.id), format_args!("{other}")])));
            }
        }
    }
    drop(owners);
    for group in groups {
        let ids: Vec<_> = group.iter().map(|h| {
            let d = &h.def;
            PatchOrder { id: &d.id, before: &d.before, after: &d.after, priority: d.priority, post: d.phase == Phase::Postfix }
        }).collect();
        let order = patch_order(&ids)?;
        let mut left: Vec<_> = group.drain(..).map(Some).collect();
        for i in order { group.push(left[i].take().unwrap()); }
    }
    Ok(())
}

//宿主负责把依赖环中的补丁名称翻译成可见的加载错误。
pub fn patch_order(rows: &[PatchOrder<'_>]) -> Result<Vec<usize>> {
    ironvoxel::modding::patch_order(rows).map_err(|cycle| {
        let names = cycle.join(lang::tr("ui.common.list_separator"));
        invalid(lang::trf("assets.native.patch_exists_loop_cannot_arranged", &[format_args!("{names}")]))
    })
}
