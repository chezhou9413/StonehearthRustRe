use std::collections::HashMap;
use glam::IVec3;
use sh_assets::{mechanical::Wheel, vanilla::hydrology::MAX_WATER_MASS};
use super::{GameWorld, PlacedFurniture, hydrology, target};

//同一水文步按水柱记录实际跨格落水。静止的深水只能驱动底部，不能充当瀑布。
#[derive(Default)]
pub(crate) struct Waterfalls(HashMap<(i32, i32), Vec<(i32, i32, u8)>>);

impl Waterfalls {
    //按落水经过的高度区间记录一次，不把同一水流在不同高度重复计入。
    pub(crate) fn record(&mut self, from: IVec3, to: IVec3, amount: u8) {
        self.0.entry((from.x, from.z)).or_default().push((from.y, to.y, amount));
    }

    //每侧按配置的取样列累加，水闸和水泵改变的水量在流动时自然参与。
    fn volume(&self, f: &PlacedFurniture, samples: &[[i16; 3]]) -> i32 {
        let mut total = 0;
        for &point in samples {
            let p = target(f, point);
            if let Some(column) = self.0.get(&(p.x, p.z)) {
                for &(top, bottom, mass) in column {
                    if top >= p.y && bottom < p.y { total += i32::from(mass); }
                }
            }
        }
        total
    }

    //结算间隔内的净流量放在设备里，存档恢复时保留尚未结算的落水。
    pub(crate) fn apply(self, world: &mut GameWorld) {
        if self.0.is_empty() { return; }
        for f in &mut world.furniture {
            let Some(d) = &f.mechanical else { continue };
            if !f.built || !d.enabled || f.should_restock { continue; }
            let Some(w) = &world.resources.mechanical[&d.kind].wheel else { continue };
            let delta = self.volume(f, &w.left) - self.volume(f, &w.right);
            if delta != 0 {
                let d = f.mechanical.as_mut().unwrap();
                d.pending_flow = d.pending_flow.saturating_add(delta);
            }
        }
    }
}

//按底部浸水比例与两侧落水差分配额定功率，全程整数运算。
pub(super) fn output(world: &GameWorld, f: &PlacedFurniture, w: &Wheel, rated: u16) -> u16 {
    let mass: u64 = w.bottom.iter().map(|&offset| {
        let p = target(f, offset);
        if world.terrain.in_bounds(p.x, p.y, p.z) { u64::from(hydrology::get_mass(world, p)) } else { 0 }
    }).sum();
    let base = mass * u64::from(w.bottom_percent) * u64::from(rated)
        / (100 * w.bottom.len() as u64 * u64::from(MAX_WATER_MASS));
    let flow = f.mechanical.as_ref().unwrap().pending_flow.unsigned_abs();
    let side = u64::from(flow) * u64::from(rated) / u64::from(w.flow_at_full.get());
    (base + side).min(u64::from(rated)) as u16
}
