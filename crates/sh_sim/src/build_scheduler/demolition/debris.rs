use std::collections::{BTreeMap, HashMap};

use glam::IVec3;

use crate::SimEvent;

//各构件以自己的包围盒为原点切分。墙、屋面和地板相交时仍各自旋转。
#[derive(Default)]
pub(super) struct Sections {
    cells: BTreeMap<(u32, [i32; 3]), Vec<(IVec3, [f32; 3])>>,
}

impl Sections {
    //拆下的格子保留实际世界坐标和原来使用的线性颜色。
    pub(super) fn add(&mut self, id: u32, origin: IVec3, width: u8, cell: IVec3, color: [f32; 3]) {
        let index = ((cell - origin) / i32::from(width)).to_array();
        self.cells.entry((id, index)).or_default().push((cell, color));
    }

    //每块只发送覆盖实体的同色长方体，保留原结构中的空洞和花纹。
    pub(super) fn emit(self, events: &mut Vec<SimEvent>) {
        for mut cells in self.cells.into_values() {
            let mut lo = IVec3::MAX;
            let mut hi = IVec3::MIN;
            for &(p, _) in &cells {
                lo = lo.min(p);
                hi = hi.max(p + IVec3::ONE);
            }
            let center = lo + hi;
            let pos = center.as_vec3() * 0.5;
            cells.sort_unstable_by_key(|(p, _)| (p.y, p.z, p.x));
            let mut remaining: HashMap<_, _> = cells.iter().copied().collect();
            let mut first = true;
            for (origin, color) in cells {
                if !remaining.contains_key(&origin) { continue; }
                let same = |x, y, z| remaining.get(&(origin + IVec3::new(x, y, z))) == Some(&color);
                let (mut w, mut d, mut h) = (1, 1, 1);
                while same(w, 0, 0) { w += 1; }
                while (0..w).all(|x| same(x, 0, d)) { d += 1; }
                while (0..d).all(|z| (0..w).all(|x| same(x, h, z))) { h += 1; }
                for y in 0..h {
                    for z in 0..d {
                        for x in 0..w { remaining.remove(&(origin + IVec3::new(x, y, z))); }
                    }
                }
                //分区宽度由核心包的 u8 定义限制，格心的两倍偏移最远是 254。
                let size = IVec3::new(w, h, d);
                events.push(SimEvent::BuildingDebris {
                    pos, first, color,
                    offset: (origin * 2 + size - center).to_array().map(|n| n as i16),
                    size: size.to_array().map(|n| n as u8),
                });
                first = false;
            }
        }
    }
}
