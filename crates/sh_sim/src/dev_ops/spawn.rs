use super::*;

impl GameWorld {
    //战宠创建后保存所属城镇和当前等级对应的成长基数。
    pub(super) fn arm_companion(&mut self, id: usize, owner: u8, c: DevCreatureConfig) {
        let profile = self.wild_critters[id].companion_rules(&self.resources);
        let lv = c.level.clamp(1, profile.max_level());
        let prev = f32::from(lv - 1);
        self.wild_critters[id].pet_combat = Some(crate::ecology::PetCombat {
            owner, level: lv, hp: c.hp.max(1.0), max_hp: c.hp.max(1.0),
            power: c.power.max(0.0), armor: c.armor.max(0.0),
            base_hp: c.hp.max(1.0) / (1.0 + profile.health_growth * prev),
            base_power: c.power.max(0.0) / (1.0 + profile.power_growth * prev),
            base_armor: c.armor.max(0.0) / (1.0 + profile.armor_growth * prev),
            speed_mult: c.speed_mult.clamp(0.1, 5.0),
            attack_speed: c.attack_speed.clamp(0.1, 5.0), exp: 0,
            attack_anim: None, pending_hit: None, next_hit: 0, last_target: 0,
        });
    }

    //按目录生成敌对和中立单位。
    pub(super) fn dev_spawn(&mut self, action: DevAction) -> Applied {
        let first = self.next_entity_id;
        match action {
            DevAction::SpawnMonster(index, cell, cfg) => {
                let mod_def = index.checked_sub(crate::MonsterKind::COUNT)
                    .and_then(|i| self.resources.vanilla.as_deref()?.monsters_gm.mod_monsters.get(i))
                    .cloned();
                let kind = match (&mod_def, crate::MonsterKind::from_index(index)) {
                    (Some(def), _) => crate::MonsterKind::from_mod_base(&def.base_kind),
                    (None, Some(kind)) => kind,
                    (None, None) => return Err(format!("找不到怪物序号：{index}")),
                };
                let template = mod_def.as_ref().map(|d| d.tuning_key.clone());
                let base = cell.unwrap_or_else(|| {
                    let cx = self.camp_center.x.floor() as i32;
                    let cz = self.camp_center.z.floor() as i32;
                    let y = self.terrain.surface_y(cx, cz).unwrap_or(13) + 1;
                    glam::IVec3::new(cx, y, cz)
                });
                let worth = self.players.iter().find(|pl| pl.player_id == 0)
                    .map_or_else(|| crate::survival::compute_town_net_worth(self), |pl| pl.net_worth);
                let count = cfg.as_ref().map_or(1, |c| c.count.clamp(1, 30));
                let dev_drops: Vec<(u16, u8, u16)> = cfg.as_ref().map(|c| c.drops.iter()
                    .filter_map(|(uri, q, n)| self.resources.find(uri)
                        .map(|id| (id.0, (*q).clamp(1, 4), (*n).max(1))))
                    .collect()).unwrap_or_default();
                let label = mod_def.as_ref().map_or_else(|| kind.label().to_string(), |d| d.display_name.clone());
                let mut spawned = 0u32;
                for _ in 0..count {
                    let mut spot = None;
                    'search: for r in 0..=6i32 {
                        for dz in -r..=r {
                            for dx in -r..=r {
                                if dx.abs().max(dz.abs()) != r { continue; }
                                for dy in [0, -1, 1, -2] {
                                    let p = base + glam::IVec3::new(dx, dy, dz);
                                    if self.terrain.in_bounds(p.x, p.y, p.z)
                                        && self.terrain.is_walkable(p.x, p.y, p.z)
                                        && self.terrain.get(p.x, p.y, p.z).is_air()
                                        && !self.citizens.iter().any(|c| c.cell_pos() == p)
                                        && !self.hostiles.iter().any(|m| glam::Vec3::from_array(m.pos).floor().as_ivec3() == p)
                                    {
                                        spot = Some(p);
                                        break 'search;
                                    }
                                }
                            }
                        }
                    }
                    let Some(p) = spot else { break };
                    let pos = [p.x as f32 + 0.5, p.y as f32, p.z as f32 + 0.5];
                    let mut enemy = self.make_hostile(kind, pos, worth, template.clone());
                    enemy.dev_custom.dev_spawn = true;
                    enemy.custom_name = mod_def.as_ref().map(|d| d.display_name.clone());
                    if let Some(c) = cfg.as_ref() {
                        enemy.max_hp = c.hp.max(1.0);
                        enemy.hp = enemy.max_hp;
                        enemy.armor = c.armor.max(0.0);
                        enemy.stats.power = c.power.max(0.0);
                        enemy.stats.menace = c.menace.max(0.0);
                        enemy.stats.pierce = c.pierce.clamp(0.0, 1.0);
                        enemy.stats.courage = c.courage.max(0.0);
                        enemy.stats.reward = c.reward.max(0.0);
                        enemy.raiding = c.raiding;
                        enemy.dev_custom = crate::combat::DevMonsterCustom {
                            menace: Some(c.menace.max(0.0)),
                            speed_mult: Some(c.speed_mult.clamp(0.1, 5.0)),
                            attack_speed: Some(c.attack_speed.clamp(0.1, 5.0)),
                            drops_custom: !dev_drops.is_empty(),
                            drops: dev_drops.clone(),
                            dev_spawn: true,
                        };
                    }
                    self.hostiles.push(enemy);
                    spawned += 1;
                }
                if spawned == 0 { return Err("附近找不到可以站立的空地".into()); }
                self.rev_world_state = self.rev_world_state.wrapping_add(1);
                self.ledger.mark_dirty();
                Ok((first, spawned as usize, format!("已刷出 {spawned} 只怪物 {label}")))
            }
            DevAction::SpawnCreature(ref key, count, cell, cfg) => {
                let n = (count as usize).clamp(1, 30);
                let info = self.catalog_creatures().iter().find(|c| c.key == *key).cloned();
                let Some(info) = info else { return Err(format!("找不到活体：{key}")); };
                let base = cell.unwrap_or_else(|| {
                    let cx = self.camp_center.x.floor() as i32;
                    let cz = self.camp_center.z.floor() as i32;
                    let y = self.terrain.surface_y(cx, cz).unwrap_or(13) + 1;
                    glam::IVec3::new(cx, y, cz)
                });
                let cfg = if info.attack { Some(cfg.unwrap_or_else(|| dev_creature_defaults(&self.resources, key))) } else { None };
                let parts: Vec<&str> = key.split(':').collect();
                // 鱼必须进露天水柱，靠水边点一下就放进去。
                if info.aquatic && parts.len() == 4 && parts[1] == "fish" {
                    let Ok(species) = parts[2].parse::<u16>() else { return Err("鱼的编号无效".into()) };
                    let Ok(fry_u8) = parts[3].parse::<u8>() else { return Err("鱼的生长阶段无效".into()) };
                    let fry = fry_u8 != 0;
                    if species as usize >= self.resources.activities.aquatic.len() { return Err("鱼的编号越界".into()) }
                    let mut spawned = 0usize;
                    for _ in 0..n {
                        if self.dev_spawn_aquatic(species, fry, base) { spawned += 1; }
                    }
                    if spawned == 0 { return Err("附近没有可用水域".into()) }
                    return Ok((first, spawned, format!("已放入水里 {spawned} 条{}", info.name)));
                }
                let kind = match parts.as_slice() {
                    ["critter", "wild", i] => i.parse::<usize>().ok()
                        .and_then(|i| WILD_CRITTERS.get(i).copied()),
                    ["critter", "cave", b, i] => b.parse::<u8>().ok()
                        .zip(i.parse::<u8>().ok())
                        .and_then(|(biome, index)| {
                            self.resources.biomes.get(biome as usize)
                                .and_then(|b| b.cavern.as_ref())
                                .and_then(|c| c.wildlife.get(index as usize))
                                .map(|a| CritterKind::Cavern { biome, index, base: a.base })
                        }),
                    ["critter", "livestock", s] => s.parse::<u8>().ok()
                        .filter(|&s| self.resources.vanilla.as_ref()
                            .is_some_and(|v| (s as usize) < v.ecology.pasture_indices.len()))
                        .map(|s| CritterKind::Grazing(LivestockKind::from_u8(s))),
                    ["critter", "mod", i] => i.parse::<u16>().ok()
                        .filter(|&i| self.resources.vanilla.as_ref()
                            .is_some_and(|v| (i as usize) < v.monsters_gm.mod_critters.len()))
                        .map(CritterKind::Modded),
                    _ => None,
                };
                let Some(kind) = kind else { return Err(format!("活体代码无效：{key}")); };
                if info.aquatic {
                    let Some(p) = crate::wildlife::water_landing(&self.terrain, base, 8) else {
                        return Err("放置水生动物需要水面".into());
                    };
                    for _ in 0..n { self.spawn_critter(kind, p); }
                    self.rev_world_state = self.rev_world_state.wrapping_add(1);
                    return Ok((first, n, format!("已放入水中 {n} 只{}", info.name)));
                }
                let mut spawned = 0usize;
                'search: for r in 0..=8i32 {
                    for dz in -r..=r {
                        for dx in -r..=r {
                            if dx.abs().max(dz.abs()) != r { continue; }
                            for dy in [0, -1, 1, -2] {
                                let p = base + glam::IVec3::new(dx, dy, dz);
                                if self.terrain.in_bounds(p.x, p.y, p.z)
                                    && self.terrain.is_walkable(p.x, p.y, p.z)
                                    && self.terrain.get(p.x, p.y, p.z).is_air()
                                {
                                    let id = self.spawn_critter(kind, p);
                                    self.wild_critters[id].growth_left = 0.0;
                                    if let Some(c) = cfg {
                                        self.arm_companion(id, 0, c);
                                    }
                                    spawned += 1;
                                    if spawned >= n { break 'search; }
                                    break;
                                }
                            }
                        }
                    }
                }
                if spawned == 0 { return Err("附近找不到可以站立的空地".into()) }
                self.rev_world_state = self.rev_world_state.wrapping_add(1);
                self.ledger.mark_dirty();
                Ok((first, spawned, format!("已放出 {spawned} 只{}", info.name)))
            }
            _ => unreachable!("调试操作分组错误"),
        }
    }
}
