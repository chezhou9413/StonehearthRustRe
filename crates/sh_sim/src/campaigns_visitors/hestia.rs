use sh_assets::i18n::{self as lang, ExpectText as _};
use std::collections::VecDeque;

use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};
use sh_assets::i18n::{resolve_text, t};
use sh_assets::vanilla::goblin_tribute::Exit;
use sh_assets::vanilla::hestia::{Rules, Traveler};

use super::{BulletinKind, CitizenRace, GameWorld, SimEvent, VisitorPose};
use crate::campaigns_step::EVT_HESTIA;
use crate::pathfinder::find_path;
use crate::world_gameplay::step_along_voxel_path;
use crate::CombatEffect;

mod conversation;
use conversation::Social;

//来客沿各自的路径行动，交谈后能把话题留给当地居民。
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Guest {
    id: u32,
    pos: [f32; 3],
    yaw: f32,
    path: VecDeque<IVec3>,
    time: f32,
    gesturing: bool,
    social: Social,
}

//四棵对话树按剧情排列，逗留时没有待回复的公告。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
enum Chapter { Greeting, Gift, Farewell, Leave, Staying }

//来访时钟与当前对话节点都随本城存档，读档不重复赠礼。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct HestiaVisit {
    trio: [Guest; 3],
    chapter: Chapter,
    node: String,
    speaker: usize,
    started: f32,
    pub(super) bulletin: u32,
}

impl HestiaVisit {
    //按实体定义返回骨架模型与缩放，不把来客加入可派工居民。
    pub(super) fn actors<'a>(&'a self, rules: &'a Rules) -> impl Iterator<Item = (u32, VisitorPose<'a>)> {
        self.trio.iter().zip(&rules.friends).map(|(g, def)| (g.id, VisitorPose {
            qb: &def.model, position: g.pos, scale: def.scale, yaw: Some(g.yaw), outfit: None,
            moving: !g.path.is_empty(), gesturing: g.gesturing, action: None, celebration: None, time: g.time,
        }))
    }

    //欢迎阶段使用呼吸和手势的抽取区间，解除问候行为后允许自由交谈。
    fn advance(&mut self, world: &mut GameWorld, owner: u8, rules: &Rules, dt: f32, age: f32) {
        let home = world.player_camp(owner);
        let greeting = self.chapter == Chapter::Greeting && age < rules.greetings;
        for (guest, def) in self.trio.iter_mut().zip(&rules.friends) {
            guest.time += dt;
            guest.social.pulse(world, def, rules, age);
            if !guest.path.is_empty() {
                step_along_voxel_path(&world.terrain, &mut guest.pos, &mut guest.yaw, &mut guest.path,
                    def.speed * crate::animal_work::SPEED_UNIT, dt);
                if guest.path.is_empty() { guest.time = 0.0; }
                continue;
            }
            if !greeting && guest.visit_residents(world, owner, def, rules, dt) { continue; }
            let look = home - Vec3::from_array(guest.pos);
            guest.yaw = look.x.atan2(look.z);
            if guest.time >= def.gestures[usize::from(guest.gesturing)] {
                guest.time = 0.0;
                guest.gesturing = greeting && world.next_rand_u32() % 100 >= 79;
            }
        }
        if self.bulletin != 0 && let Some(b) = world.bulletins.iter_mut().find(|b| b.id == self.bulletin && !b.resolved) {
            b.focus_pos = Some(self.trio[self.speaker].pos);
        }
    }

    //页内选项和出口由同一份有序定义提供，跨页保留对话窗口和发言人定位。
    fn say(&mut self, world: &mut GameWorld, owner: u8, rules: &Rules, chapter: Chapter, node: Option<&str>) {
        self.chapter = chapter;
        let tree = &rules.dialogs[chapter as usize];
        self.node = node.unwrap_or(&tree.start_node).to_owned();
        let page = &tree.nodes[&self.node].bulletin;
        let portrait = page.portrait.trim_start_matches('/');
        self.speaker = rules.speakers[&page.portrait];
        let speaker = &mut self.trio[self.speaker];
        if speaker.path.is_empty() {
            speaker.gesturing = true;
            speaker.time = 0.0;
        }
        let previous = self.bulletin;
        let message = &page.message[world.loot_count([0, page.message.len() as u32 - 1]) as usize];
        let choices = page.choices.keys().map(|s| t(&s.replace(':', "."))).collect();
        self.bulletin = world.push_story_bulletin_at(owner, BulletinKind::Quest, resolve_text(&page.title),
            resolve_text(message), &resolve_text(&page.dialog_title), portrait, Some(EVT_HESTIA), choices, Some(speaker.pos));
        if previous != 0 && let Some(b) = world.bulletins.iter_mut().find(|b| b.id == self.bulletin) {
            b.continued_from = Some(previous);
        }
    }
}

