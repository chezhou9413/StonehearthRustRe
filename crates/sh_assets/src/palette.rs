use crate::i18n::{self as lang, ExpectText as _};
use std::collections::HashMap;

use serde::Deserialize;

use crate::color_map::parse_hex_rgb;
use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;

//群系有独立的目录编号，气候原型只用于沿用基础美术与没有单独配置的规则。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Climate { Temperate, Desert, Arctic }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize)]
pub struct BiomeKind {
    pub slot: u8,
    pub climate: Climate,
}

impl BiomeKind {
    pub const TEMPERATE: Self = Self { slot: 0, climate: Climate::Temperate };
    pub const DESERT: Self = Self { slot: 1, climate: Climate::Desert };
    pub const ARCTIC: Self = Self { slot: 2, climate: Climate::Arctic };
    pub const ALL: [Self; 3] = [Self::TEMPERATE, Self::DESERT, Self::ARCTIC];

    //返回共用气候规则对应的本体群系。
    pub fn base(self) -> Self { Self::ALL[self.climate as usize] }

    pub fn key(self) -> &'static str {
        match self.climate {
            Climate::Temperate => "temperate",
            Climate::Desert => "desert",
            Climate::Arctic => "arctic",
        }
    }

    pub fn label(self) -> &'static str {
        match self.climate {
            Climate::Temperate => lang::tr("assets.palette.temperate_steppes"),
            Climate::Desert => lang::tr("assets.palette.dry_desert"),
            Climate::Arctic => lang::tr("assets.palette.winter_s_pole"),
        }
    }

    pub fn story_phrase(self) -> &'static str {
        match self.climate {
            Climate::Temperate => lang::tr("assets.palette.forest_onion_swarms_temperate_grasslands"),
            Climate::Desert => lang::tr("assets.palette.sun_burns_sand_canyon_s"),
            Climate::Arctic => lang::tr("assets.palette.silver_swarms_snow_peaks_winter"),
        }
    }

    pub fn description(self) -> &'static str {
        match self.climate {
            Climate::Temperate => lang::tr("assets.palette.four_seasons_clear_forests_dense"),
            Climate::Desert => lang::tr("assets.palette.warm_red_rock_layers_intersect"),
            Climate::Arctic => lang::tr("assets.palette.glaciers_basalts_keep_snowing_default"),
        }
    }

    pub fn default_season(self) -> Season {
        //温带、沙漠和极地分别从夏、秋、冬季开始。
        match self.climate {
            Climate::Temperate => Season::Summer,
            Climate::Desert => Season::Autumn,
            Climate::Arctic => Season::Winter,
        }
    }

    //三生态各季持续月数（每月7天，全年12月84天）。
    pub fn season_months(self, season: Season) -> u8 {
        match (self.climate, season) {
            (Climate::Temperate, _) => 3,
            (Climate::Desert, Season::Spring | Season::Winter) => 2,
            (Climate::Desert, Season::Summer | Season::Autumn) => 4,
            (Climate::Arctic, Season::Spring | Season::Autumn) => 1,
            (Climate::Arctic, Season::Summer) => 3,
            (Climate::Arctic, Season::Winter) => 7,
        }
    }

    //各群系的季节气候简介。
    pub fn season_hint(self, season: Season) -> &'static str {
        match (self.climate, season) {
            (Climate::Temperate, Season::Spring) => lang::tr("assets.palette.warm_rainy_spring_rainy_season"),
            (Climate::Temperate, Season::Summer) => lang::tr("assets.palette.s_warm_early_season_full"),
            (Climate::Temperate, Season::Autumn) => lang::tr("assets.palette.strong_harvest_autumn_increasing_rain"),
            (Climate::Temperate, Season::Winter) => lang::tr("assets.palette.snow_cold_tests_warmth_silos"),
            (Climate::Desert, Season::Spring) => lang::tr("assets.palette.short_wet_desert_rainy_season"),
            (Climate::Desert, Season::Summer) => lang::tr("assets.palette.long_hot_sandstorm_season_months"),
            (Climate::Desert, Season::Autumn) => lang::tr("assets.palette.moderate_desert_quiet_season_months"),
            (Climate::Desert, Season::Winter) => lang::tr("assets.palette.cold_dry_desert_season_months"),
            (Climate::Arctic, Season::Spring) => lang::tr("assets.palette.short_snow_melts_month_ice"),
            (Climate::Arctic, Season::Summer) => lang::tr("assets.palette.short_warm_flower_season_polar"),
            (Climate::Arctic, Season::Autumn) => lang::tr("assets.palette.pre_winter_pre_wine_sudden"),
            (Climate::Arctic, Season::Winter) => lang::tr("assets.palette.seven_months_long_seven_months"),
        }
    }

    pub fn generation_json_path(self) -> &'static str {
        match self.climate {
            Climate::Temperate => "stonehearth/data/biome/temperate_generation_data.json",
            Climate::Desert => "stonehearth/data/biome/desert_generation_data.json",
            Climate::Arctic => "stonehearth/data/biome/arctic_generation_data.json",
        }
    }

    pub fn card_image(self) -> &'static str {
        match self.climate {
            Climate::Temperate => "stonehearth/data/biome/images/temperate_400x300.png",
            Climate::Desert => "stonehearth/data/biome/images/desert_400x300.png",
            Climate::Arctic => "stonehearth/data/biome/images/arctic_400x300.png",
        }
    }

    pub fn story_board_image(self) -> &'static str {
        match self.climate {
            Climate::Temperate => "stonehearth/data/biome/images/temperate_story_board.png",
            Climate::Desert => "stonehearth/data/biome/images/desert_story_board.png",
            Climate::Arctic => "stonehearth/data/biome/images/arctic_story_board.png",
        }
    }

    pub fn story_monster_image(self) -> &'static str {
        match self.climate {
            Climate::Temperate => "stonehearth/data/biome/images/temperate_story_normal.png",
            Climate::Desert => "stonehearth/data/biome/images/desert_story_normal.png",
            Climate::Arctic => "stonehearth/data/biome/images/arctic_story_normal.png",
        }
    }

    pub fn water_colors(self) -> ([u8; 3], [u8; 3]) {
        match self.climate {
            Climate::Temperate => ([78, 173, 214], [48, 129, 178]),
            Climate::Desert => ([74, 186, 198], [46, 138, 158]),
            Climate::Arctic => ([122, 190, 224], [74, 136, 184]),
        }
    }
}

