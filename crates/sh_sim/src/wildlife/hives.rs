use crate::{GameWorld, HarvestKind, calendar::TICKS_PER_HOUR};

//蜂巢的采集编号与生存期共同存档，枯巢沿用原城镇的采集权限。
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct Colony {
    owner: u8,
    ends: u64,
    next: u64,
}

impl GameWorld {
    //每棵树只在伐倒时抽取一次，不能按挥斧次数重复生成蜂巢。
    pub(crate) fn drop_tree_hive(&mut self, i: usize, kind: HarvestKind) {
        let resources = self.resources.clone();
        let Some(rule) = resources.activities.gathering.as_ref().and_then(|g| g.hive.as_ref()) else { return };
        let weight = kind.landscape(&resources, self.biome).and_then(|e| rule.odds.get(&e.uri)).unwrap_or(&rule.base);
        if self.next_rand_u32() % (1 + u32::from(*weight)) != 0 { return; }
        let owner = self.citizens[i].work_player();
        let cell = self.citizens[i].cell_pos();
        self.drop_gathering_node(owner, cell, &rule.live);
    }

    //野外觅食与伐木共用原地采集物的生命周期，不把活蜂巢登记为库存物品。
    pub(crate) fn drop_gathering_node(&mut self, owner: u8, cell: glam::IVec3, uri: &str) {
        let resources = self.resources.clone();
        let gathering = resources.activities.gathering.as_ref().unwrap();
        let data = &resources.vanilla.as_ref().unwrap().landmarks;
        let Some(rule) = gathering.hive.as_ref().filter(|h| h.live == uri) else {
            self.place_gathering_node(None, data.gathering[uri], cell);
            return;
        };
        let dormant = rule.inactive.contains(self.season.key());
        let key = if dormant { &rule.dead } else { &rule.live };
        let Some(id) = self.place_gathering_node(dormant.then_some(owner), data.gathering[key], cell) else { return };
        if dormant { return; }
        let [hours, extra] = rule.duration;
        let ends = self.tick_count + u64::from(hours) * TICKS_PER_HOUR
            + u64::from(self.next_rand_u32()) % (1 + u64::from(extra) * TICKS_PER_HOUR);
        self.wildlife.hives.insert(id, Colony { owner, ends, next: self.tick_count });
    }

    //只有到期的蜂巢检查附近居民。冬季蜂群失活，原巢保留在原位并可正常采蜜。
    pub(super) fn step_hives(&mut self) {
        if self.wildlife.hives.is_empty() { return; }
        let resources = self.resources.clone();
        let rule = resources.activities.gathering.as_ref().unwrap().hive.as_ref().unwrap();
        let data = &resources.vanilla.as_ref().unwrap().landmarks;
        let dormant = rule.inactive.contains(self.season.key());
        let mut expired = Vec::new();
        let mut targets = Vec::new();
        for (&id, colony) in &mut self.wildlife.hives {
            if dormant || self.tick_count >= colony.ends {
                expired.push((id, colony.owner));
                continue;
            }
            if colony.next > self.tick_count { continue; }
            colony.next += u64::from(rule.minutes) * TICKS_PER_HOUR / 60;
            let center = self.harvest_nodes[self.harvest_index.ids.get(id).unwrap()].pos;
            let radius = f32::from(rule.radius);
            for (i, c) in self.citizens.iter().enumerate() {
                if c.hp <= 0.0 || c.pos.distance_squared(center) > radius * radius
                    || c.gear.slots.iter().flatten().any(|item| rule.immune.contains(&item.uri))
                    || c.conditions(&resources).any(|(def, _, _)| def.uri == rule.swarm || def.uri == rule.cooldown) {
                    continue;
                }
                targets.push(i);
            }
        }
        if !targets.is_empty() {
            let status = resources.sleep_rules().health.special.as_ref().unwrap().condition(&rule.attack).unwrap();
            for i in targets { self.apply_condition(i, status); }
        }
        for (id, owner) in expired {
            self.wildlife.hives.remove(&id);
            let node = &mut self.harvest_nodes[self.harvest_index.ids.get(id).unwrap()];
            if let Some((lo, hi)) = node.collision_bounds() { self.terrain.remove_collision_box(lo, hi); }
            let key = data.gathering[&rule.dead];
            node.kind = HarvestKind::flora(key, &data.flora[key as usize], node.yaw);
            self.spatial.layout.nodes += 1;
            self.request_harvest_node(owner, id);
        }
    }
}
