use sh_assets::i18n as lang;
use glam::Vec3;
use sh_assets::palette::{BiomeKind, Climate, Season};

//每个游戏小时对应 32.4 模拟秒。
pub const SIM_SECONDS_PER_HOUR: f32 = 32.4;
pub const FIXED_TICK_DT: f32 = 0.05;
//预报、农时估算和实际换天使用同一时刻。
pub const WEATHER_HOUR: f32 = 4.5;
pub(crate) const SUNRISE_HOUR: f32 = 6.0;
pub(crate) const SUNSET_END_HOUR: f32 = 22.0;
//全城食物共用从游戏开始计起的整点。
pub(crate) const TICKS_PER_HOUR: u64 = (SIM_SECONDS_PER_HOUR / FIXED_TICK_DT + 0.5) as u64;
pub const DAYS_PER_MONTH: u8 = 7;
pub const MONTHS_PER_YEAR: u8 = 12;
pub const DAYS_PER_YEAR: u32 = 84;
pub const VANILLA_START_YEAR: u32 = 1000;

//按天空关键帧插值得到当前光照。
#[derive(Debug, Clone, Copy)]
pub struct DayLighting {
    pub sun_dir: Vec3,
    pub sun_color: [f32; 3],
    pub sky_color: [f32; 3],
    pub ground_color: [f32; 3],
    pub night_factor: f32,
}

//记录日期和昼夜时间。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct GameCalendar {
    pub elapsed_days: u32,
    pub day_in_year: u32,
    pub year: u32,
    pub month: u8,
    pub day: u8,
    pub hour: f32,
    pub is_night: bool,
}

impl Default for GameCalendar {
    fn default() -> Self {
        Self {
            elapsed_days: 0,
            day_in_year: 0,
            year: VANILLA_START_YEAR,
            month: 1,
            day: 1,
            hour: 8.0,
            is_night: false,
        }
    }
}

impl GameCalendar {
    pub fn new(season: Season) -> Self {
        Self::new_for_biome(BiomeKind::TEMPERATE, season)
    }

    // 按生态季节起始日初始化历法（温带夏开局第21天，沙漠秋开局第42天，极地冬开局第35天）
    pub fn new_for_biome(biome: BiomeKind, season: Season) -> Self {
        let day_in_year = match (biome.climate, season) {
            (Climate::Temperate, Season::Spring) => 0,
            (Climate::Temperate, Season::Summer) => 21,
            (Climate::Temperate, Season::Autumn) => 42,
            (Climate::Temperate, Season::Winter) => 63,
            (Climate::Desert, Season::Spring) => 0,
            (Climate::Desert, Season::Summer) => 14,
            (Climate::Desert, Season::Autumn) => 42,
            (Climate::Desert, Season::Winter) => 70,
            (Climate::Arctic, Season::Spring) => 0,
            (Climate::Arctic, Season::Summer) => 7,
            (Climate::Arctic, Season::Autumn) => 28,
            (Climate::Arctic, Season::Winter) => 35,
        };
        Self::starting_on(day_in_year)
    }

    //按照已加载的群系季节表设置开局日期。
    pub(crate) fn starting_on(day_in_year: u32) -> Self {
        let month = ((day_in_year / DAYS_PER_MONTH as u32) as u8) + 1;
        let day = ((day_in_year % DAYS_PER_MONTH as u32) as u8) + 1;
        Self {
            elapsed_days: 0,
            day_in_year,
            year: VANILLA_START_YEAR,
            month,
            day,
            hour: 8.0,
            is_night: false,
        }
    }

