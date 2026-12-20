use sh_assets::i18n as lang;
use sh_assets::vanilla::jobs::ArrowRules;
use crate::calendar::{FIXED_TICK_DT, SIM_SECONDS_PER_HOUR};
use super::{BuffKind, BuffSet};

const STEP_MS: u32 = (FIXED_TICK_DT * 1000.0 + 0.5) as u32;

//用模拟毫秒计时，点燃时刻可以落在固定步的中间。
fn milliseconds(minutes: f32) -> u32 {
    (minutes * (SIM_SECONDS_PER_HOUR * 1000.0 / 60.0)).round().max(1.0) as u32
}

//只在到期前触发周期伤害。若到期恰逢脉冲，按移除规则扣血一次。
fn burn(hp: &mut f32, next: &mut u32, remaining: u32, elapsed: u32, rules: &ArrowRules) -> Option<u32> {
    while *next <= elapsed && *next < remaining {
        *hp -= rules.pulse_damage;
        if *hp <= 0.0 { return Some(*next); }
        *next += milliseconds(rules.pulse_minutes);
    }
    if elapsed >= remaining {
        if rules.pulse_on_destroy {
            *hp -= rules.pulse_damage;
            if *hp <= 0.0 { return Some(remaining); }
        }
    } else {
        *next -= elapsed;
    }
    None
}

impl BuffSet {
    //渲染与声音按同一个接触时刻开始，避免模拟已点燃而画面上的箭仍未到达。
    pub fn burn_age(&self, time: f32) -> Option<f32> {
        (time >= self.burn_started_at && self.has(BuffKind::FireArrowDot)).then_some(time - self.burn_started_at)
    }

    //重复点燃刷新总时长和来源，保留已经走过的脉冲间隔。
    pub(crate) fn apply_arrow(&mut self, kind: BuffKind, source: u32, at: f32, rules: &ArrowRules) {
        let duration = match kind {
            BuffKind::FireArrowDot => {
                if !self.has(kind) {
                    self.burn_started_at = at;
                    self.next_burn_ms = if rules.pulse_immediately { 0 } else { milliseconds(rules.pulse_minutes) };
                }
                rules.fire.minutes
            }
            BuffKind::CrippledSlow => rules.slow.minutes,
            _ => unreachable!("{}", lang::tr("sim.buffs.only_arrow_bag_capable_using")),
        };
        self.apply(kind, milliseconds(duration) as f32 / 1000.0, source);
    }

    //每支箭先结算目标身上早于本次接触的状态。返回致命脉冲到步末的秒数。
    pub(crate) fn advance_arrows(&mut self, hp: &mut f32, left: f32, rules: &ArrowRules) -> Option<f32> {
        let start = self.arrow_step_ms;
        self.arrow_step_ms = STEP_MS - (left * 1000.0).round() as u32;
        let elapsed = self.arrow_step_ms - start;
        let mut lethal = None;
        self.active.retain_mut(|b| {
            if !matches!(b.kind, BuffKind::FireArrowDot | BuffKind::CrippledSlow) { return true; }
            let remaining = (b.remaining_secs * 1000.0).round() as u32;
            if b.kind == BuffKind::FireArrowDot
                && let Some(ms) = burn(hp, &mut self.next_burn_ms, remaining, elapsed, rules)
            {
                //移交渲染的阵亡实体在倒下前仍要播放火焰。
                lethal = Some((STEP_MS - start - ms) as f32 / 1000.0);
                return true;
            }
            b.remaining_secs = remaining.saturating_sub(elapsed) as f32 / 1000.0;
            remaining > elapsed
        });
        lethal
    }

    //本步没有再命中的目标只推进最后一次接触之后的时间。
    pub(crate) fn finish_arrows(&mut self, hp: &mut f32, rules: &ArrowRules) -> Option<f32> {
        let lethal = self.advance_arrows(hp, 0.0, rules);
        self.arrow_step_ms = 0;
        lethal
    }
}
