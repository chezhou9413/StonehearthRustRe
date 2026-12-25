use sh_assets::i18n::{self as lang, ExpectText as _};
mod camp;

use glam::Vec3;
use serde::{Deserialize, Serialize};

use crate::campaigns_step::EVT_DRAGONBORN;
use crate::{BulletinKind, CritterKind, GameWorld, MonsterKind, SimEvent};
use super::{VisitorPose, visit_hour};

const FLOX: &str = "stonehearth/data/gm/campaigns/dragonborn_king/arcs/trigger/dragonborn_king/encounters/portraits/flox_icedragon.png";
const GHOST: &str = "stonehearth/data/gm/campaigns/dragonborn_king/arcs/trigger/dragonborn_king/encounters/portraits/ghostly_voice.png";

//求援、交战与答谢共用一场遭遇，来信关闭后仍能从当前页继续。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Page {
    Plea, Spirit, Urgent, Guard, Thanks, Name, Duty, Years, Hatch, Failed, Fading,
}

//铜龙蛋与城门独立受击，胜利时保留龙王和蛋直到玩家答应托付。
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct DragonGuard {
    pub owner: u8,
    pub wave: u32,
    pub king: [f32; 3],
    pub egg: [f32; 3],
    pub gate: [f32; 3],
    pub gate_id: u32,
    pub gate_hp: Option<f32>,
    pub king_hp: f32,
    pub egg_destroyed: bool,
    page: Page,
    pub(super) bulletin: u32,
    pub(super) until: f32,
}

impl DragonGuard {
    pub const GATE_URI: &'static str = "stonehearth:portals:portcullis_dragonborn";
    pub const KING_HEALTH: f32 = 50.0;
    pub const GATE_HEALTH: f32 = 6000.0;

    //守卫结束后停止时限和攻击，答谢对话不再倒计时。
    pub fn fighting(&self) -> bool {
        matches!(self.page, Page::Plea | Page::Spirit | Page::Urgent | Page::Guard)
    }

    //失守后场景只留下遗迹，失败信件等待玩家阅读。
    pub fn visible(&self) -> bool {
        self.page != Page::Failed
    }

    //闸门切口宽高各四格，守军可穿行，迎面来袭的亡灵会触发破门伤害。
    pub(crate) fn set_gate(&self, terrain: &mut crate::voxel_world::VoxelWorld, present: bool) {
        let center = Vec3::from_array(self.gate).floor().as_ivec3();
        for dx in -2..2 {
            let cell = center + glam::IVec3::X * dx;
            for dy in 0..4 {
                terrain.door_cell(cell + glam::IVec3::Y * dy, self.gate_id, self.owner, false, present);
            }
        }
    }

    //先攻击闸门，门倒塌后才按追兵编号分别攻击龙王和铜龙蛋。
    pub(crate) fn objective(&self, hostile: u32) -> crate::combat::SiegeTarget {
        use crate::combat::SiegeTarget;
        if self.gate_hp.is_some() { SiegeTarget::Gate(self.gate_id) }
        else if hostile % 3 == 0 { SiegeTarget::Egg(self.gate_id) }
        else { SiegeTarget::King(self.gate_id) }
    }

    //任务结束、目标被毁或城堡已更换时，原动作立即失效。
    pub(crate) fn target_position(&self, target: crate::combat::SiegeTarget) -> Option<Vec3> {
        use crate::combat::SiegeTarget;
        if !self.fighting() || self.egg_destroyed || self.king_hp <= 0.0 { return None; }
        let pos = match target {
            SiegeTarget::Gate(id) if id == self.gate_id && self.gate_hp.is_some_and(|hp| hp > 0.0) => self.gate,
            SiegeTarget::King(id) if id == self.gate_id && self.gate_hp.is_none() => self.king,
            SiegeTarget::Egg(id) if id == self.gate_id && self.gate_hp.is_none() => self.egg,
            _ => return None,
        };
        Some(pos.into())
    }

    //攻击只结算到起手时选择的目标，闸门掉落由剧情统一处理。
    pub(crate) fn strike(&mut self, target: crate::combat::SiegeTarget, damage: f32) {
        use crate::combat::SiegeTarget;
        match target {
            SiegeTarget::Gate(_) => {
                let hp = self.gate_hp.as_mut().expect_text("sim.campaigns_visitors.target_gate_still");
                *hp = (*hp - damage).max(0.0);
            }
            SiegeTarget::Egg(_) => self.egg_destroyed = true,
            SiegeTarget::King(_) => self.king_hp = (self.king_hp - damage).max(0.0),
            _ => unreachable!("{}", lang::tr("sim.campaigns_visitors.castle_hit_only_gates_dragon")),
        }
    }

