mod camps;
mod incidents;
mod tentacle;
mod roots;
mod story;
mod wave;
mod wards;
mod letters;
mod summoners;
mod workshop;

use glam::Vec3;
use serde::{Deserialize, Serialize};

use crate::calendar::SIM_SECONDS_PER_HOUR as HOUR;
use crate::campaigns::{CampKind, TitanGaryStage};
use crate::resources::SimEvent;
use crate::{BulletinKind, CombatEffect, GameWorld, MonsterKind};
pub use tentacle::Tentacle;
pub use workshop::TitanWorkshop;

pub const SLAYER: &str = "stonehearth:gizmos:corrupt:titanstorm:slayer";
pub const MONUMENT: &str = "stonehearth:gizmos:corrupt:titanstorm:slayer:monument";
pub const GONG: &str = "stonehearth:corrupt:titanstorm:orc_titan_gong";
const MAX_CHARGE: f32 = 1080.0;
const CHARGE_INTERVAL: f32 = HOUR / 12.0;
const FIRE_DURATION: f32 = 4.033;

//一座城镇获赠一台装置。收起或搬迁时暂停蓄能，重新落地后延续进度。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TownTitan {
    stage: TitanGaryStage,
    next_peace: f32,
    pub workshop: TitanWorkshop,
    letters: letters::SlayerLetters,
    pub(crate) gong_page: Option<(u32, bool)>,
    next_gong_check: f32,
    gong_explained: bool,
    transforming: [Option<(u32, f32)>; 2],
    charge: f32,
    charge_timer: f32,
    pub firing: f32,
}

//同一场风暴共用泰坦、地图上的腐化实体与天气。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TitanCrisis {
    pub owner: Option<u8>,
    pub(crate) summoner_id: Option<u32>,
    pub(crate) anchor: Vec3,
    pub tentacles: Vec<Tentacle>,
    pub name: String,
    spawn_at: Option<f32>,
    next_incident: f32,
    next_portal: f32,
    first_portal: bool,
    initial_portals: u32,
    more_portals_at: f32,
    regular_portals_at: f32,
    next_bug_alert: f32,
    thieves: Vec<(u32, f32)>,
    next_root: f32,
    initial_roots: u32,
    more_roots_at: f32,
    next_root_alert: f32,
    pub(crate) roots: Vec<roots::Root>,
    bramble: Vec<(u32, f32)>,
    next_wave: f32,
    pub wave: Option<wave::StormWave>,
    cleanup_at: Option<f32>,
    previous_weather: crate::WeatherKind,
    sunny: Option<(f32, crate::WeatherKind)>,
    pub(crate) death_at: Option<f32>,
    final_position: Vec3,
}

impl TitanCrisis {
    //开场雷暴与场外本体显现之间仍有二十游戏分钟。
    pub fn arriving(&self) -> bool {
        self.spawn_at.is_some()
    }
}

impl TownTitan {
    //界面显示每五游戏分钟结算一次的百分比。
    pub fn percent(&self) -> u32 {
        (100.0 * self.charge / MAX_CHARGE).floor() as u32
    }

    //蓄满后只允许触发一次。
    pub fn ready(&self) -> bool {
        self.charge >= MAX_CHARGE && self.firing <= 0.0
    }
}

impl GameWorld {
    //开战前只有收到战锣的城镇进入待召唤阶段。
    pub fn titan_stage(&self, owner: u8) -> TitanGaryStage {
        if self.campaigns.titan.owner == Some(owner) { TitanGaryStage::Active }
        else { self.town(owner).story.titan.stage }
    }

    //拒绝背包、堆场和未竣工的家具蓝图。
    pub fn slayer_position(&self, owner: u8) -> Option<Vec3> {
        self.furniture.iter().find(|f| f.owner == owner && f.built && f.uri == SLAYER).map(|f| f.pos)
    }

    //把警报与实体位置关联，便于在战斗中定位。
    fn titan_alert(&mut self, recipient: Option<u8>, title: String, text: String, pos: Vec3) {
        self.push_bulletin(BulletinKind::Alert, title, text, None, Vec::new());
        self.bulletins[0].recipient = recipient;
        self.bulletins[0].focus_pos = Some(pos.to_array());
    }

