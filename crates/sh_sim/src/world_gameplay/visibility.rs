use sh_assets::i18n::ExpectText as _;
use glam::{IVec2, IVec3, Vec3};
use crate::calendar::TICKS_PER_HOUR;
use crate::{GameWorld, HostileUnit, MonsterKind, WildCritter};

//起点包含、终点不包含。按行合并矩形，各城市重叠的区域只保留一位。
fn reveal(rows: &mut [u32], stride: usize, size: IVec2, lo: IVec2, hi: IVec2) {
    let lo = lo.max(IVec2::ZERO);
    let hi = hi.min(size);
    if lo.cmpge(hi).any() { return; }
    let first = lo.x as usize / 32;
    let last = (hi.x - 1) as usize / 32;
    let left = u32::MAX << (lo.x % 32);
    let right = u32::MAX >> (31 - (hi.x - 1) % 32);
    for z in lo.y as usize..hi.y as usize {
        let row = &mut rows[z * stride + first..=z * stride + last];
        if first == last {
            row[0] |= left & right;
        } else {
            row[0] |= left;
            row[1..last - first].fill(u32::MAX);
            row[last - first] |= right;
        }
    }
}

impl GameWorld {
    //普通开局落旗后启用视野。选址和直接搭建的压测地图保持全图可见。
    pub(super) fn step_terrain_visibility(&mut self) {
        if self.terrain_visibility.is_empty() { return; }
        let minutes = self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.new_vision_requires_terrain_rules")
            .constants.battle.visibility_minutes;
        if self.tick_count * 60 % (TICKS_PER_HOUR * u64::from(minutes)) < 60 {
            self.refresh_terrain_visibility();
        }
    }

    //地形视野按横竖两个矩形的并集计算。联机各城共享当前视野，天气转差只收窄当下可见的部分。
    pub(crate) fn refresh_terrain_visibility(&mut self) {
        let rules = &self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.exploration_requires_rules_terrain").constants.battle;
        let step = i32::from(rules.visibility_step);
        let size = (IVec2::new(self.terrain.size_x(), self.terrain.size_z()) + IVec2::splat(step - 1)) / step;
        let stride = (size.x as usize).div_ceil(32);
        let len = stride * size.y as usize;
        let quantize = |r: f32| (r / step as f32 + 0.5).floor() as i32;
        let major = rules.terrain_sight * self.weather_definition(self.weather).vision_multiplier;
        let minor = major - quantize(major * 0.4) as f32 * step as f32;
        let lo = IVec2::new(quantize(-major), quantize(-minor)).min(IVec2::ZERO);
        let hi = IVec2::new(quantize(major + 1.0), quantize(minor + 1.0)).max(IVec2::ONE);
        let mut next = std::mem::take(&mut self.spatial.next_visible);
        next.resize(len * 2, 0);
        next.fill(0);
        let (sight, fringe) = next.split_at_mut(len);
        for c in &self.citizens {
            if self.on_expedition(c) { continue; }
            let p = IVec2::new(quantize(c.pos.x.floor()), quantize(c.pos.z.floor()));
            for (a, b) in [(lo, hi), (IVec2::new(lo.y, lo.x), IVec2::new(hi.y, hi.x))] {
                reveal(sight, stride, size, p + a, p + b);
                reveal(fringe, stride, size, p + a - IVec2::ONE, p + b + IVec2::ONE);
            }
        }
        let mut changed = self.terrain_visibility.len() != len;
        self.terrain_visibility.resize(len, [0, 0]);
        //居民在网格边界往返时，原先可见的格子退出一整格后才隐去。外圈不揭开未知地形。
        for ([visible, explored], (&inner, &outer)) in self.terrain_visibility.iter_mut().zip(sight.iter().zip(fringe.iter())) {
            let now = inner | (*visible & outer);
            changed |= *visible != now;
            *visible = now;
            *explored |= now;
        }
        self.spatial.next_visible = next;
        if changed {
            self.spatial.layout.sight += 1;
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        }
    }

