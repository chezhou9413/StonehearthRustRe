use super::{GameWorld, HOUR, TitanGaryStage};
use serde::{Deserialize, Serialize};

const PLACED: u32 = 233;
const CHARGING: u32 = 234;
const READY: u32 = 235;
const FIRED: u32 = 236;

//首次落地、开始蓄能和首次命中分别触发一次来信，后续蓄满使用较短的提醒。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct SlayerLetters {
    placed: bool,
    next_check: f32,
    charging_at: Option<f32>,
    ready_once: bool,
    fired_once: bool,
    fired_at: Option<f32>,
}

impl GameWorld {
    //准备期每五个游戏分钟查看巨弩是否落地，风暴开启后撤回摆放说明。
    pub(super) fn step_slayer_letters(&mut self) {
        if self.campaigns.amberstone_progress.stage < 50 { return; }
        let t = &self.campaigns.titan.letters;
        match self.campaigns.titan_gary {
            TitanGaryStage::Defeated => {}
            TitanGaryStage::Active => {
                if t.charging_at.is_some_and(|time| self.sim_time >= time) {
                    self.campaigns.titan.letters.charging_at = None;
                    self.begin_clan_dialog(CHARGING, "51_slayer_charging_message");
                }
                if self.campaigns.titan.letters.fired_at.is_some_and(|time| self.sim_time >= time) {
                    self.campaigns.titan.letters.fired_at = None;
                    self.begin_clan_dialog(FIRED, "53_slayer_fired_dialog");
                }
            }
            _ if !t.placed && self.sim_time >= t.next_check => {
                self.campaigns.titan.letters.next_check = self.sim_time + HOUR / 12.0;
                if self.slayer_position().is_some() {
                    self.campaigns.titan.letters.placed = true;
                    self.begin_clan_dialog(PLACED, "56_display_titan_arbalest_instructions");
                }
            }
            _ => {}
        }
    }

    //充能开始七十分钟后提醒，首次射击半小时后说明再次充能。
    pub(super) fn slayer_charging(&mut self) {
        self.campaigns.titan.letters.charging_at = Some(self.sim_time + HOUR * 70.0 / 60.0);
    }

    //首次就绪与再次就绪使用不同的原版节点。
    pub(super) fn slayer_ready_letter(&mut self) {
        let t = &mut self.campaigns.titan.letters;
        let name = if t.ready_once { "52_slayer_ready_again_dialog" } else { "52_slayer_ready_dialog" };
        t.ready_once = true;
        self.dismiss_clan_dialog(CHARGING);
        self.begin_clan_dialog(READY, name);
    }

    //发射时撤下已过时的就绪提醒。
    pub(super) fn slayer_fired(&mut self) {
        self.dismiss_clan_dialog(READY);
        let t = &mut self.campaigns.titan.letters;
        if !t.fired_once {
            t.fired_once = true;
            t.fired_at = Some(self.sim_time + 0.5 * HOUR);
        }
    }

    //风暴结束后不再补发尚未送达的提示。
    pub(super) fn clear_slayer_letters(&mut self) {
        for event in [PLACED, CHARGING, READY, FIRED] { self.dismiss_clan_dialog(event); }
        self.campaigns.titan.letters = SlayerLetters::default();
    }
}
