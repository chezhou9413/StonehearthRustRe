use sh_assets::i18n::ExpectText as _;
use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};
use sh_assets::vanilla::crypt::{CryptRules, Group, Role};

use crate::campaigns_tribute::scouts::{footprint, prop};
use crate::{CampKind, GameModeKind, GameWorld, HostileUnit, MonsterKind, SimEvent};

//每座墓穴分别记录首次受击和下次出兵。时间使用从开局起算的游戏小时。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Crypt {
    next: f32,
    defended: bool,
    candles: Vec<(usize, f32)>,
}

//当天已过指定时刻就等待次日，在午夜前后都只触发一次。
fn next_clock(now: f32, hour: f32) -> f32 {
    let at = (now / 24.0).floor() * 24.0 + hour;
    if at <= now { at + 24.0 } else { at }
}

impl GameWorld {
    //时间表随游戏日历推进，改变游戏速度不会额外生成一轮。
    fn crypt_hour(&self) -> f32 {
        self.calendar.elapsed_days as f32 * 24.0 + self.calendar.hour
    }

    //墓室、围栏与墓碑全部使用布局，在能走到所有构件的位置建立据点。
    pub(crate) fn place_crypt(&mut self, owner: u8, name: &str) -> Option<u32> {
        let data = self.resources.vanilla.clone().expect_text("sim.campaigns_crypt.tombs_need_battle_data");
        let rules = &data.crypt;
        let offsets: Vec<_> = rules.parts.iter().map(|p| p.piece.offset).collect();
        let plots: Vec<_> = rules.parts.iter().map(|part| footprint(&part.piece)).collect();
        let center = self.camp_on_plots(owner, rules.distance, rules.radius, &offsets, &plots)?;
        let id = self.place_enemy_camp(owner, CampKind::UndeadCrypt, name, center, Vec::new());
        let first = rules.first[0] + self.next_rand_f32() * rules.first[1];
        let next = next_clock(self.crypt_hour(), first);
        let camp = self.enemy_camps.last_mut().expect_text("sim.campaigns_crypt.tomb_built");
        camp.props = rules.parts.iter().map(|p| prop(&p.piece)).collect();
        camp.install_layout(&mut self.terrain, &data);
        camp.crypt = Some(Crypt { next, defended: false, candles: Vec::new() });
        self.scout_camp(id);
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        Some(id)
    }

    //石棺、围栏和墓碑各抽取一次自己的掉落表，主墓室的宝箱由清场事件发放。
    pub(crate) fn crypt_loot(&mut self, owner: u8, part: usize, feet: Vec3) {
        let data = self.resources.vanilla.clone().expect_text("sim.campaigns_crypt.tombs_need_battle_data");
        if let Some(table) = &data.crypt.parts[part].loot {
            self.drop_campaign_loot(owner, table, feet);
        }
    }

    //按组在原始偏移周围选择不同的可达地点，先安置位置固定的成员。
    fn crypt_positions(&mut self, owner: u8, center: [f32; 3], groups: &[Group]) -> Vec<(usize, [f32; 3])> {
        self.topology.ensure_fresh(&mut self.terrain);
        let origin = Vec3::from_array(center).floor().as_ivec3();
        //墓室可能已占据布局原点，用目标城镇的可达区域筛选出兵格。
        let Some((_, _, region)) = self.arrival_ground(owner) else { return Vec::new() };
        let mut order: Vec<_> = (0..groups.len()).collect();
        order.sort_by_key(|&i| groups[i].radius);
        let mut result = Vec::new();
        let mut taken = std::collections::HashSet::new();
        for i in order {
            let group = &groups[i];
            let base = origin + IVec3::new(group.offset[0], 0, group.offset[1]);
            let count = self.loot_count(group.count);
            let mut placed = 0;
            for cell in self.placement_cells(base, 0, group.radius) {
                if placed == count { break; }
                let Some((pos, r)) = self.encounter_ground(cell.x, cell.z) else { continue };
                if r != region || pos[1] != center[1] || self.is_plot_blocked_by_obstacle(cell)
                    || !taken.insert((cell.x, cell.z)) { continue; }
                result.push((i, pos));
                placed += 1;
            }
        }
        result
    }