    //地形光照与目标判定共用分辨率。
    fn visibility_grid(&self) -> (u32, u32) {
        let step = u32::from(self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.vision_needs_rules_terrain").constants.battle.visibility_step);
        (step, (self.terrain.size_x() as u32).div_ceil(step * 32))
    }

    //据点布置完成后只揭开所属玩家的地形，守卫本身仍需要居民靠近才能看到。
    pub(crate) fn scout_camp(&mut self, id: u32) {
        if self.terrain_visibility.is_empty() { return; }
        let camp = self.enemy_camps.iter().find(|c| c.id == id).expect_text("sim.world_gameplay.reconnaissance_positions_have_completed");
        let known = &mut self.towns[camp.owner as usize].scouted_terrain;
        let data = self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.camp_vision_requires_terrain_rules");
        let rules = &data.constants.battle;
        let step = i32::from(rules.visibility_step);
        let pad = IVec2::splat(i32::from(rules.camp_vision_padding));
        let ceil = IVec2::splat(step - 1);
        let size = (IVec2::new(self.terrain.size_x(), self.terrain.size_z()) + ceil) / step;
        let stride = (size.x as usize).div_ceil(32);
        let rows = &mut self.spatial.next_visible;
        rows.resize(self.terrain_visibility.len(), 0);
        rows.fill(0);
        for &(index, mask) in known.iter() { rows[index as usize] = mask; }
        let mut mark = |lo: IVec3, hi: IVec3| {
            let lo = (IVec2::new(lo.x, lo.z) - pad) / step;
            let hi = (IVec2::new(hi.x, hi.z) + pad + ceil) / step;
            reveal(rows, stride, size, lo, hi);
        };
        let center = Vec3::from_array(camp.center).floor().as_ivec3();
        mark(center, center);
        for part in 0..camp.props.len() {
            let p = camp.prop_world_pos(&self.terrain, part).floor().as_ivec3();
            mark(p, p);
            if camp.has_layout() {
                for (lo, hi) in camp.piece_boxes(data, part) { mark(lo, hi); }
            }
        }
        for slot in &camp.store_slots { mark(slot.cell, slot.cell); }
        for item in &self.dropped_items {
            if item.camp_loot.is_some_and(|loot| loot.camp == id) { mark(item.cell, item.cell); }
        }
        for h in self.hostiles.iter().filter(|h| h.camp_id == Some(id)) {
            let p = Vec3::from_array(h.pos).floor().as_ivec3();
            mark(p, p);
        }
        known.clear();
        known.extend(rows.iter().enumerate().filter_map(|(i, &bits)| (bits != 0).then_some((i as u32, bits))));
        self.spatial.layout.sight += 1;
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //客机选址期间保持全图可见。切换城镇后需要重新叠加当地的战役探索记录。
    pub fn terrain_sight_revision(&self) -> Option<(u8, u64)> {
        if self.terrain_visibility.is_empty()
            || self.viewer != 0 && self.players.iter().any(|p| p.player_id == self.viewer && !p.is_camp_placed)
        {
            return None;
        }
        Some((self.viewer, self.spatial.layout.sight))
    }

    //合并共享视野和本城探索记录，只返回实际变化的行段。
    pub fn sync_terrain_sight(&self, words: &mut Vec<[u32; 2]>) -> (std::ops::Range<usize>, u32, usize) {
        let (step, stride) = self.visibility_grid();
        let stride = stride as usize;
        let mut known = self.town(self.viewer).scouted_terrain.iter().peekable();
        let first = words.len() != self.terrain_visibility.len();
        words.resize(self.terrain_visibility.len(), [0, 0]);
        let mut rows = if first { 0..words.len() / stride } else { 0..0 };
        for (i, (dst, &src)) in words.iter_mut().zip(&self.terrain_visibility).enumerate() {
            let mut bits = src;
            if let Some(&(_, mask)) = known.next_if(|&&(index, _)| index as usize == i) {
                bits[1] |= mask;
            }
            if *dst != bits {
                *dst = bits;
                if rows.is_empty() { rows.start = i / stride; }
                if !first { rows.end = i / stride + 1; }
            }
        }
        (rows, step, stride)
    }

    //索引与着色器一致。地图外的坐标不能卷入相邻行。
    fn terrain_sight_bit(&self, pos: Vec3) -> Option<(usize, u32)> {
        if pos.x < 0.0 || pos.z < 0.0 || pos.x >= self.terrain.size_x() as f32 || pos.z >= self.terrain.size_z() as f32 {
            return None;
        }
        let (step, stride) = self.visibility_grid();
        let x = pos.x as u32 / step;
        let z = pos.z as u32 / step;
        Some(((z * stride + x / 32) as usize, 1 << (x % 32)))
    }

    //各类即时效果和战斗判定使用当前视野。
    pub fn terrain_visible(&self, pos: Vec3) -> bool {
        self.terrain_visibility.is_empty() || self.terrain_sight_bit(pos)
            .is_some_and(|(i, mask)| self.terrain_visibility[i][0] & mask != 0)
    }

    //静态建筑在探索后保留。战役标注的据点只揭示给接到消息的城镇。
    pub fn terrain_explored(&self, pos: Vec3) -> bool {
        self.terrain_explored_for(self.viewer, pos)
    }

    //房主按发令玩家收到的战役情报校验营地位置。
    pub fn terrain_explored_for(&self, owner: u8, pos: Vec3) -> bool {
        if self.terrain_visibility.is_empty() { return true; }
        let Some((i, mask)) = self.terrain_sight_bit(pos) else { return false };
        if self.terrain_visibility[i][1] & mask != 0 { return true; }
        let known = &self.town(owner).scouted_terrain;
        known.binary_search_by_key(&(i as u32), |&(index, _)| index)
            .is_ok_and(|j| known[j].1 & mask != 0)
    }

    //营地列表、镜头标记和场景效果统一使用已探索的位置。
    pub fn known_enemy_camps(&self) -> impl Iterator<Item = &crate::EnemyCamp> + Clone {
        self.enemy_camps.iter().filter(move |c| self.terrain_explored(c.center.into()))
    }

    //任务和城镇面板统计地图上能看到的存活守军。
    pub fn visible_camp_guards(&self, id: u32) -> usize {
        self.hostiles.iter().filter(|h| h.camp_id == Some(id) && h.hp > 0.0 && self.hostile_on_map(h)).count()
    }

    //整队的落脚范围必须一起检查，否则队长在迷雾中，外侧成员却可能出现在居民眼前。
    pub(crate) fn formation_in_sight(&self, center: IVec2, spread: i32) -> bool {
        if self.terrain_visibility.is_empty() { return false; }
        let (step, stride) = self.visibility_grid();
        let lo = (center - IVec2::splat(spread)).as_uvec2() / step;
        let hi = (center + IVec2::splat(spread)).as_uvec2() / step;
        let first = lo.x / 32;
        let last = hi.x / 32;
        (lo.y..=hi.y).any(|z| {
            (first..=last).any(|x| {
                let left = if x == first { u32::MAX << (lo.x % 32) } else { u32::MAX };
                let right = if x == last { u32::MAX >> (31 - hi.x % 32) } else { u32::MAX };
                self.terrain_visibility[(z * stride + x) as usize][0] & left & right != 0
            })
        })
    }

    //地图和点选可查看已探索地带的敌军，营地情报只对收到消息的城镇生效。
    pub fn hostile_on_map(&self, m: &HostileUnit) -> bool {
        m.kind == MonsterKind::TitanGary || m.kind.is_tentacle() || self.terrain_explored(m.pos.into())
    }

    //战斗、警报和追踪仍按当前视野判定，泰坦本体和触手由剧情控制。
    pub fn hostile_in_view(&self, m: &HostileUnit) -> bool {
        m.kind == MonsterKind::TitanGary || m.kind.is_tentacle() || self.terrain_visible(Vec3::from_array(m.pos))
    }

    //命中和战斗声效按实际发生点显示，场外的泰坦演出不受地图裁剪。
    pub fn combat_effect_in_view(&self, effect: crate::CombatEffect) -> bool {
        if let crate::CombatEffect::MonsterAttack { kind, .. } = effect
            && (kind == MonsterKind::TitanGary || kind.is_tentacle()) { return true; }
        self.terrain_visibility.is_empty() || self.terrain_sight_bit(effect.origin())
            .is_none_or(|(i, mask)| self.terrain_visibility[i][0] & mask != 0)
    }

    //家养、接管和已入陷阱的动物仍可从所属城镇的管理面板查看。
    pub fn wildlife_in_view(&self, w: &WildCritter) -> bool {
        !w.available_to_hunt() || self.terrain_visible(Vec3::from_array(w.pos))
            || w.kind.hunt_species(&self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.wildlife_needs_species_definition").animal_products).is_none()
    }
}
