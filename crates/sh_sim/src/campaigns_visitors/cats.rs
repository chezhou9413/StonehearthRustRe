use sh_assets::i18n::{self as lang, ExpectText as _};
use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};

use super::Visits;
use crate::combat::defense::Response;
use crate::pathfinder::find_path_to_any;
use crate::scheduler::adjacent_preferred_cells;
use crate::world_gameplay::step_along_voxel_path;
use crate::{BulletinKind, CritterKind, GameWorld, MonsterKind};

mod guardian;

//猫只在来访期间占用场景位置。离开目标与最晚离开时间随存档保留。
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub(super) struct Cat {
    id: u32,
    until: f32,
    leaving: Option<IVec3>,
    guardian: Option<Guardian>,
}

//杰克只变身一次，守护期间用独立的生命和抓击计时。
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Guardian {
    hp: f32,
    max_hp: f32,
    motion: crate::AnimState,
    next_thought: f32,
    attack_end: f32,
    next_attack: f32,
    strike: Option<Swipe>,
    target: Option<u32>,
    destination: Option<Vec3>,
}

//抓击在接触前可以被目标格挡，换目标和收势不改变已经挥出的爪击。
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Swipe {
    victim: u32,
    at: f32,
    power: f32,
    defense: Response,
}

impl Visits {
    //同名来客按实体编号区分所属城镇。
    pub fn has_cat(&self, id: u32) -> bool {
        self.cats.iter().flatten().any(|c| c.id == id)
    }

    //选中来客时显示剩余交谈次数或守护情况。
    pub fn cat_status(&self, id: u32) -> Option<String> {
        let cat = self.cats.iter().flatten().find(|c| c.id == id)?;
        Some(if cat.leaving.is_some() { lang::tr("sim.campaigns_visitors.he_s_leaving_town").into() }
            else if let Some(g) = cat.guardian { lang::trf("sim.campaigns_visitors.protect_town_life", &[format_args!("{:.0}", g.hp.max(0.0)), format_args!("{:.0}", g.max_hp)]) }
            else if self.cats[1].is_some_and(|k| k.id == id) { lang::trf("sim.campaigns_visitors.looking_chat_partner_i_still", &[format_args!("{}", self.koda_chats)]) }
            else { lang::tr("sim.campaigns_visitors.wait_near_town").into() })
    }

    //表现层按同一个变身状态选取模型、动作和光环。
    pub fn guarding_cat(&self) -> Option<u32> {
        self.cats[0].filter(|c| c.guardian.is_some()).map(|c| c.id)
    }

    //守护形态结束或开始离场后不再吸引攻击。
    pub(crate) fn guardian_target(&self) -> Option<u32> {
        let cat = self.cats[0]?;
        (cat.leaving.is_none() && cat.guardian?.hp > 0.0).then_some(cat.id)
    }

    //命中前已核验守护形态和实体编号，扣除实际穿透护甲的伤害。
    pub(crate) fn hurt_guardian(&mut self, damage: f32) {
        let guardian = self.cats[0].as_mut().and_then(|c| c.guardian.as_mut()).expect_text("sim.campaigns_visitors.jack_protective_form");
        guardian.hp = (guardian.hp - damage).max(0.0);
    }

    //抓击命中后让原动作继续播放至收势。
    pub fn cat_attack(&self, now: f32) -> Option<crate::AnimState> {
        let cat = self.cats[0]?;
        let g = cat.guardian?;
        (cat.leaving.is_none() && g.hp > 0.0 && g.attack_end > now).then_some(g.motion)
    }
}

//脚底坐标按水平取整、竖直就近取层，避免跨台阶时落进实心方块。
fn standing_cell(pos: Vec3) -> IVec3 {
    IVec3::new(pos.x.floor() as i32, pos.y.round() as i32, pos.z.floor() as i32)
}

impl GameWorld {
    //受击与外观共用变身实体的战斗定义。
    pub fn guardian_form(&self) -> &sh_assets::vanilla::MonsterTuningDef {
        MonsterKind::Jacko.tuning(self.resources.vanilla.as_ref().expect_text("sim.campaigns_visitors.guardian_animals_need_original_data"))
            .expect_text("sim.campaigns_visitors.core_package_lacks_jack_s")
    }