    // 推进历法时间（支持生态自定义季节天数），返回 (昼夜切换, 季节更替, 是否跨过04:30天气刷新点)
    pub fn advance_with_biome(
        &mut self,
        sim_dt: f32,
        season_starts: [u32; 4],
    ) -> (Option<bool>, Option<Season>, bool) {
        if sim_dt <= 0.0 {
            return (None, None, false);
        }
        let prev_night = self.is_night;
        let prev_season = season_for_day_in_year(self.day_in_year, season_starts);
        let prev_hour = self.hour;

        self.hour += sim_dt / SIM_SECONDS_PER_HOUR;
        let mut crossed_weather_hour = prev_hour < WEATHER_HOUR && self.hour >= WEATHER_HOUR;
        while self.hour >= 24.0 {
            self.hour -= 24.0;
            self.elapsed_days += 1;
            self.day_in_year = (self.day_in_year + 1) % DAYS_PER_YEAR;
            self.day += 1;
            if self.day > DAYS_PER_MONTH {
                self.day = 1;
                self.month += 1;
                if self.month > MONTHS_PER_YEAR {
                    self.month = 1;
                    self.year += 1;
                }
            }
            if self.hour >= WEATHER_HOUR {
                crossed_weather_hour = true;
            }
        }

        self.is_night = !(SUNRISE_HOUR..SUNSET_END_HOUR).contains(&self.hour);
        let phase_changed = (self.is_night != prev_night).then_some(self.is_night);
        let new_season = season_for_day_in_year(self.day_in_year, season_starts);
        let season_changed = (new_season != prev_season).then_some(new_season);
        (phase_changed, season_changed, crossed_weather_hour)
    }

    // 推进历法时间（默认四季均分 21 天，供常规调用方复用）
    pub fn advance(&mut self, sim_dt: f32) -> (Option<bool>, Option<Season>) {
        let (p, s, _) = self.advance_with_biome(sim_dt, [0, 21, 42, 63]);
        (p, s)
    }

    pub fn set_hour(&mut self, h: f32) -> Option<bool> {
        let prev_night = self.is_night;
        self.hour = h.rem_euclid(24.0);
        self.is_night = !(6.0..22.0).contains(&self.hour);
        (self.is_night != prev_night).then_some(self.is_night)
    }