    //召唤时已部署的装置从一半开始蓄能。
    pub(crate) fn start_titan_crisis(&mut self, owner: u8, source: Option<u32>, pos: Vec3) {
        if self.campaigns.titan.cleanup_at.is_some() { self.clear_titan_minions(); }
        let previous_weather = self.campaigns.titan.sunny.map_or(self.weather, |(_, next)| next);
        self.campaigns.titan = TitanCrisis {
            owner: Some(owner), summoner_id: source, anchor: self.player_camp(owner), previous_weather,
            ..Default::default()
        };
        self.advance_gong_letter(owner);
        self.clear_slayer_letters(owner);
        let deployed = self.slayer_position(owner).is_some();
        let device = &mut self.town_mut(owner).story.titan;
        device.charge = if deployed { MAX_CHARGE * 0.5 } else { 0.0 };
        device.charge_timer = CHARGE_INTERVAL;
        if deployed { self.slayer_charging(owner); }
        self.open_titan_quest(owner, pos);
        //天气切换后二十五分钟同时启动四条独立的事件链。
        let start = self.sim_time + HOUR * (25.0 / 60.0);
        self.campaigns.titan.next_incident = start + HOUR * (2.0 + self.next_rand_f32() / 6.0);
        self.campaigns.titan.next_portal = start + HOUR * (3.0 + self.next_rand_f32() / 12.0);
        self.campaigns.titan.initial_portals = 3 + self.next_rand_u32() % 2;
        self.campaigns.titan.more_portals_at = self.campaigns.titan.next_portal + HOUR * (12.0 + self.next_rand_f32() * 12.0);
        self.campaigns.titan.next_root = start + HOUR * 0.25;
        self.campaigns.titan.initial_roots = 6 + self.next_rand_u32() % 3;
        self.campaigns.titan.more_roots_at = self.campaigns.titan.next_root + HOUR * (4.0 + self.next_rand_f32() * 4.0);
        self.campaigns.titan.next_wave = start + HOUR * (2.5 + self.next_rand_f32() * 1.5);
        let crisis = &mut self.campaigns.titan;
        crisis.first_portal = true;
        crisis.spawn_at = Some(self.sim_time + HOUR / 3.0);
        crisis.regular_portals_at = crisis.next_portal + HOUR;
    }

    //多条危机独立推进，避免剧情邀约的每日配额中断救援或蓄能。
    pub(crate) fn step_titan_crisis(&mut self, dt: f32) {
        for i in 0..self.players.len() {
            let p = &self.players[i];
            if !p.is_camp_placed { continue; }
            let (owner, online) = (p.player_id, p.online);
            if self.town(owner).story.titan.stage == TitanGaryStage::Defeated {
                self.step_titan_replacements(owner);
                if self.sim_time >= self.town(owner).story.titan.next_peace {
                    self.town_mut(owner).story.titan.next_peace = self.sim_time + HOUR / 12.0;
                    self.grant_titan_thoughts(owner, false);
                }
            }
            if !online { continue; }
            self.step_titan_workshop(owner);
            self.step_gong_letter(owner);
            self.step_slayer_letters(owner);
        }
        let Some(owner) = self.campaigns.titan.owner else {
            self.step_titan_aftermath();
            return;
        };
        if let Some(at) = self.campaigns.titan.death_at {
            //先播六十帧受击，再播一百六十八帧死亡，最后切换晴天并播放脱离骨骼的爆散。
            if self.sim_time >= at + 168.0 / 30.0 {
                self.events.push(SimEvent::TitanDissolved { pos: self.campaigns.titan.final_position });
                self.finish_titan_crisis();
            }
            return;
        }
        if let Some(at) = self.campaigns.titan.spawn_at {
            if self.sim_time >= at { self.reveal_titan(); }
        } else if !self.hostiles.iter().any(|h| h.kind == MonsterKind::TitanGary && h.hp > 0.0) {
            self.finish_titan_crisis();
            return;
        }
        self.step_slayer(owner, dt);
        if self.campaigns.titan.arriving() { return; }
        self.step_titan_roots();
        self.step_titan_portals(owner, dt);
        self.step_storm_wave();
        if self.sim_time >= self.campaigns.titan.next_incident && self.players.iter().any(|p| p.player_id == owner && p.online)
            && self.hostiles.iter().any(|h| h.kind == MonsterKind::TitanGary && h.hp > 0.0)
        {
            self.campaigns.titan.next_incident = self.sim_time + HOUR * (3.0 + self.next_rand_f32() * 5.0);
            self.spawn_titan_incident(owner);
        }
    }