    //战役页与失守判定使用同一个日历时钟。
    pub fn hours_left(&self, world: &GameWorld) -> f32 {
        let now = if self.fighting() { world.story_hour(self.owner) } else { visit_hour(world) };
        (self.until - now).max(0.0)
    }

    //龙王立于石台面朝龙蛋，北侧闸门由门组件单独绘制。
    pub(super) fn actors<'a>(self) -> impl Iterator<Item = VisitorPose<'a>> {
        let mut king = VisitorPose::standing("stonehearth/entities/npc/dragonborn/dragonborn_king.qb", self.king, 0.14);
        king.yaw = Some(std::f32::consts::PI);
        king.gesturing = self.page == Page::Hatch;
        let egg = VisitorPose::standing("stonehearth/entities/pets/dragon_whelp_copper/egg/dragon_copper_egg_fertilized.qb", self.egg, 0.1);
        [king, egg].into_iter()
    }
}

impl GameWorld {
    //守卫开始时亡灵已经在城门外，是否阅读求援信不会暂停围攻。
    pub(super) fn start_dragonborn_visit(&mut self, owner: u8, now: f32) -> bool {
        let Some((king, egg, gate, origin)) = self.place_dragon_castle(owner) else { return false };
        let data = self.resources.vanilla.clone().expect_text("sim.campaigns_visitors.castle_siege_requires_definition_dragon");
        let mut squad = Vec::new();
        let kinds = [MonsterKind::WolfSkeleton, MonsterKind::Skeleton, MonsterKind::SkeletonGiant];
        for (kind, range) in kinds.into_iter().zip(data.visits.enemy_counts) {
            squad.extend(std::iter::repeat_n(kind, self.loot_count(range) as usize));
        }
        let wave = self.spawn_town_squad(Some(owner), origin, &squad, squad.len());
        let worth = self.town(owner).scores.net_worth();
        for m in self.hostiles.iter_mut().filter(|m| m.wave_id == wave) {
            let key = match m.kind {
                MonsterKind::WolfSkeleton => "undead_dragonborn/wolf_skeleton",
                MonsterKind::Skeleton => "undead_dragonborn/scaled_undead",
                MonsterKind::SkeletonGiant => "undead_dragonborn/skeleton_giants",
                _ => continue,
            };
            m.assign_template(&data.monsters_gm.monsters[key], worth, self.game_mode, &data);
        }
        let guard = DragonGuard {
            owner, wave, king, egg, gate, gate_id: self.alloc_entity_id(), until: now + data.visits.siege_hours, king_hp: DragonGuard::KING_HEALTH,
            gate_hp: Some(DragonGuard::GATE_HEALTH), egg_destroyed: false, bulletin: 0, page: Page::Plea,
        };
        guard.set_gate(&mut self.terrain, true);
        self.topology.ensure_fresh(&mut self.terrain);
        self.dragon_page(guard, Page::Plea);
        true
    }

