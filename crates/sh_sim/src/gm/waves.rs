use sh_assets::i18n as lang;
use crate::{BulletinKind, GameWorld, MonsterKind};
use sh_assets::vanilla::kingdoms::encounters::{Unit, Wave};

//成员沿用对应职业的战斗动作、仇恨和寻路。
pub(crate) fn battle_kind(unit: Unit) -> MonsterKind {
    use MonsterKind as M;
    match unit {
        Unit::Worker => M::GoblinWorker,
        Unit::Warrior => M::GoblinGuard,
        Unit::Tamer => M::GoblinWolfTrainer,
        Unit::Shaman => M::GoblinBannerman,
        Unit::Chieftain => M::GoblinChieftain,
        Unit::Wolf => M::GoblinWolf,
        Unit::Marauder => M::GoblinMarauder,
        Unit::Thief => M::GoblinThief,
        Unit::Footman => M::OrcFootman,
        Unit::Archer => M::KoboldArcher,
        Unit::Knight => M::OrcKnight,
        Unit::Cleric => M::OrcCleric,
        Unit::Warchief => M::OrcWarchief,
        Unit::Ogre => M::OgreDestroyer,
        Unit::Beetle => M::CorruptBeetle,
        Unit::Entling => M::Entling,
        Unit::Alligator => M::Alligator,
        Unit::Zilla => M::Zilla,
        Unit::Skeleton => M::Skeleton,
        Unit::Zombie => M::Zombie,
        Unit::Giant => M::SkeletonGiant,
        Unit::Necromancer => M::Necromancer,
    }
}

impl GameWorld {
    //只在创建波次时抽取阵容，公告等待期间不重新抽签。
    pub(super) fn pick_wave(&mut self, pool: &[Wave], level: u32) -> Option<usize> {
        let candidates = pool.iter().enumerate().filter(|(_, w)| (w.range[0]..=w.range[1]).contains(&level));
        let total = candidates.clone().map(|(_, w)| w.weight).sum::<u32>();
        if total == 0 { return None; }
        let mut roll = self.next_rand_u32() % total;
        for (i, wave) in candidates {
            if roll < wave.weight { return Some(i); }
            roll -= wave.weight;
        }
        unreachable!()
    }

    //每抽满一种兵的出场上限，就从本次的权重池中移除。
    pub(super) fn spawn_profile_wave(&mut self, owner: u8, origin: [f32; 3], wave: &Wave, level: u32) -> u32 {
        let count = wave.ratio.map_or_else(|| (level as f32).sqrt(), |r| level as f32 * r).ceil() as usize;
        let mut pool: Vec<_> = wave.members.iter().map(|m| (m, m.limit.unwrap_or(u16::MAX))).collect();
        let mut members = Vec::new();
        let mut squad = Vec::new();
        for _ in 0..count {
            if pool.is_empty() { break; }
            let mut roll = self.next_rand_u32() % pool.iter().map(|(m, _)| m.weight).sum::<u32>();
            let i = pool.iter().position(|(m, _)| {
                if roll < m.weight { return true; }
                roll -= m.weight;
                false
            }).unwrap();
            let (member, remaining) = &mut pool[i];
            let rank = member.level.map_or(1, |[a,b]| a + (self.next_rand_u32() % u32::from(b - a + 1)) as u8);
            members.push((*member, rank));
            squad.push(battle_kind(member.unit));
            *remaining -= 1;
            if *remaining == 0 { pool.remove(i); }
        }
        let start = self.hostiles.len();
        let wave_id = self.spawn_town_squad(Some(owner), origin, &squad, squad.len());
        let gm = &mut self.towns[owner as usize].story.gm;
        for (h, (m, rank)) in self.hostiles.iter_mut().skip(start).zip(members) {
            h.custom_name = m.label.as_deref().map(lang::resolve_text);
            if let Some(hp) = m.health_per_citizen {
                h.max_hp = f32::from(hp) * level as f32;
                h.hp = h.max_hp;
            }
            if rank > 1 { h.stats.power += f32::from(rank - 1); }
            if m.model.is_some() || m.siege || m.outfit.is_some() {
                gm.wave_members.insert(h.id, super::outpost::Appearance {
                    model: m.model.clone(), outfit: m.outfit.clone(), siege: m.siege, scale: m.scale,
                });
            }
        }
        wave_id
    }

    //同一炉火只有一张待确认的挑战书，拒绝时不改变等级。
    pub(crate) fn offer_glory_wave(&mut self, owner: u8, level: u16) -> bool {
        let Some(k) = self.kingdom_profile(owner) else { return false };
        if k.glory_waves.is_empty() { return false; }
        if self.town(owner).story.gm.glory_offer.is_some() { return true; }
        let waves = k.glory_waves.clone();
        let Some(index) = self.pick_wave(&waves, u32::from(level)) else { return true };
        let id = self.push_bulletin_for(owner, BulletinKind::Quest, lang::message("sim.gm.fire_warriors_i_don_t", &[format_args!("{level}")]),
            waves[index].title.clone(), None, vec!["i18n(sim.gm.fight)".into(), "i18n(sim.gm.we_ll_talk_later)".into()]);
        self.town_mut(owner).story.gm.glory_offer = Some((id, index));
        true
    }

    //接战时重新检查城镇与炉火位置。
    pub(crate) fn reply_glory_wave(&mut self, owner: u8, id: u32, answer: u8) -> bool {
        let Some((notice, slot)) = self.town(owner).story.gm.glory_offer else { return false };
        if notice != id { return false; }
        self.town_mut(owner).story.gm.glory_offer = None;
        let city = &self.town(owner).town_progression;
        if answer != 0 || city.tier2_hearth != Some(2) || city.glory_wave.is_some() { return true; }
        let level = u32::from(city.glory_level);
        let Some((_, pos)) = self.town_arrival(owner) else {
            self.push_bulletin_for(owner, BulletinKind::Info, "i18n(sim.gm.s_open_space_around_fire)".into(),
                "i18n(sim.gm.make_room_challenger_near_fire)".into(), None, Vec::new());
            return true;
        };
        let spec = self.kingdom_profile(owner).unwrap().glory_waves[slot].clone();
        let wave = self.spawn_profile_wave(owner, pos.to_array(), &spec, level);
        self.town_mut(owner).town_progression.glory_wave = Some(wave);
        if owner == 0 { self.town_progression = self.town(0).town_progression.clone(); }
        true
    }
}