    //与原版实体组件相同，每五分钟蓄能五点，播放完发射动作后由 1% 重启。
    fn step_slayer(&mut self, owner: u8, dt: f32) {
        if self.slayer_position(owner).is_none() { return; }
        let c = &mut self.towns[owner as usize].story.titan;
        if c.firing > 0.0 {
            c.firing = (c.firing - dt).max(0.0);
            if c.firing == 0.0 {
                c.charge = MAX_CHARGE * 0.01;
                c.charge_timer = CHARGE_INTERVAL;
                self.damage_titan(100.0);
                self.slayer_fired(owner);
            }
            return;
        }
        if c.ready() { return; }
        if c.charge == 0.0 {
            c.charge = MAX_CHARGE * 0.01;
            self.slayer_charging(owner);
            return;
        }
        c.charge_timer -= dt;
        if c.charge_timer <= 0.0 {
            c.charge_timer += CHARGE_INTERVAL;
            c.charge = (c.charge + 5.0).min(MAX_CHARGE);
            if c.ready() {
                self.slayer_ready_letter(owner);
            }
        }
    }

    //只有风暴事件和装置能扣减五百点风暴生命，数值不随难度变化。
    pub(crate) fn damage_titan(&mut self, amount: f32) {
        if let Some(titan) = self.hostiles.iter_mut().find(|h| h.kind == MonsterKind::TitanGary && h.hp > 0.0) {
            titan.hp = (titan.hp - amount).max(0.0);
            if titan.hp == 0.0 {
                self.campaigns.titan.death_at = Some(self.sim_time + 60.0 / 30.0);
                self.campaigns.titan.final_position = titan.pos.into();
            }
            self.events.push(SimEvent::Combat(CombatEffect::body_impact(Vec3::from_array(titan.pos))));
        }
    }

    //让客户端按原版动作播放施法及其声音。
    fn show_titan_cast(&mut self) {
        if let Some(boss) = self.hostiles.iter_mut().find(|m| m.kind == MonsterKind::TitanGary) {
            boss.attack_anim_timer = boss.kind.attack_anim_duration();
        }
    }

    //每个城镇只能发射自己已部署并蓄满的巨弩。
    pub fn fire_titan_slayer(&mut self, owner: u8) {
        if self.campaigns.titan.owner == Some(owner) && self.town(owner).story.titan.ready()
            && self.slayer_position(owner).is_some()
            && self.hostiles.iter().any(|h| h.kind == MonsterKind::TitanGary && h.hp > 0.0)
        {
            self.town_mut(owner).story.titan.firing = FIRE_DURATION;
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        }
    }

    //解除缠绕、停止腐化浪潮，等五分钟后清理残留单位。
    fn finish_titan_crisis(&mut self) {
        self.campaigns.titan.summoner_id = None;
        for t in std::mem::take(&mut self.campaigns.titan.tentacles) {
            if let Some(id) = t.captive() { self.release_captive(id); }
        }
        self.campaigns.titan.wave = None;
        self.campaigns.titan.death_at = None;
        self.begin_titan_victory();
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //删除召唤者的城镇时撤销风暴，不把击杀奖励和召唤权限留给日后复用该席位的玩家。
    pub(crate) fn cancel_titan_crisis(&mut self, owner: u8) {
        if self.campaigns.titan.owner != Some(owner) { return; }
        for t in std::mem::take(&mut self.campaigns.titan.tentacles) {
            if let Some(id) = t.captive() { self.release_captive(id); }
        }
        self.clear_titan_minions();
        self.hostiles.retain(|m| m.kind != MonsterKind::TitanGary);
        let storm = std::mem::take(&mut self.campaigns.titan);
        self.set_weather(storm.previous_weather);
    }

    //被盗物资留在原地，避免风暴消退时物品随单位一起消失。
    fn clear_titan_minions(&mut self) {
        let mut drops = Vec::new();
        self.hostiles.retain(|h| {
            if !h.kind.is_titan_minion() { return true; }
            if let Some(kind) = h.carried_loot { drops.push((h.pos, kind, h.target_town)); }
            false
        });
        self.enemy_camps.retain(|c| {
            if c.kind != CampKind::TitanRift { return true; }
            drops.extend(c.stolen_loot.iter().map(|kind| (c.center, *kind, Some(c.owner))));
            false
        });
        for (pos, item, owner) in drops {
            crate::scheduler::drop_carried_for(self, Vec3::from_array(pos).floor().as_ivec3(), item, owner);
        }
        self.campaigns.titan.thieves.clear();
        self.clear_titan_roots();
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }
}
