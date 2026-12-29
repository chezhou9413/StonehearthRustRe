use crate::{GameWorld, calendar::FIXED_TICK_DT};
use serde::{Deserialize, Serialize};

//脚本使用毫秒，宿主把时长和冷却统一换算成固定步。
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct Options {
    pos: Option<[f32; 3]>,
    color: Option<[u8; 3]>,
    icon: Option<String>,
    ms: Option<u16>,
    cooldown_ms: u16,
    priority: u8,
    channel: String,
    lift: Option<f32>,
    floating: bool,
}

//字幕按所属城镇显示。未指定跟随对象时保留事件发生点，包括致命一击的位置。
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Label {
    pub owner: u8,
    pub actor: u32,
    pub pos: [f32; 3],
    pub color: [u8; 3],
    pub icon: Option<String>,
    pub text: String,
    pub start: u64,
    pub end: u64,
    pub priority: u8,
    pub lift: f32,
    pub floating: bool,
    channel: String,
    ready: u64,
}

impl GameWorld {
    //提交时只接受同城或可见目标，显示时客户端还会按实时位置裁剪。
    pub fn plan_label(&self, owner: u8, ns: &str, actor: u32, at: [f32; 3], text: &str, options: &str) -> Option<Label> {
        if text.is_empty() || text.len() > 384 || options.len() > 1024 { return None; }
        let opts: Options = if options.is_empty() { Options::default() } else {
            serde_json::from_str(options).map_err(|e| log::warn!("{ns} 世界字幕参数无效，{e}")).ok()?
        };
        let pos = if actor == 0 {
            opts.pos.unwrap_or(at)
        } else if let Some(c) = self.citizens.by_id(actor).filter(|c| c.owner == owner) {
            c.pos.to_array()
        } else if let Some(m) = self.hostiles.by_id(actor).filter(|m| self.mod_enemy_visible(owner, m)) {
            m.pos
        } else if let Some(a) = self.wild_critters.iter().find(|a| a.id == actor && self.mod_wildlife_visible(owner, a)) {
            a.pos
        } else if let Some(f) = self.furniture.iter().find(|f| f.owner == owner && f.id == actor) {
            f.cell.as_vec3().to_array()
        } else { return None; };
        let cell = glam::Vec3::from_array(pos).floor().as_ivec3();
        let lift = opts.lift.unwrap_or(if actor == 0 { 1.8 } else { 3.8 });
        let ms = opts.ms.unwrap_or(2200);
        if !self.terrain.in_bounds(cell.x, cell.y, cell.z) || !pos.iter().all(|p| p.is_finite())
            || opts.channel.len() > 64 || !(-4.0..=32.0).contains(&lift) || !(100..=15000).contains(&ms)
            || opts.icon.as_ref().is_some_and(|p| p.len() > 240 || p.contains("..") || p.contains('\\')) { return None; }
        let ticks = |v: u16| (f32::from(v) / (1000.0 * FIXED_TICK_DT)).ceil() as u64;
        let start = self.tick_count;
        Some(Label { owner, actor, pos, color: opts.color.unwrap_or([255, 250, 222]),
            icon: opts.icon, text: text.into(), priority: opts.priority, lift, floating: opts.floating,
            channel: format!("{ns}:{}", opts.channel), start, end: start + ticks(ms), ready: start + ticks(opts.cooldown_ms) })
    }

    //同一包、目标和频道共用冷却。满额时只替换低优先级或更早的字幕。
    pub fn push_label(&mut self, line: Label) {
        let labels = &mut self.mod_state.labels;
        if labels.iter().any(|l| l.owner == line.owner && l.actor == line.actor && l.channel == line.channel
            && l.ready > line.start) { return; }
        if labels.len() >= 96 {
            let Some((i, oldest)) = labels.iter().enumerate().min_by_key(|(_, l)| (l.end > line.start, l.priority, l.start)) else { return };
            if oldest.end > line.start && oldest.priority > line.priority { return; }
            labels.remove(i);
        }
        labels.push(line);
    }

    //到期且结束冷却的记录无需继续同步。
    pub(crate) fn expire_labels(&mut self) {
        self.mod_state.labels.retain(|l| l.end.max(l.ready) > self.tick_count);
    }
}
