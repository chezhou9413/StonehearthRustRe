use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Definition, Dialog, LootTable, Outpost, Result, TableReader, dialog, invalid, parse_duration_hours};
use crate::vanilla::{GmCampaignDef, raids::duration};

//遗言与旅人预警都是直线对话，读包时按原版选项实际指向排列。
#[derive(Clone, Debug, Deserialize)]
pub struct Speech {
    pub title: String,
    pub dialog_title: String,
    pub portrait: String,
    pub message: String,
    #[serde(skip)]
    pub choice: String,
}

//前锋生成、返程赠礼和奥戈来袭分别计时，战役与袭扰定义一同参与联机校验。
#[derive(Clone, Debug, Serialize)]
pub struct Aftermath {
    pub invasion: super::Invasion,
    pub warning_hours: f32,
    pub camp_hours: f32,
    pub camp_count: u8,
    pub interval: [f32; 2],
    pub wake_hours: f32,
    pub return_hours: f32,
    pub outpost: Outpost,
    pub hints: Vec<Dialog>,
    pub escape: Dialog,
    pub finish: Dialog,
    pub gift: LootTable,
    pub envoy_delay: [f32; 2],
    pub attack_hours: f32,
    pub help_time: [f32; 2],
    pub envoy: Dialog,
    pub help: Dialog,
    pub attack: Dialog,
    pub recipe: String,
    #[serde(skip)]
    pub recipe_title: String,
    #[serde(skip)]
    pub death: Vec<Speech>,
    #[serde(skip)]
    pub warning: Vec<Speech>,
}

//遇到分支、空节点或循环时直接指出所对应的战役页面。
fn speeches(scene: &Value, key: &str) -> Result<Vec<Speech>> {
    let tree = &scene["dialog_tree_info"];
    let nodes = tree["nodes"].as_object().ok_or_else(|| invalid(key))?;
    let mut page = tree["start_node"].as_str().ok_or_else(|| invalid(key))?;
    let mut lines = Vec::new();
    loop {
        let problem = || invalid(&format!("{key}.{page}"));
        let raw = &nodes.get(page).ok_or_else(problem)?["bulletin"];
        let options = raw["choices"].as_object().filter(|o| o.len() == 1).ok_or_else(problem)?;
        let (choice, next) = options.iter().next().unwrap();
        let mut line: Speech = serde_json::from_value(raw.clone()).map_err(|_| problem())?;
        line.choice = choice.replace(':', ".");
        lines.push(line);
        if next.as_object().is_some_and(|m| m.is_empty()) { return Ok(lines); }
        if lines.len() >= nodes.len() { return Err(problem()); }
        page = next["next_node"].as_str().ok_or_else(problem)?;
    }
}

impl Aftermath {
    //按入口绑定原版节点，分支对白可以同时指向事件和下一页。
    pub(super) fn load(reader: &TableReader<'_>, gm: &super::MonstersAndGmCatalog,
        campaign: &GmCampaignDef, def: &Definition, death: &Value) -> Result<Self> {
        let find = |key: &str| campaign.arcs.iter().find(|a| a.key == key).ok_or_else(|| invalid(key));
        let arc = find(&def.scouts)?;
        let climax = find(&def.invasion)?;
        let scene = |edge: &str| arc.encounters.iter().find(|e| e.in_edge == edge)
            .map(|e| &e.raw).ok_or_else(|| invalid(edge));
        let ogo = |edge: &str| climax.encounters.iter().find(|e| e.in_edge == edge)
            .map(|e| &e.raw).ok_or_else(|| invalid(edge));
        let wait = |edge: &str| scene(edge)?["wait_info"]["duration"].as_str()
            .and_then(parse_duration_hours).filter(|h| *h > 0.0).ok_or_else(|| invalid(edge));
        let generator = &scene("create_camps")?["generator_info"];
        let hints = arc.encounters.iter().filter(|e| e.in_edge == "unique_defeat_hint")
            .map(|e| dialog(&e.raw, &e.key)).collect::<Result<Vec<_>>>()?;
        if hints.is_empty() { return Err(invalid("unique_defeat_hint")); }
        let info = &scene("create_scout_camp")?["create_camp_info"];
        let mission = &scene("create_wolf_riders")?["create_mission_info"]["mission"];
        let time = ogo("wait_for_help")?["wait_for_time_of_day_info"]["time"].as_str()
            .ok_or_else(|| invalid("wait_for_help"))?;
        let (hour, extra) = time.split_once('+').ok_or_else(|| invalid(time))?;
        let (h, m) = hour.split_once(':').ok_or_else(|| invalid(time))?;
        let clock = |s: &str, limit: u8| s.parse::<u8>().ok().filter(|n| *n < limit)
            .map(f32::from).ok_or_else(|| invalid(time));
        let unlock = &ogo("unlock_windchimes")?["unlock_recipe_info"];
        Ok(Self {
            invasion: super::Invasion::load(reader, &def.expedition, ogo)?,
            interval: duration(&generator["delay"], 1.0)?,
            camp_count: generator["max_spawns"].as_u64().and_then(|n| u8::try_from(n).ok())
                .filter(|n| *n > 0).ok_or_else(|| invalid("create_camps.max_spawns"))?,
            wake_hours: wait("wait_for_wakeup")?, return_hours: wait("wait_to_return")?,
            outpost: Outpost::load(reader, gm, info, mission)?, hints,
            escape: dialog(scene("wolves_escaping_dialog")?, "wolves_escaping_dialog")?,
            finish: dialog(scene("temp_finish_message")?, "temp_finish_message")?,
            gift: reader.read("forward_scouts.reward_loot", &scene("reward_loot")?["donation_info"]["loot_table"])?,
            envoy_delay: duration(&ogo("start")?["wait_info"]["duration"], 1.0)?,
            attack_hours: ogo("wait_to_attack")?["wait_info"]["duration"].as_str()
                .and_then(parse_duration_hours).ok_or_else(|| invalid("wait_to_attack"))?,
            help_time: [clock(h, 24)? + clock(m, 60)? / 60.0, parse_duration_hours(extra).ok_or_else(|| invalid(time))?],
            envoy: dialog(ogo("ogos_bannerman")?, "ogos_bannerman")?,
            help: dialog(ogo("erdenes_help")?, "erdenes_help")?,
            attack: dialog(ogo("ogo_attacks_dialog")?, "ogo_attacks_dialog")?,
            recipe: crate::vanilla::recipes::recipe_grant(unlock, "unlock_windchimes")?,
            recipe_title: unlock["bulletin_title"].as_str().ok_or_else(|| invalid("unlock_windchimes.bulletin_title"))?.into(),
            warning_hours: wait("start")?, camp_hours: wait("wait_to_create_camps")?,
            death: speeches(death, "boss_death_dialog")?,
            warning: speeches(scene("inital_warning")?, "inital_warning")?,
        })
    }
}
