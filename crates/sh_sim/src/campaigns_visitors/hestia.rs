use std::collections::VecDeque;

use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};

use super::{BulletinKind, CitizenRace, GameWorld, SimEvent, VisitorPose};
use crate::campaigns_step::EVT_HESTIA;
use crate::pathfinder::find_path;
use crate::world_gameplay::step_along_voxel_path;
use crate::CombatEffect;

const MODELS: [(&str, f32); 3] = [
    ("stonehearth/entities/npc/hestia/hestia_dylan.qb", 0.08),
    ("stonehearth/entities/npc/hestia/hestia_emma.qb", 0.085),
    ("stonehearth/entities/npc/hestia/hestia_lily.qb", 0.065),
];
const SPEAKERS: [(&str, &str); 3] = [
    ("迪伦", "stonehearth/data/gm/campaigns/hestia/arcs/trigger/hestia/encounters/portraits/hestia_dylan.png"),
    ("艾玛", "stonehearth/data/gm/campaigns/hestia/arcs/trigger/hestia/encounters/portraits/hestia_emma.png"),
    ("莉莉", "stonehearth/data/gm/campaigns/hestia/arcs/trigger/hestia/encounters/portraits/hestia_lily.png"),
];

//三名来客分别沿地面行走，谈话、呼吸与抵达时间彼此独立。
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Guest {
    pos: [f32; 3],
    yaw: f32,
    path: VecDeque<IVec3>,
    time: f32,
    gesturing: bool,
}

//与原版四棵对话树的分支和出口对应。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
enum Node {
    Arrival, Rejected, Introduce, MetBefore, Impatient, Permission, Lily, Dylan, Emma,
    Journey, Light, Support, Present, Rest, Heal, Staying, Farewell, Leave,
}

//停留期限从来客出现时起算，读档后沿用当前公告和路径。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct HestiaVisit {
    trio: [Guest; 3],
    node: Node,
    started: f32,
    pub(super) bulletin: u32,
}

impl HestiaVisit {
    //客户端只读取渲染需要的数据。
    pub(super) fn actors(&self) -> impl Iterator<Item = VisitorPose> + '_ {
        self.trio.iter().zip(MODELS).map(|(g, (qb, scale))| VisitorPose {
            qb, position: g.pos, scale, yaw: Some(g.yaw), moving: !g.path.is_empty(),
            gesturing: g.gesturing, time: g.time,
        })
    }

    //沿三人各自的来路接近营地，站定后按原版动作权重交替播放手势与呼吸。
    fn advance(&mut self, world: &mut GameWorld, dt: f32) {
        for guest in &mut self.trio {
            guest.time += dt;
            if !guest.path.is_empty() {
                step_along_voxel_path(&world.terrain, &mut guest.pos, &mut guest.yaw, &mut guest.path, 4.8, dt);
                if guest.path.is_empty() { guest.time = 0.0; }
            } else {
                let look = world.camp_center - Vec3::from_array(guest.pos);
                guest.yaw = look.x.atan2(look.z);
                if guest.time >= if guest.gesturing { 5.0 } else { 2.0 } {
                    guest.time = 0.0;
                    guest.gesturing = world.next_rand_u32() % 100 >= 79;
                }
            }
        }
        if let Some(b) = world.bulletins.iter_mut().find(|b| b.id == self.bulletin && !b.resolved) {
            b.focus_pos = Some(self.trio[self.node.line().0].pos);
        }
    }

    //推进一条对话，并将公告定位到发言者本人。
    fn say(&mut self, world: &mut GameWorld, node: Node) {
        self.node = node;
        if node == Node::Staying { return; }
        let (index, text, answers) = node.line();
        let (name, portrait) = SPEAKERS[index];
        let speaker = &mut self.trio[index];
        if speaker.path.is_empty() {
            speaker.gesturing = true;
            speaker.time = 0.0;
        }
        let title = if matches!(node, Node::Farewell | Node::Leave) { "旅人辞行" } else { "赫斯提亚的三位旅人" };
        self.bulletin = world.push_story_bulletin_at(BulletinKind::Quest, title.into(), text.into(),
            name, portrait, Some(EVT_HESTIA), answers.iter().map(|s| s.to_string()).collect(), Some(speaker.pos));
    }
}