    //每次翻页只生成当前问题的选项，结束对话不会把谢礼重复加入城镇。
    fn dragon_page(&mut self, mut guard: DragonGuard, page: Page) {
        let owner = guard.owner;
        use Page::*;
        let plea;
        let (title, message, choices): (&str, &str, &[&str]) = match page {
            Plea => {
                let hours = self.resources.vanilla.as_ref().expect_text("sim.campaigns_visitors.we_need_definition_dragon_king").visits.siege_hours;
                plea = lang::message("sim.campaigns_visitors.please_help_me_dead_surrounding", &[format_args!("{hours}")]);
                ("i18n(sim.campaigns_visitors.s_whisper_my_head)", &plea, &["i18n(sim.campaigns_visitors.who_s_talking_what_s)", "i18n(sim.campaigns_visitors.where_how_i_help)", "i18n(sim.campaigns_visitors.we_re_our_way)"])
            }
            Spirit => ("i18n(sim.campaigns_visitors.whispers_become_figure)", "i18n(sim.campaigns_visitors.i_am_soul_ancient_times)",
                &["i18n(sim.campaigns_visitors.what_do_we_get)", "i18n(sim.campaigns_visitors.who_s_surrounding)"]),
            Urgent => ("i18n(sim.campaigns_visitors.voice_king_dragons_grown_more)", "i18n(sim.campaigns_visitors.s_too_late_tell_dead)",
                &["i18n(sim.campaigns_visitors.okay)", "i18n(sim.campaigns_visitors.we_ll_send_reinforcements)"]),
            Thanks => ("i18n(sim.campaigns_visitors.sound_again)", "i18n(sim.campaigns_visitors.thank_coming_save_me_i)",
                &["i18n(sim.campaigns_visitors.who)", "i18n(sim.campaigns_visitors.what_guarding)", "i18n(sim.campaigns_visitors.how_long_have_here)"]),
            Name => ("i18n(sim.campaigns_visitors.king_dragons_smiles_little)", "i18n(sim.campaigns_visitors.i_m_frozens_dragons_long)",
                &["i18n(sim.campaigns_visitors.why_here)", "i18n(sim.campaigns_visitors.how_long_have_here)"]),
            Duty => ("i18n(sim.campaigns_visitors.king_dragons_proud_stand_straight)", "i18n(sim.campaigns_visitors.king_s_duty_protect_dragon)",
                &["i18n(sim.campaigns_visitors.how_i_help_young_dragon)", "i18n(sim.campaigns_visitors.who)", "i18n(sim.campaigns_visitors.how_long_have_here)"]),
            Years => ("i18n(sim.campaigns_visitors.king_dragons_sighing)", "i18n(sim.campaigns_visitors.too_many_summers_have_passed)",
                &["i18n(sim.campaigns_visitors.what_guarding)", "i18n(sim.campaigns_visitors.who)", "i18n(sim.campaigns_visitors.s_end)"]),
            Hatch => ("i18n(sim.campaigns_visitors.king_dragons_breathed_softly_eggs)", "i18n(sim.campaigns_visitors.i_m_about_disintegrate_last)",
                &["i18n(sim.campaigns_visitors.we_ll_take_care_rest)"]),
            Failed => ("i18n(sim.campaigns_visitors.whispers_sound_hard_again)", if guard.egg_destroyed { "i18n(sim.campaigns_visitors.when_eggs_copper_dragon_were)" }
                else if guard.king_hp <= 0.0 { "i18n(sim.campaigns_visitors.i_t_hold_any_longer)" }
                else { "i18n(sim.campaigns_visitors.i_t_wait_reinforcements_i)" }, &["i18n(sim.campaigns_visitors.im_sorry)"]),
            Guard | Fading => unreachable!(),
        };
        let message = match (page, self.kingdom_profile(owner).and_then(|k| k.dragon_dialogue.as_ref())) {
            (Years, Some(lines)) => lines[0].as_str(),
            (Hatch, Some(lines)) => lines[1].as_str(),
            _ => message,
        };
        let (speaker, portrait) = if matches!(page, Plea | Failed) { ("i18n(sim.campaigns_visitors.ghost_like_voice)", GHOST) } else { ("i18n(sim.campaigns_visitors.felix_ice_dragon)", FLOX) };
        let focus = if page == Hatch { guard.egg } else { guard.king };
        let previous = guard.bulletin;
        guard.page = page;
        guard.bulletin = self.push_story_bulletin_at(owner, BulletinKind::Quest, title.into(), message.into(), speaker, portrait,
            Some(EVT_DRAGONBORN), choices.iter().map(|s| (*s).to_string()).collect(), Some(focus));
        self.bulletins[0].continued_from = (previous != 0).then_some(previous);
        self.town_mut(owner).story.visits.dragon_guard = Some(guard);
    }

    //保留原脚本中的回问分支，最后一次确认才触发破壳。
    pub(crate) fn resolve_dragonborn_visit(&mut self, owner: u8, choice: u8) -> bool {
        use Page::*;
        let Some(mut guard) = self.town(owner).story.visits.dragon_guard else { return true };
        let next = match (guard.page, choice) {
            (Plea, 0 | 1) => Spirit,
            (Plea, 2) | (Urgent, _) => Guard,
            (Spirit, _) => Urgent,
            (Thanks, 0) => Name,
            (Thanks, 1) => Duty,
            (Thanks, 2) | (Name, 1) | (Duty, 2) => Years,
            (Name | Years, 0) => Duty,
            (Years | Duty, 1) => Name,
            (Duty, 0) | (Years, 2) => Hatch,
            (Hatch, _) => Fading,
            (Failed, _) => { self.town_mut(owner).story.visits.dragon_guard = None; return true; }
            _ => return false,
        };
        if matches!(next, Guard | Fading) {
            guard.page = next;
            guard.bulletin = 0;
            if next == Fading {
                let fade = self.resources.vanilla.as_ref().expect_text("sim.campaigns_visitors.shell_needs_definition_dragon_king").visits.fade_seconds;
                guard.until = visit_hour(self) + self.loot_count(fade) as f32 / 3600.0;
                self.dragon_poof(guard.egg);
            }
            self.town_mut(owner).story.visits.dragon_guard = Some(guard);
        } else {
            self.dragon_page(guard, next);
        }
        true
    }

