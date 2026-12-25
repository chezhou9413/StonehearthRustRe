use glam::{IVec2, IVec3, Vec3};
use crate::{GameWorld, HarvestKind};

impl GameWorld {
    //临时觅食点撤销时直接消失，鸟巢和牧畜拱出的洞仍保留在地上。
    pub(crate) fn is_foraging_spot(&self, kind: HarvestKind) -> bool {
        matches!(kind, HarvestKind::Flora { species, .. } if self.resources.vanilla.as_ref()
            .is_some_and(|data| data.landmarks.foraging_spots.contains(&species)))
    }

    //地面采集物只在原高度放置，落点被占用时检查周围一圈。
    pub(crate) fn place_gathering_node(&mut self, owner: Option<u8>, species: u16, cell: IVec3) -> Option<u32> {
        let yaw = (self.next_rand_u32() >> 30) as f32 * std::f32::consts::FRAC_PI_2;
        let flora = &self.resources.vanilla.as_ref().unwrap().landmarks.flora[species as usize];
        let kind = HarvestKind::flora(species, flora, yaw);
        let scale = flora.scale;
        let mut cells = std::iter::once(cell).chain(self.placement_cells(cell, 1, 1));
        let p = cells.find(|p| self.terrain.is_walkable(p.x, p.y, p.z)
            && !self.terrain.get(p.x, p.y, p.z).is_water()
            && (kind.collision_offsets().is_none() || !self.citizens.iter().any(|c| c.cell_pos() == *p))
            && self.harvest_footprint_free(kind, *p))?;
        let id = self.insert_harvest_node(kind, p, yaw, scale);
        if let Some(owner) = owner { self.request_harvest_node(owner, id); }
        Some(id)
    }

    //热图复用觅食的占地规则。局部前缀和让每个格子的邻域统计只读四个数。
    pub fn wilderness_field(&self, center: IVec2, y: i32, radius: i32) -> Vec<i32> {
        let lo = center - IVec2::splat(radius * 2);
        let hi = center + IVec2::splat(radius * 2 + 1);
        let stride = (4 * radius + 2) as usize;
        let mut cells = vec![0; stride * stride];
        let at = |p: IVec2| (p.y - lo.y + 1) as usize * stride + (p.x - lo.x + 1) as usize;
        let pos = Vec3::new(center.x as f32, y as f32, center.y as f32);
        for node in self.nearby_harvest_nodes(pos, (radius * 4) as f32) {
            let (min, max) = node.occupied_bounds();
            if y < min.y || y >= max.y || node.kind.uses_pickaxe() { continue; }
            let (a, b) = node.footprint_bounds();
            for z in a.y.max(lo.y)..b.y.min(hi.y) {
                for x in a.x.max(lo.x)..b.x.min(hi.x) { cells[at(IVec2::new(x, z))] += 1; }
            }
        }
        for c in &self.wild_critters {
            let p = Vec3::from_array(c.pos).floor().as_ivec3();
            if p.y == y && (lo.x..hi.x).contains(&p.x) && (lo.y..hi.y).contains(&p.z) {
                cells[at(IVec2::new(p.x, p.z))] += 5;
            }
        }
        for z in lo.y..hi.y {
            for x in lo.x..hi.x {
                let i = at(IVec2::new(x, z));
                if self.terrain.in_bounds(x, y, z) && self.terrain.fixture_support_at(IVec3::new(x, y, z))
                    && self.terrain.get(x, y, z).is_air() { cells[i] -= 2; }
                cells[i] += cells[i - 1] + cells[i - stride] - cells[i - stride - 1];
            }
        }
        let side = (radius * 2 + 1) as usize;
        let mut result = Vec::with_capacity(side * side);
        for z in 0..side {
            for x in 0..side {
                let i = z * stride + x;
                result.push(cells[i] + cells[i + side * (stride + 1)] - cells[i + side] - cells[i + side * stride]);
            }
        }
        result
    }

    //来源提示和实际觅食共用当前群系、季节对应的采集点。
    fn forage_spot(&self, rule: &sh_assets::activities::Gathering) -> (u16, u32, u32) {
        let biome = &self.resources.biomes[self.biome.slot as usize].id;
        let def = rule.regions.get(biome).and_then(|row| row.get(self.season.key())).unwrap_or(&rule.default);
        let species = self.resources.vanilla.as_ref().unwrap().landmarks.gathering[&def.uri];
        (species, def.density, def.gain)
    }

    //随机觅食不计入工坊保底产量，也不定位地图上的未探索物品。
    pub fn can_forage(&self, item: crate::ResourceId) -> bool {
        let Some(rule) = &self.resources.activities.gathering else { return false };
        let (species, _, _) = self.forage_spot(rule);
        let node = &self.resources.vanilla.as_ref().unwrap().landmarks.flora[species as usize].node;
        node.harvest == Some(item) || node.extra_items.contains(&item)
    }

    //在游戏主机计算野性值。植物取相交占地，动物贡献五点，建筑按占用格扣分。
    pub fn forage_rect(&mut self, owner: u8, a: IVec2, b: IVec2, y: i32) -> usize {
        let Some(rule) = self.resources.activities.gathering.as_ref() else { return 0 };
        if !self.terrain.in_bounds(a.x, y, a.y) || !self.terrain.in_bounds(b.x, y, b.y)
            || y <= 0 || !crate::world::is_grass_material(self.terrain.get(a.x, y - 1, a.y)) {
            return 0;
        }
        let lo = a.min(b);
        let hi = a.max(b) + IVec2::ONE;
        let size = hi - lo;
        if size.min_element() < i32::from(rule.side[0]) || size.max_element() > i32::from(rule.side[1]) {
            return 0;
        }
        let mut wilderness = 0;
        let center = Vec3::new((lo.x + hi.x) as f32 * 0.5, y as f32, (lo.y + hi.y) as f32 * 0.5);
        for n in self.nearby_harvest_nodes(center, size.max_element() as f32) {
            let (min, max) = n.occupied_bounds();
            if y < min.y || y >= max.y { continue; }
            let (p, q) = n.footprint_bounds();
            let overlap = q.min(hi) - p.max(lo);
            if overlap.min_element() <= 0 { continue; }
            if self.is_foraging_spot(n.kind) { return 0; }
            if !n.kind.uses_pickaxe() { wilderness += overlap.x * overlap.y; }
        }
        for c in &self.wild_critters {
            let p = Vec3::from_array(c.pos).floor().as_ivec3();
            if p.y == y && (lo.x..hi.x).contains(&p.x) && (lo.y..hi.y).contains(&p.z) { wilderness += 5; }
        }
        for x in lo.x..hi.x {
            for z in lo.y..hi.y {
                if self.terrain.fixture_support_at(IVec3::new(x, y, z)) && self.terrain.get(x, y, z).is_air() {
                    wilderness -= 2;
                }
            }
        }
        let area = i64::from(size.x * size.y);
        let score = i64::from(wilderness);
        if score * 1_000_000 < area * i64::from(rule.minimum) { return 0; }
        let (species, density, gain) = self.forage_spot(rule);
        let count = (area * i64::from(density) + score * i64::from(gain)) / 1_000_000;
        let mut placed = 0;
        for _ in 0..count.min(area) {
            let x = lo.x + (self.next_rand_u32() % size.x as u32) as i32;
            let z = lo.y + (self.next_rand_u32() % size.y as u32) as i32;
            if self.place_gathering_node(Some(owner), species, IVec3::new(x, y, z)).is_some() { placed += 1; }
        }
        placed
    }
}