impl GameWorld {
    //从城外同一片可达地面出发，三人各自走到目标附近的停步范围。
    pub(super) fn start_hestia(&mut self, owner: u8, now: f32) -> bool {
        let data = self.resources.vanilla.clone().expect_text("sim.campaigns_visitors.travelers_need_visit_definition");
        let rules = &data.hestia;
        let Some(rally) = self.outside_town(owner, rules.distance, rules.radius, |world, p, area| {
            rules.friends.iter().all(|d| {
                let q = p + d.offset;
                world.camp_ground(q.x, q.z, q.y, |r| r == area).is_some()
            })
        }) else { return false; };
        let Some((home, arrival, region)) = self.arrival_ground(owner) else { return false };
        let goal = Vec3::from_array(arrival).floor().as_ivec3();
        let mut guest = |def: &Traveler| -> Option<Guest> {
            let p = rally + def.offset;
            let (pos, _) = self.camp_ground(p.x, p.z, p.y, |r| r == region)?;
            let start = Vec3::from_array(pos).floor().as_ivec3();
            let destination = home + def.destination.as_vec3();
            let path = find_path(&self.terrain, start, goal)?.into_iter().take_while(|p| {
                (p.as_vec3() - destination).with_y(0.0).length_squared() > rules.stop * rules.stop
            }).collect();
            let look = destination - Vec3::from_array(pos);
            Some(Guest { id: self.alloc_entity_id(), pos, path, yaw: look.x.atan2(look.z), time: 0.0, gesturing: false,
                social: Social::new(self, def, rules) })
        };
        let [a, b, c] = &rules.friends;
        let (Some(a), Some(b), Some(c)) = (guest(a), guest(b), guest(c)) else { return false; };
        let mut visit = HestiaVisit {
            trio: [a, b, c], chapter: Chapter::Greeting, node: String::new(), speaker: 0, started: now, bulletin: 0,
        };
        visit.say(self, owner, rules, Chapter::Greeting, None);
        self.town_mut(owner).story.visits.hestia = Some(visit);
        self.town_mut(owner).story.visits.next_hestia = f32::MAX;
        true
    }

    //告别需已收到礼物。来访时间到期后关闭本城尚未读完的对话。
    pub(super) fn step_hestia(&mut self, owner: u8, dt: f32, now: f32) {
        let Some(mut visit) = self.town_mut(owner).story.visits.hestia.take() else { return };
        let data = self.resources.vanilla.clone().expect_text("sim.campaigns_visitors.travelers_need_visit_definition");
        let rules = &data.hestia;
        let age = now - visit.started;
        if age >= rules.duration {
            if let Some(b) = self.bulletins.iter_mut().find(|b| b.id == visit.bulletin) { b.resolved = true; }
            return;
        }
        visit.advance(self, owner, rules, dt, age);
        if age >= rules.farewell && visit.chapter == Chapter::Staying {
            visit.say(self, owner, rules, Chapter::Farewell, None);
        }
        self.town_mut(owner).story.visits.hestia = Some(visit);
    }

    //拒访直接结束，接受后按对话出口发放一次赠礼或为所有城镇恢复生命。
    pub(crate) fn resolve_hestia_visit(&mut self, owner: u8, choice: u8) -> bool {
        let Some(mut visit) = self.town_mut(owner).story.visits.hestia.take() else { return true };
        let data = self.resources.vanilla.clone().expect_text("sim.campaigns_visitors.travelers_need_visit_definition");
        let rules = &data.hestia;
        let Some(reply) = rules.dialogs.get(visit.chapter as usize)
            .and_then(|tree| tree.nodes[&visit.node].bulletin.choices.values().nth(choice as usize)) else {
            self.town_mut(owner).story.visits.hestia = Some(visit);
            return false;
        };
        if let Some(node) = &reply.next_node {
            visit.say(self, owner, rules, visit.chapter, Some(node));
        } else {
            match reply.out_edge.expect_text("sim.campaigns_visitors.visited_dialogue_exit_verified") {
                Exit::DestroySubtree | Exit::DestroyGenerator => return true,
                Exit::ScriptUninjectAiTrio => {
                    let pos = Vec3::from_array(visit.trio[1].pos).floor().as_ivec3() + rules.gift_offset;
                    let gift = crate::storage::CarriedItem::new(rules.gift, Default::default(), 1);
                    crate::scheduler::drop_carried_for(self, pos, gift, Some(owner));
                    visit.say(self, owner, rules, Chapter::Gift, None);
                }
                Exit::DoNothing | Exit::HealTown => {
                    if matches!(reply.out_edge, Some(Exit::HealTown)) {
                        for c in &mut self.citizens {
                            if c.race != CitizenRace::Construct && c.guts >= self.resources.max_guts() && !c.is_incapacitated() {
                                c.hp = c.max_hp;
                                self.events.push(SimEvent::Combat(CombatEffect::Heal { pos: c.pos }));
                            }
                        }
                    }
                    visit.bulletin = 0;
                    visit.chapter = Chapter::Staying;
                }
                Exit::DialogEnds => visit.say(self, owner, rules, Chapter::Leave, None),
                _ => unreachable!("{}", lang::tr("sim.campaigns_visitors.only_hestia_s_exit_allowed")),
            }
        }
        self.town_mut(owner).story.visits.hestia = Some(visit);
        true
    }
}
