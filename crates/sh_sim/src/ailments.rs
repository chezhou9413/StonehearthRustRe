use serde::{Deserialize, Serialize};

//每一步固定 0.05 秒，所以 1 秒是 20 步；毒、灼烧每 20 步跳一次伤害。
const TICKS_PER_SECOND: u64 = 20;

//攻击者在怪物身上留下的持续状态：中毒、灼烧、冰缓、易伤。全部按步倒计时并写进存档。
//元素编号与伤害飘字配色一致：1 毒绿、2 火红、3 冰蓝、4 电黄。
pub const ELEMENT_POISON: u8 = 1;
pub const ELEMENT_FIRE: u8 = 2;
pub const ELEMENT_ICE: u8 = 3;
pub const ELEMENT_ELECTRIC: u8 = 4;

//持续掉血：每秒跳一次，跳满持续秒数后自动清掉。source 记下施加者用于击杀归属。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DamageOverTime {
    pub dps: f32,
    pub next_tick: u64,
    pub until_tick: u64,
    pub source: u32,
}

//按百分比改变属性的计时状态：减速作用于移速（percent 为减速比例），易伤作用于承伤（percent 为伤害加深比例）。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TimedModifier {
    pub percent: f32,
    pub until_tick: u64,
}

//挂在 HostileUnit 上的攻击者状态，默认全空（普通怪物没有这些状态）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Ailments {
    #[serde(default)]
    pub poison: Option<DamageOverTime>,
    #[serde(default)]
    pub burn: Option<DamageOverTime>,
    #[serde(default)]
    pub slow: Option<TimedModifier>,
    #[serde(default)]
    pub vuln: Option<TimedModifier>,
}

impl Ailments {
    //持续掉血重复命中只刷新时间并取更高的每秒伤害，跳伤节拍保持原来的。
    fn apply_dot(slot: &mut Option<DamageOverTime>, now: u64, seconds: u64, dps: f32, source: u32) {
        let duration = seconds * TICKS_PER_SECOND;
        match slot.as_mut() {
            Some(d) if now <= d.until_tick => {
                if dps >= d.dps { d.dps = dps; d.source = source; }
                d.until_tick = d.until_tick.max(now + duration);
            }
            _ => *slot = Some(DamageOverTime {
                dps,
                next_tick: now + TICKS_PER_SECOND,
                until_tick: now + duration,
                source,
            }),
        }
    }

    //计时类状态重复命中取更强效果并刷新时长，不会叠加层数。
    fn apply_timed(slot: &mut Option<TimedModifier>, now: u64, seconds: u64, percent: f32) {
        let duration = seconds * TICKS_PER_SECOND;
        match slot.as_mut() {
            Some(s) if now <= s.until_tick => {
                s.percent = s.percent.max(percent);
                s.until_tick = s.until_tick.max(now + duration);
            }
            _ => *slot = Some(TimedModifier { percent, until_tick: now + duration }),
        }
    }

    pub fn apply_poison(&mut self, now: u64, seconds: u64, dps: f32, source: u32) {
        Self::apply_dot(&mut self.poison, now, seconds, dps, source);
    }

    pub fn apply_burn(&mut self, now: u64, seconds: u64, dps: f32, source: u32) {
        Self::apply_dot(&mut self.burn, now, seconds, dps, source);
    }

    pub fn apply_slow(&mut self, now: u64, seconds: u64, percent: f32) {
        Self::apply_timed(&mut self.slow, now, seconds, percent.clamp(0.0, 0.9));
    }

    pub fn apply_vuln(&mut self, now: u64, seconds: u64, percent: f32) {
        Self::apply_timed(&mut self.vuln, now, seconds, percent.max(0.0));
    }

    //每步推进：过期的冰缓/易伤清掉；中毒/灼烧到跳伤时刻就把这一跳交出去（伤害值、元素、施加者），
    //跳满时长后自动结束。同一步毒性/灼烧都在时按先毒后火输出两条。
    pub fn tick(&mut self, now: u64, hits: &mut Vec<(f32, u8, u32)>) {
        if self.slow.is_some_and(|s| now > s.until_tick) {
            self.slow = None;
        }
        if self.vuln.is_some_and(|s| now > s.until_tick) {
            self.vuln = None;
        }
        for (slot, element) in [(&mut self.poison, ELEMENT_POISON), (&mut self.burn, ELEMENT_FIRE)] {
            let Some(d) = slot.as_mut() else { continue };
            while now >= d.next_tick && d.next_tick <= d.until_tick {
                hits.push((d.dps, element, d.source));
                d.next_tick += TICKS_PER_SECOND;
            }
            if d.next_tick > d.until_tick {
                *slot = None;
            }
        }
    }

    //冰缓对移速的倍率：35% 即按原速 65% 移动。减速上限 90%，不会把怪物完全定住。
    pub fn slow_multiplier(&self, now: u64) -> f32 {
        self.slow
            .filter(|s| now <= s.until_tick)
            .map_or(1.0, |s| (1.0 - s.percent).clamp(0.1, 1.0))
    }

    //易伤对受到所有伤害的倍率：10% 即承受 110%，上限 50% 即 1.5 倍。对所有单位、所有伤害来源生效。
    pub fn vuln_multiplier(&self, now: u64) -> f32 {
        self.vuln
            .filter(|s| now <= s.until_tick)
            .map_or(1.0, |s| 1.0 + s.percent)
    }
}

impl crate::GameWorld {
    //收集后统一结算，避免在遍历敌人时借用整个世界。
    pub(crate) fn advance_ailments(&mut self) {
        let mut hits = Vec::new();
        for i in 0..self.hostiles.len() {
            let m = &mut self.hostiles[i];
            if m.hp <= 0.0 { continue; }
            m.ailments.tick(self.tick_count, &mut hits);
            for (amount, element, source) in hits.drain(..) {
                self.element_hit(i, source, sh_assets::native::abi::HIT_PERIODIC, amount, element);
            }
        }
    }
}
