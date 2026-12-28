use sh_assets::i18n::ExpectText as _;
use sh_assets::palette::Season;
use sh_assets::vanilla::{BiomeEcologyConfig, weather::WeatherDef};

use crate::calendar::{DAYS_PER_YEAR, SUNRISE_HOUR, TICKS_PER_HOUR, WEATHER_HOUR, season_for_day_in_year};
use crate::{CropDef, CropId, GameWorld, WeatherKind};

use super::{FarmPlotCell, FarmPlotState, GrowthDeadline};

//四段天气最多跨四次午夜，另有一次祝福结束和一次战后晴空结束。
#[derive(Clone, Copy)]
struct Span {
    end: f64,
    rate: f32,
    season: Season,
}

//每次派工、选种或查看农田时计算时间段，同一批田格共用。
pub(super) struct GrowthPlan<'a> {
    biome: &'a BiomeEcologyConfig,
    spans: [Span; 10],
    count: usize,
    base: f32,
    tail_day: u32,
}

impl GrowthPlan<'_> {
    //第四次换天以后尚未抽取天气，用阶段开始当天所属季节的平均生长速度估算。
    fn expected_rate(&self, tick: f64) -> f32 {
        let hours = (tick - self.spans[self.count - 1].end) / TICKS_PER_HOUR as f64 + f64::from(WEATHER_HOUR);
        let day = (self.tail_day + (hours / 24.0).floor() as u32) % DAYS_PER_YEAR;
        let seasons = &self.biome.seasons;
        let season = seasons.partition_point(|s| s.start_day <= day) - 1;
        self.base * seasons[season].forecast.mean_growth_rate
    }

    //沿用已启动的定时器。普通换天只影响接下来的阶段，跨过适宜季边界才重算本阶段。
    fn hours_to_stage(&self, now: u64, def: &CropDef, mut timer: GrowthDeadline, stages: u8, factor: f32) -> f32 {
        let mut index = 0;
        let biome = self.biome.biome;
        for step in 1..=stages {
            while index < self.count && timer.due >= self.spans[index].end {
                let previous = self.spans[index];
                index += 1;
                if index == self.count { break; }
                let next = self.spans[index];
                if previous.season != next.season && def.is_preferred_in_biome(biome, previous.season)
                    != def.is_preferred_in_biome(biome, next.season) {
                    let duration = def.stage_duration / def.growth_rate_in_biome(biome, next.season);
                    timer.recalculate(previous.end, duration, next.rate * factor);
                }
            }
            if step < stages {
                let rate = if index < self.count { self.spans[index].rate } else { self.expected_rate(timer.due) };
                timer = GrowthDeadline::after(timer.due, def.stage_duration, rate * factor);
            }
        }
        timer.remaining_hours(now)
    }
}

impl GameWorld {
    //剧情可以覆盖预报，此时不可让以前的天气变体替代剧情天气。
    pub(crate) fn weather_slot(&self, kind: WeatherKind, day: usize) -> usize {
        let expected = if day == 0 { self.weather } else { self.weather_forecast[day - 1] };
        let index = self.weather_events.variants[day];
        if index != 0 && expected == kind { index as usize } else { kind as usize }
    }

    //预报条上的多个相同图标可以分别对应不同的温度与生长速度。
    pub fn forecast_definition(&self, day: usize) -> &WeatherDef {
        let kind = if day == 0 { self.weather } else { self.weather_forecast[day - 1] };
        let ecology = &self.resources.vanilla.as_ref().expect_text("sim.farming.weather_needs_ecological_catalogue").ecology;
        &ecology.biome(self.biome).weather[self.weather_slot(kind, day)]
    }

    //预报图标和模拟取群系最终采用的同一份天气定义。
    pub fn weather_definition(&self, kind: WeatherKind) -> &WeatherDef {
        let ecology = &self.resources.vanilla.as_ref().expect_text("sim.farming.weather_needs_ecological_catalogue").ecology;
        &ecology.biome(self.biome).weather[self.weather_slot(kind, 0)]
    }