    pub fn phase_label(&self) -> &'static str {
        match self.hour {
            h if (5.0..7.5).contains(&h) => lang::tr("sim.calendar.early_morning_morning"),
            h if (7.5..11.5).contains(&h) => lang::tr("sim.calendar.m"),
            h if (11.5..14.5).contains(&h) => lang::tr("sim.calendar.noon"),
            h if (14.5..18.5).contains(&h) => lang::tr("sim.calendar.afternoon"),
            h if (18.5..21.0).contains(&h) => lang::tr("sim.calendar.sunset_sunset"),
            _ => lang::tr("sim.calendar.stars_night"),
        }
    }

    pub fn formatted_clock(&self) -> String {
        let hh = self.hour.floor() as u32 % 24;
        let mm = ((self.hour.fract()) * 60.0).floor() as u32 % 60;
        format!("{hh:02}:{mm:02}")
    }

    pub fn clock_text(&self) -> String {
        self.formatted_clock()
    }

    pub fn hour_f32(&self) -> f32 {
        self.hour
    }

    //遭遇的时段条件按游戏分钟比较，起止时刻都在区间内。
    pub(crate) fn in_encounter_hours(&self, [from, to]: [u8; 2]) -> bool {
        (u16::from(from) * 60..=u16::from(to) * 60).contains(&((self.hour * 60.0).floor() as u16))
    }

    //开局当天记为第一天，跨月时继续累计。
    pub fn total_day(&self) -> u32 {
        self.elapsed_days + 1
    }

    //日期栏使用月内日，季节说明则从群系规定的季首连续计数。
    pub(crate) fn formatted_date(&self, season: Season, starts: [u32; 4]) -> String {
        let natural = season_for_day_in_year(self.day_in_year, starts);
        let day = self.day_in_year - starts[natural as usize] + 1;
        lang::trf("sim.calendar.i_don_t_think_so", &[format_args!("{}", self.year),
                format_args!("{}", season.label()),
                format_args!("{day}"),
                format_args!("{}", self.formatted_clock())])
    }

    // 按当前小时、生态与季节计算真实太阳/月亮方向、直射光、天空色与夜晚权重
    pub fn lighting_sample(&self, biome: BiomeKind, season: Season) -> DayLighting {
        let h = self.hour;

        // 夜晚平滑权重：05:00..07:00 由夜转昼，19:30..21:30 由昼转夜
        let night_factor = if (7.0..19.5).contains(&h) {
            0.0
        } else if (5.0..7.0).contains(&h) {
            1.0 - smoothstep((h - 5.0) / 2.0)
        } else if (19.5..21.5).contains(&h) {
            smoothstep((h - 19.5) / 2.0)
        } else {
            1.0
        };

        // 晨昏暖霞权重（在 06:00 与 20:15 达到峰值）
        let dawn_w = (1.0 - ((h - 6.0).abs() / 1.4)).clamp(0.0, 1.0);
        let dusk_w = (1.0 - ((h - 20.15).abs() / 1.45)).clamp(0.0, 1.0);
        let twilight = dawn_w.max(dusk_w);

        //在破晓和黄昏平滑过渡日月方位。
        let day_t = ((h - 5.0) / 16.0).clamp(0.0, 1.0);
        let day_elev = (day_t * std::f32::consts::PI).sin().max(0.22);
        let day_az = (day_t - 0.5) * 2.3;
        let day_dir = Vec3::new(day_az.sin(), day_elev * 1.15, 0.42).normalize();

        let nt = if h >= 21.0 { (h - 21.0) / 8.0 } else { (h + 3.0) / 8.0 };
        let moon_elev = (nt.clamp(0.0, 1.0) * std::f32::consts::PI).sin().max(0.30);
        let moon_az = (nt - 0.5) * 1.8;
        let moon_dir = Vec3::new(-moon_az.sin(), moon_elev * 1.05, 0.36).normalize();

        let blend = smoothstep(((night_factor - 0.55) / 0.35).clamp(0.0, 1.0));
        let sun_dir = day_dir.lerp(moon_dir, blend).normalize();
        // 日月交替瞬间轻微压低直射权重避免阴影交错跳变
        let crossover_fade = 1.0 - (4.0 * blend * (1.0 - blend)) * 0.45;

        //白昼生态×季节基础色（保持明朗体素色调）
        let (day_sky, day_sun) = match (biome.climate, season) {
            (Climate::Desert, Season::Summer) => ([0.72, 0.85, 0.96], [1.0, 0.94, 0.78]),
            (Climate::Desert, _) => ([0.66, 0.83, 0.95], [1.0, 0.95, 0.82]),
            (Climate::Arctic, _) => ([0.62, 0.78, 0.94], [0.92, 0.96, 1.0]),
            (Climate::Temperate, Season::Autumn) => ([0.58, 0.76, 0.92], [1.0, 0.92, 0.78]),
            (Climate::Temperate, Season::Winter) => ([0.64, 0.77, 0.90], [0.93, 0.95, 1.0]),
            (Climate::Temperate, _) => ([0.52, 0.78, 0.97], [1.0, 0.97, 0.88]),
        };
        let twilight_sky = [0.76, 0.46, 0.34];
        let twilight_sun = [1.0, 0.64, 0.36];
        let night_sky = [0.07, 0.11, 0.22];
        let night_sun = [0.30, 0.40, 0.58];

        let mut sky = lerp3(day_sky, night_sky, night_factor);
        let mut sun = lerp3(day_sun, night_sun, night_factor);
        sky = lerp3(sky, twilight_sky, twilight * 0.68);
        sun = lerp3(sun, twilight_sun, twilight * 0.62);
        sun = [
            sun[0] * crossover_fade,
            sun[1] * crossover_fade,
            sun[2] * crossover_fade,
        ];

        let ground = lerp3([0.24, 0.21, 0.18], [0.06, 0.08, 0.14], night_factor);

        DayLighting {
            sun_dir,
            sun_color: sun,
            sky_color: sky,
            ground_color: ground,
            night_factor,
        }
    }
}

#[inline]
fn smoothstep(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

#[inline]
// 根据年内天数与生态四季起止日判定当前季节
pub fn season_for_day_in_year(day_in_year: u32, starts: [u32; 4]) -> Season {
    let d = day_in_year % DAYS_PER_YEAR;
    if d >= starts[3] {
        Season::Winter
    } else if d >= starts[2] {
        Season::Autumn
    } else if d >= starts[1] {
        Season::Summer
    } else {
        Season::Spring
    }
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}