impl Node {
    //中文对白保留人物身份、礼物与请求的次序。
    fn line(self) -> (usize, &'static str, &'static [&'static str]) {
        use Node::*;
        match self {
            Arrival => (1, "我们远道而来，愿意让我们进城拜访吗？", &["欢迎和平的旅人", "请勿入城"]),
            Rejected => (0, "我们尊重你们的决定。愿旅途有缘让我们重逢。", &["一路平安"]),
            Introduce => (1, "我们是赫斯提亚王室的子女，正结伴远行。请容我们各自介绍一番。", &["你们是谁？", "我们见过，跳过介绍"]),
            MetBefore => (1, "又见面了！请收下这份来自故乡的礼物。", &["谢谢你们"]),
            Impatient => (2, "让我先来！我有好多事想问你们。", &["听听她怎么说"]),
            Permission => (1, "莉莉，先跟大家打声招呼吧。", &["请讲"]),
            Lily => (2, "我是小公主莉莉，会给受伤的朋友疗伤。", &["很高兴认识你，莉莉"]),
            Dylan => (0, "我是迪伦王子，负责守护这一路上的伙伴。", &["你好，迪伦"]),
            Emma => (1, "我是长女艾玛，代表赫斯提亚向大家问好。", &["你好，艾玛", "欢迎各位来访"]),
            Journey => (1, "一路上我们遇见许多遭受苦难的村落，决定尽力相助。", &["继续听"]),
            Light => (2, "有人需要光，有人只需要一双愿意拉他们一把的手。", &["光？", "拉一把？"]),
            Support => (0, "莉莉总是急着帮忙。我们还为你们准备了一份礼物。", &["真的？", "她很热心"]),
            Present => (1, "请让赫斯提亚的光留在这里，陪伴守护城镇的人。", &["收下礼物"]),
            Rest => (1, "礼物已留在这里。我们可以在城镇小住，和居民聊聊吗？", &["请留下歇脚", "能请莉莉治疗伤员吗？"]),
            Heal => (2, "当然！我会走遍各座城镇，照料还能行动的伤员。", &["谢谢莉莉"]),
            Farewell => (2, "我们很快就要继续赶路了。谢谢你们的款待！", &["祝你们好运"]),
            Leave => (1, "愿大家平安。我们该出发了。", &["一路平安"]),
            Staying => (1, "", &[]),
        }
    }
}

impl GameWorld {
    //在离城约三十至四十格处出现，各自走到城外二十格附近。
    pub(super) fn start_hestia(&mut self, now: f32) -> bool {
        let Some(rally) = self.origin_reachable_by(32.0, |c| c.owner == 0) else { return false };
        let dir = (Vec3::from_array(rally) - self.camp_center).with_y(0.0).normalize_or_zero();
        let target = self.camp_center + dir * 19.0;
        let guest = |offset: f32| -> Option<Guest> {
            let pos = self.formation_ground(rally, offset, 0.0)?;
            let start = Vec3::from_array(pos).floor().as_ivec3();
            let region = self.topology.region_of(start);
            let destination = self.encounter_ground((target.x + offset).floor() as i32, target.z.floor() as i32)
                .filter(|(_, r)| *r == region).map(|(p, _)| p)
                .or_else(|| self.citizens.iter().find(|c| c.owner == 0 && self.topology.region_of(c.cell_pos()) == region)
                    .map(|c| c.pos.to_array()))?;
            let path = find_path(&self.terrain, start, Vec3::from_array(destination).floor().as_ivec3())?
                .into_iter().take_while(|p| (p.as_vec3() - self.camp_center).with_y(0.0).length() > 19.0).collect();
            Some(Guest { pos, path, yaw: (-dir.x).atan2(-dir.z), time: 0.0, gesturing: false })
        };
        let (Some(a), Some(b), Some(c)) = (guest(-3.0), guest(0.0), guest(3.0)) else { return false };
        let mut visit = HestiaVisit { trio: [a, b, c], node: Node::Arrival, started: now, bulletin: 0 };
        visit.say(self, Node::Arrival);
        self.campaigns.visits.hestia = Some(visit);
        self.campaigns.visits.next_hestia = f32::MAX;
        true
    }

    //来访后第四十二小时告别，第四十七小时强制结束未读对话。
    pub(super) fn step_hestia(&mut self, dt: f32, now: f32) {
        let Some(mut visit) = self.campaigns.visits.hestia.take() else { return };
        let age = now - visit.started;
        if age >= 47.0 {
            if let Some(b) = self.bulletins.iter_mut().find(|b| b.id == visit.bulletin) {
                b.resolved = true;
            }
            self.push_bulletin(BulletinKind::Info, "赫斯提亚的旅人们已告别".into(),
                "迪伦、艾玛和莉莉重新踏上旅途。".into(), None, Vec::new());
            return;
        }
        visit.advance(self, dt);
        if age >= 42.0 && visit.node == Node::Staying { visit.say(self, Node::Farewell); }
        self.campaigns.visits.hestia = Some(visit);
    }

    //介绍可跳过，赠礼只发放一次。治疗按原版检查所有城镇居民的毅力。
    pub(crate) fn resolve_hestia_visit(&mut self, choice: u8) -> bool {
        use Node::*;
        let Some(mut visit) = self.campaigns.visits.hestia.take() else { return true };
        let next = match visit.node {
            Arrival => if choice == 0 { Introduce } else { Rejected },
            Introduce => if choice == 0 { Impatient } else { MetBefore },
            Impatient => Permission, Permission => Lily, Lily => Dylan, Dylan => Emma,
            Emma => Journey, Journey => Light, Light => Support, Support => Present,
            MetBefore | Present => {
                if let Some(id) = self.resources.find("stonehearth:weapons:maul_lantern") {
                    let pos = Vec3::from_array(visit.trio[1].pos).floor().as_ivec3();
                    crate::scheduler::spawn_drops_around(self, pos, id, 1);
                } else {
                    log::warn!("物品目录缺少赫斯提亚的礼物 stonehearth:weapons:maul_lantern");
                }
                Rest
            }
            Rest => if choice == 0 { Staying } else { Heal },
            Heal => {
                for c in &mut self.citizens {
                    if c.race != CitizenRace::Construct && c.guts >= self.resources.max_guts() && !c.is_incapacitated() {
                        c.hp = c.max_hp;
                        self.events.push(SimEvent::Combat(CombatEffect::Heal { pos: c.pos }));
                    }
                }
                Staying
            }
            Staying => Staying,
            Farewell => Leave,
            Rejected | Leave => return true,
        };
        visit.say(self, next);
        self.campaigns.visits.hestia = Some(visit);
        true
    }
}