    //实际生长只使用当前天气，未来变化由模拟时钟推进。
    pub(crate) fn crop_clock_rate(&self) -> f32 {
        let ecology = &self.resources.vanilla.as_ref().expect_text("sim.farming.farm_needs_ecological_catalogue").ecology;
        let biome = ecology.biome(self.biome);
        biome.weather[self.weather_slot(self.weather, 0)].growth_rate * self.jungle_day_growth() / biome.growth_duration_multiplier
    }

    //只读取已抽取的天气。午夜换季、清晨换天和日出祝福分别结算。
    pub(super) fn growth_plan(&self, owner: u8) -> GrowthPlan<'_> {
        let biome = self.resources.vanilla.as_ref().expect_text("sim.farming.farm_needs_ecological_catalogue").ecology.biome(self.biome);
        let base = self.town(owner).crop_growth_mult() / biome.growth_duration_multiplier;
        let starts = self.season_starts();
        let mut now = self.calendar.hour;
        let mut day = self.calendar.day_in_year;
        let mut season = self.season;
        let next = |hour: f32| if now < hour { hour } else { hour + 24.0 };
        let mut weather_end = next(WEATHER_HOUR);
        let mut midnight = 24.0;
        let blessing = self.jungle_day_growth();
        let bonus_end = if blessing != 1.0 { next(SUNRISE_HOUR) } else { now };
        let (sunny_end, current) = self.remaining_sunshine()
            .map_or((now, self.weather), |(remaining, resumed)| (now + remaining, resumed));
        let storm = self.campaigns.titan.owner.is_some();
        let mut spans = [Span { end: 0.0, rate: base, season }; 10];
        let mut count = 0;
        for (offset, weather) in std::iter::once(current).chain(self.weather_forecast).enumerate() {
            while now < weather_end {
                let mut end = weather_end.min(midnight);
                if now < bonus_end { end = end.min(bonus_end); }
                if now < sunny_end { end = end.min(sunny_end); }
                let kind = if storm { WeatherKind::Titanstorm } else if now < sunny_end { WeatherKind::Sunny } else { weather };
                let bonus = if now < bonus_end { blessing } else { 1.0 };
                let rate = base * biome.weather[self.weather_slot(kind, offset)].growth_rate * bonus;
                let until = self.tick_count as f64 + f64::from(end - self.calendar.hour) * TICKS_PER_HOUR as f64;
                spans[count] = Span { end: until, rate, season };
                count += 1;
                now = end;
                if now == midnight {
                    let previous = season_for_day_in_year(day, starts);
                    day = (day + 1) % DAYS_PER_YEAR;
                    let natural = season_for_day_in_year(day, starts);
                    if natural != previous { season = natural; }
                    midnight += 24.0;
                }
            }
            weather_end += 24.0;
        }
        GrowthPlan { biome, spans, count, base, tail_day: day }
    }

    //工坊与农田按本株已经走完的阶段估算剩余生长期。
    pub(super) fn mature_hours(&self, zone: u32, crop: CropId, stage: u8, timer: GrowthDeadline, plan: &GrowthPlan<'_>) -> f32 {
        let def = self.crops.get(crop);
        plan.hours_to_stage(self.tick_count, def, timer, def.mature_stage() - stage, self.farm_rate(zone, crop))
    }

    //工坊未指定地块时，按无额外灌溉修正估算。
    pub fn sowing_hours(&self, owner: u8, crop: CropId) -> f32 {
        self.field_sowing_hours(owner, crop, 1.0)
    }

    //将当前地块的水分倍率应用于预报各阶段和预报结束后的季节均值。
    pub fn field_sowing_hours(&self, owner: u8, crop: CropId, factor: f32) -> f32 {
        let def = self.crops.get(crop);
        let plan = self.growth_plan(owner);
        let timer = GrowthDeadline::sow(self.tick_count, def, self.biome, self.season, plan.spans[0].rate * factor);
        plan.hours_to_stage(self.tick_count, def, timer, def.mature_stage(), factor)
    }

    //永久保鲜的植株没有抢收期限。
    pub(super) fn crop_rot_hours(&self, plot: &FarmPlotCell, plan: &GrowthPlan<'_>) -> Option<f32> {
        let FarmPlotState::Mature { crop, stage, rot_remaining: Some(timer) } = plot.state else { return None };
        let def = self.crops.get(crop);
        Some(plan.hours_to_stage(self.tick_count, def, timer, def.rot_stage? - stage, 1.0))
    }
}