    //出兵在战斗结算以外进行，避免同一步命中改变现有怪物的索引。
    fn spawn_undead(&mut self, index: usize, rules: &CryptRules, nightly: bool, now: f32) {
        let camp = &self.enemy_camps[index];
        let (camp_id, center, owner) = (camp.id, camp.center, camp.owner);
        let groups = if nightly { &rules.nightly } else { &rules.guards };
        let members = self.crypt_positions(owner, center, groups);
        if members.is_empty() { return; }
        let worth = self.town(owner).scores.net_worth();
        let home = self.player_camp(owner);
        let dawn = next_clock(now, rules.dawn);
        self.wave_counter += 1;
        if !nightly { self.events.push(SimEvent::CryptGuards { pos: center.into() }); }
        for (i, pos) in members {
            let group = &groups[i];
            let kind = match group.role {
                Role::Necromancer => MonsterKind::Necromancer,
                Role::Zombie => MonsterKind::Zombie,
                Role::Skeleton => MonsterKind::Skeleton,
            };
            let leave = nightly.then(|| dawn + self.loot_count(rules.departure) as f32 / 3600.0);
            let id = self.alloc_entity_id();
            let (hp, armor, stats) = self.monster_tuned_stats(kind, Some(&group.template), id, worth);
            self.hostiles.push(HostileUnit {
                id, kind, pos, yaw: (home.x - pos[0]).atan2(home.z - pos[2]),
                hp, max_hp: hp, attack_cd: 0.0, target_citizen: None, siege_aim: None, raiding: false, spawn_pos: pos,
                wave_id: self.wave_counter, target_town: Some(owner), camp_id: Some(camp_id), healing_target: None,
                custom_name: None, anim_time: 0.0, moving: false, attack_anim_timer: 0.0, melee_pose: None, melee_sound: None, panic: None, gear_pulse: Default::default(),
                template: Some(group.template.clone()), guard: Some(crate::combat::Guard { leash: group.leash, leave }),
                armor, stats, buffs: Default::default(),
                carried_loot: None, defeated_by: None, swing_count: 0, patrol_timer: 0.0, retreat_goal: None, repath_timer: 0.0,
                path: Default::default(),
            });
        }
    }

    //日出离场不产生击杀、经验或战利品，墓室已毁的队伍仍会按时离开。
    pub(crate) fn step_crypts(&mut self, online: &[bool; crate::MAX_TOWNS]) {
        let now = self.crypt_hour();
        for unit in self.hostiles.extract_if(.., |m| m.hp > 0.0
            && m.guard.as_ref().and_then(|c| c.leave).is_some_and(|at| now >= at)) {
            self.enemy_memory.remove(&unit.id);
            self.events.push(SimEvent::UndeadDissolve { pos: unit.pos.into() });
        }
        if !self.enemy_camps.iter().any(|c| c.crypt.is_some()) { return; }
        let data = self.resources.vanilla.clone().expect_text("sim.campaigns_crypt.tombs_need_battle_data");
        let rules = &data.crypt;
        for i in 0..self.enemy_camps.len() {
            let Some(mut site) = self.enemy_camps[i].crypt.take() else { continue };
            let camp = &self.enemy_camps[i];
            let core = &camp.props[rules.core];
            let active = online[camp.owner as usize] && !camp.peaceful_truce && self.game_mode != GameModeKind::Peaceful;
            let destroyed = core.hp <= 0.0;
            if active && !site.defended && core.hp < core.max_hp {
                site.defended = true;
                self.spawn_undead(i, rules, false, now);
            }
            if destroyed {
                if site.candles.is_empty() {
                    for (p, _) in rules.parts.iter().enumerate().filter(|(_, part)| part.candle) {
                        site.candles.push((p, now + self.loot_count(rules.candles) as f32 / 3600.0));
                    }
                }
                site.candles.retain(|&(part, at)| {
                    if now < at { return true; }
                    let camp = &mut self.enemy_camps[i];
                    let pos = camp.prop_world_pos(&self.terrain, part);
                    camp.set_camp_piece(&mut self.terrain, &data, part, false);
                    camp.props[part].hp = 0.0;
                    self.events.push(SimEvent::UndeadDissolve { pos });
                    false
                });
                if site.candles.is_empty() { continue; }
            } else if active && now >= site.next {
                site.next = now + rules.interval[0] + self.next_rand_f32() * rules.interval[1];
                self.spawn_undead(i, rules, true, now);
            }
            self.enemy_camps[i].crypt = Some(site);
        }
    }
}