    //按两种来客的独立上限与期限登记，不占用居民的宠物名额。
    pub(super) fn visit_cat(&mut self, owner: u8, index: usize, now: f32) {
        let rules = self.resources.vanilla.as_ref().expect_text("sim.campaigns_visitors.visitor_cat_needs_definition_battle").visits.cats;
        let [min, max] = rules.spawn_range;
        let radius = f32::from(min) + self.next_rand_f32() * f32::from(max - min);
        let Some(pos) = self.origin_reachable_by(owner, radius) else { return };
        let (kind, days, note) = if index == 0 {
            (CritterKind::Jacko, rules.jacko_days, "i18n(sim.campaigns_visitors.when_s_battle_town_ll)")
        } else {
            self.town_mut(owner).story.visits.koda_chats = self.citizens.iter().filter(|c| c.owner == owner)
                .take(rules.koda_conversations).count();
            (CritterKind::Koda, rules.koda_days, "i18n(sim.campaigns_visitors.he_ll_talk_hearthlings_he)")
        };
        let id = self.spawn_story_pet(owner, kind, pos);
        self.town_mut(owner).story.visits.cat_seen[index] = true;
        self.town_mut(owner).story.visits.cats[index] = Some(Cat { id, until: now + f32::from(days) * 24.0, leaving: None, guardian: None });
        self.push_story_bulletin_at(owner, BulletinKind::Info, lang::message("sim.campaigns_visitors.visit_camp", &[format_args!("{}", kind.label())]),
            lang::message("sim.campaigns_visitors.ll_stop_most_days", &[format_args!("{days}"), format_args!("{note}")]), "i18n(sim.campaigns_visitors.camp_hearthlings)", "", None, Vec::new(), Some(pos));
    }

    //战斗结束或交谈次数用完时走向城外，四小时内走不到才直接离开。
    pub(super) fn step_visiting_cats(&mut self, owner: u8, now: f32, dt: f32) {
        for index in 0..2 {
            let Some(mut cat) = self.town(owner).story.visits.cats[index] else { continue };
            let Some(wi) = self.wild_critters.iter().position(|w| w.id == cat.id) else {
                self.town_mut(owner).story.visits.cats[index] = None;
                if index == 1 { self.town_mut(owner).story.visits.koda_chats = 0; }
                continue;
            };
            let at = standing_cell(Vec3::from_array(self.wild_critters[wi].pos));
            let dead = cat.guardian.is_some_and(|g| g.hp <= 0.0);
            if dead || cat.leaving.is_some_and(|dest| dest == at || now >= cat.until) {
                self.wild_critters.swap_remove(wi);
                self.town_mut(owner).story.visits.cats[index] = None;
                if index == 1 { self.town_mut(owner).story.visits.koda_chats = 0; }
                continue;
            }
            //出爪前先推进上一段动作，起手当步保留第零帧。
            if index == 0 { self.wild_critters[wi].anim_time += dt; }
            if let Some(goal) = cat.leaving {
                if self.wild_critters[wi].path.is_empty() && goal.x >= 0 {
                    let (next_goal, path) = crate::traveler::departure::reroute(self, at, goal);
                    cat.leaving = Some(next_goal);
                    self.wild_critters[wi].path = path.into();
                }
            } else {
                let finished = now >= cat.until || if index == 1 {
                    if self.town(owner).story.visits.koda_chats > 0 { self.step_koda_chat(owner, wi, dt); }
                    self.town(owner).story.visits.koda_chats == 0
                } else if let Some(g) = &mut cat.guardian {
                    if self.town(owner).in_combat() {
                        self.protect_with_jacko(owner, g, wi, now, dt);
                        false
                    } else { true }
                } else {
                    self.wait_with_jacko(owner, wi, dt);
                    false
                };
                if finished {
                    let (goal, path) = crate::traveler::departure::route(self, at);
                    let w = &mut self.wild_critters[wi];
                    w.pet = None;
                    w.path = path.into();
                    cat.until = now + 4.0;
                    cat.leaving = Some(goal);
                }
            }
            let speed = if cat.guardian.is_some() { self.guardian_form().speed * crate::animal_work::SPEED_UNIT } else { 3.0 };
            let w = &mut self.wild_critters[wi];
            w.moving = !w.path.is_empty() && step_along_voxel_path(&self.terrain, &mut w.pos, &mut w.yaw, &mut w.path, speed, dt);
            self.town_mut(owner).story.visits.cats[index] = Some(cat);
        }
    }

    //变身前在营地周围等候，交战事件到达后再前往遇袭地点。
    fn wait_with_jacko(&mut self, owner: u8, wi: usize, dt: f32) {
        let home = self.player_camp(owner);
        let w = &mut self.wild_critters[wi];
        let p = Vec3::from_array(w.pos);
        w.idle_timer -= dt;
        if p.distance_squared(home) > 36.0 && w.path.is_empty() && w.idle_timer <= 0.0 {
            let cells = adjacent_preferred_cells(&self.terrain, standing_cell(home));
            if let Some(path) = find_path_to_any(&self.terrain, standing_cell(p), &cells) { w.path = path.into(); }
            w.idle_timer = 4.0;
        }
    }
}