    //营地零件只有在战斗中被击毁才掉落实物，剧情退场不掉落。
    fn dragon_loot(&mut self, owner: u8, pos: [f32; 3], uri: &str, count: u16) {
        let Some(kind) = self.resources.find(uri) else {
            log::warn!("{}", lang::trf("sim.campaigns_visitors.dragon_king_s_camp_registered", &[format_args!("{uri}")]));
            return;
        };
        let item = crate::storage::CarriedItem::new(kind, Default::default(), count);
        crate::scheduler::drop_carried_for(self, Vec3::from_array(pos).floor().as_ivec3(), item, Some(owner));
    }

    //退场粒子和延迟音效共用原脚本的灰色烟尘事件。
    fn dragon_poof(&mut self, pos: [f32; 3]) {
        self.events.push(SimEvent::DragonDeparture { pos: pos.into() });
    }

    //收起城门与龙王。失守时一并移除龙蛋和尚存的追兵。
    fn dismiss_dragon_guard(&mut self, guard: &mut DragonGuard, failed: bool) {
        if guard.king_hp > 0.0 { self.dragon_poof(guard.king); }
        if guard.gate_hp.is_some() {
            guard.set_gate(&mut self.terrain, false);
            self.topology.ensure_fresh(&mut self.terrain);
            guard.gate_hp = None;
            self.dragon_poof(guard.gate);
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        if failed {
            if !guard.egg_destroyed { self.dragon_poof(guard.egg); }
            self.hostiles.retain(|h| {
                if h.wave_id != guard.wave { return true; }
                self.events.push(SimEvent::DragonDeparture { pos: h.pos.into() });
                false
            });
        }
    }

    //只统计该次围攻的追兵，旧求援信与破门警报在战斗结束时一并收尾。
    pub(super) fn check_dragon_guard(&mut self, owner: u8, mut guard: DragonGuard) {
        if guard.page == Page::Fading && guard.hours_left(self) == 0.0 {
            let nest = Vec3::from_array(guard.egg) + Vec3::new(1.0, 0.0, -3.0);
            self.spawn_story_pet(owner, CritterKind::CopperWhelp, nest.to_array());
            self.dismiss_dragon_guard(&mut guard, false);
            self.town_mut(owner).story.visits.dragon_guard = None;
            return;
        }
        if !guard.fighting() { return; }
        let failed = guard.egg_destroyed || guard.king_hp <= 0.0 || guard.hours_left(self) == 0.0;
        let ended = failed || !self.hostiles.iter().any(|h| h.wave_id == guard.wave && h.hp > 0.0);
        if guard.gate_hp == Some(0.0) {
            guard.set_gate(&mut self.terrain, false);
            self.topology.ensure_fresh(&mut self.terrain);
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
            guard.gate_hp = None;
            self.town_mut(owner).story.visits.dragon_guard = Some(guard);
            self.dragon_loot(owner, guard.gate, "stonehearth:portals:valor_statue:portcullis_valor", 1);
            self.dragon_poof(guard.gate);
            if !ended {
                self.push_story_bulletin_at(owner, BulletinKind::Alert, "i18n(sim.campaigns_visitors.dead_have_broken_gates)".into(),
                    "i18n(sim.campaigns_visitors.stop_chasers_protect_dragon_king)".into(), "i18n(sim.campaigns_visitors.felix_ice_dragon)", FLOX,
                    Some(EVT_DRAGONBORN), Vec::new(), Some(guard.egg));
            }
        }
        if !ended { return; }
        for b in &mut self.bulletins {
            if b.recipient == Some(owner) && b.ref_id == Some(EVT_DRAGONBORN) {
                b.resolved = true;
            }
        }
        if failed {
            if guard.egg_destroyed {
                let ore = 2 + self.next_rand_u32() as u16 % 3;
                self.dragon_loot(owner, guard.egg, "stonehearth:resources:copper:ore", ore);
                self.dragon_poof(guard.egg);
            }
            self.dismiss_dragon_guard(&mut guard, true);
            self.dragon_page(guard, Page::Failed);
        } else {
            self.dragon_page(guard, Page::Thanks);
        }
    }
}