//地图生成时可选的季节。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Season {
    Spring,
    Summer,
    Autumn,
    Winter,
}

impl Season {
    pub fn key(self) -> &'static str {
        match self {
            Season::Spring => "spring",
            Season::Summer => "summer",
            Season::Autumn => "autumn",
            Season::Winter => "winter",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Season::Spring => lang::tr("assets.palette.spring"),
            Season::Summer => lang::tr("assets.palette.summer"),
            Season::Autumn => lang::tr("assets.palette.autumn"),
            Season::Winter => lang::tr("assets.palette.winter"),
        }
    }

    pub const ALL: [Season; 4] = [Season::Spring, Season::Summer, Season::Autumn, Season::Winter];
}

//单个生态单个季节的地形材质色板（直接从 JSON 加载）
#[derive(Debug, Clone)]
pub struct BiomePalette {
    pub bedrock: [u8; 3],
    pub rock_layers: [[u8; 3]; 6],
    pub copper_ore: [u8; 3],
    pub tin_ore: [u8; 3],
    pub iron_ore: [u8; 3],
    pub silver_ore: [u8; 3],
    pub gold_ore: [u8; 3],
    pub coal: [u8; 3],
    pub minerals: Vec<[u8; 3]>,
    pub soil_light: [u8; 3],
    pub soil_dark: [u8; 3],
    pub dirt: [u8; 3],
    pub dirt_edge: [u8; 3],
    pub grass: [u8; 3],
    pub grass_edge_1: [u8; 3],
    pub grass_edge_2: [u8; 3],
    pub grass_hills: [u8; 3],
    pub grass_hills_edge_1: [u8; 3],
    pub grass_hills_edge_2: [u8; 3],
    pub water_shallow: [u8; 3],
    pub water_deep: [u8; 3],
}

// 单个生态的四季地形色板集合
#[derive(Debug, Clone)]
pub struct SeasonalPalettes {
    palettes: HashMap<Season, BiomePalette>,
}

impl SeasonalPalettes {
    pub fn get(&self, season: Season) -> &BiomePalette {
        self.palettes
            .get(&season)
            .or_else(|| self.palettes.get(&Season::Spring))
            .expect_text("assets.palette.least_s_spring_board")
    }
}

// 全部三大生态（温带/沙漠/极地）的完整四季色板库
#[derive(Debug, Clone)]
pub struct AllBiomePalettes {
    by_biome: HashMap<BiomeKind, SeasonalPalettes>,
}

impl AllBiomePalettes {
    pub fn get(&self, biome: BiomeKind, season: Season) -> &BiomePalette {
        self.by_biome
            .get(&biome)
            .or_else(|| self.by_biome.get(&BiomeKind::TEMPERATE))
            .expect_text("assets.palette.least_s_temperate_eco_paste")
            .get(season)
    }
}

#[derive(Debug, Deserialize)]
struct RawBiomeGen {
    palettes: HashMap<String, HashMap<String, String>>,
}

//各群系按自己的地形定义加载四季色板。
pub fn load_all_biome_palettes(vfs: &ModVfs, registry: &ModRegistry, biomes: &[crate::biomes::Biome],
    minerals: &[crate::vanilla::landmarks::Mineral]) -> Result<AllBiomePalettes> {
    let mut by_biome = HashMap::new();
    for biome in biomes {
        let sp = load_biome_palettes(vfs, registry, biome.kind, &biome.generation, minerals)?;
        by_biome.insert(biome.kind, sp);
    }
    Ok(AllBiomePalettes { by_biome })
}

fn load_biome_palettes(
    vfs: &ModVfs,
    registry: &ModRegistry,
    biome: BiomeKind,
    uri: &str,
    minerals: &[crate::vanilla::landmarks::Mineral],
) -> Result<SeasonalPalettes> {
    let doc = registry.load_merged_json(vfs, uri)?;
    let raw: RawBiomeGen = serde_json::from_value(doc).map_err(|source| AssetError::Json {
        uri: uri.to_string(),
        source,
    })?;
    let (water_shallow, water_deep) = biome.water_colors();

    let mut palettes = HashMap::new();
    for season in Season::ALL {
        let Some(map) = raw.palettes.get(season.key()) else {
            continue;
        };
        let pick = |k: &str| -> Result<[u8; 3]> {
            let hex = map
                .get(k)
                .ok_or_else(|| AssetError::NotFound(lang::trf("assets.palette.palette_field_missing", &[format_args!("{}", biome.key()), format_args!("{}", season.key()), format_args!("{}", k)])))?;
            parse_hex_rgb(hex)
        };

        let palette = BiomePalette {
            bedrock: pick("bedrock")?,
            rock_layers: [
                pick("rock_layer_1")?,
                pick("rock_layer_2")?,
                pick("rock_layer_3")?,
                pick("rock_layer_4")?,
                pick("rock_layer_5")?,
                pick("rock_layer_6")?,
            ],
            copper_ore: pick("copper_ore")?,
            tin_ore: pick("tin_ore")?,
            iron_ore: pick("iron_ore")?,
            silver_ore: pick("silver_ore")?,
            gold_ore: pick("gold_ore")?,
            coal: pick("coal")?,
            minerals: minerals.iter().map(|ore| match map.get(&ore.tag) {
                Some(color) => parse_hex_rgb(color),
                None => Ok(ore.color),
            }).collect::<Result<_>>()?,
            soil_light: pick("soil_light")?,
            soil_dark: pick("soil_dark")?,
            dirt: pick("dirt")?,
            dirt_edge: pick("dirt_edge_1")?,
            grass: pick("grass")?,
            grass_edge_1: pick("grass_edge_1")?,
            grass_edge_2: pick("grass_edge_2")?,
            grass_hills: pick("grass_hills")?,
            grass_hills_edge_1: pick("grass_hills_edge_1")?,
            grass_hills_edge_2: pick("grass_hills_edge_2")?,
            water_shallow: map.get("water_shallow").map(|s| parse_hex_rgb(s)).transpose()?.unwrap_or(water_shallow),
            water_deep: map.get("water_deep").map(|s| parse_hex_rgb(s)).transpose()?.unwrap_or(water_deep),
        };
        palettes.insert(season, palette);
    }

    if palettes.is_empty() {
        return Err(AssetError::NotFound(lang::trf("assets.palette.valid_season_palettes_included", &[format_args!("{}", biome.generation_json_path())])));
    }

    Ok(SeasonalPalettes { palettes })
}
