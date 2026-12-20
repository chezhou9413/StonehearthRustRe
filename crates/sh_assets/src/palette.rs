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
            Climate::Temperate => "温带草原",
            Climate::Desert => "干热沙漠",
            Climate::Arctic => "凛冬极地",
        }
    }

    pub fn story_phrase(self) -> &'static str {
        match self.climate {
            Climate::Temperate => "林木葱郁、溪谷蜿蜒的温带草原",
            Climate::Desert => "烈日灼沙、峡谷纵横的赤岩荒漠",
            Climate::Arctic => "银装素裹、雪峰矗立的凛冬极地",
        }
    }

    pub fn description(self) -> &'static str {
        match self.climate {
            Climate::Temperate => "四季分明，森林茂密且水源充沛，木材、浆果与可耕土地极为丰富，最适合稳健建城。",
            Climate::Desert => "暖红岩层与广袤沙原交错，矿产蕴藏丰富，草木稀疏但绿洲珍贵，考验仓储与农耕规划。",
            Climate::Arctic => "常年覆雪的冰川与玄武岩高地，默认以冬季开局，作物生长缓慢但矿石与松林储量丰厚。",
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
            (Climate::Temperate, Season::Spring) => "温和多雨的春雨季，作物与林木萌发生长，适合农耕起步。",
            (Climate::Temperate, Season::Summer) => "温暖晴朗的推荐开局季，日照充足、作物高产，适合稳健建城。",
            (Climate::Temperate, Season::Autumn) => "丰收金秋，秋雨与微风渐增，需要为寒冬储备口粮与柴火。",
            (Climate::Temperate, Season::Winter) => "降雪与严寒考验保暖与粮仓，需备好冬衣与室内暖炉。",
            (Climate::Desert, Season::Spring) => "短暂湿润的沙漠雨季（2个月），沙尘稀少，利好初期种植。",
            (Climate::Desert, Season::Summer) => "漫长酷热的沙暴季（4个月），频繁沙尘暴与高温炙烤。",
            (Climate::Desert, Season::Autumn) => "温和宜人的沙漠静季（4个月·推荐），沙暴稀少，最适合安营扎寨。",
            (Climate::Desert, Season::Winter) => "凉爽干燥的沙漠微寒季（2个月），夜晚微凉但白天晴朗。",
            (Climate::Arctic, Season::Spring) => "短暂融雪期（1个月），冰雪初融、雾霭频现，是抢种的窗口。",
            (Climate::Arctic, Season::Summer) => "极地短暂的温暖花季（3个月），抓紧采集与种植储备粮草。",
            (Climate::Arctic, Season::Autumn) => "骤降冰霜的入冬前奏（1个月），气温速降、风雪再临。",
            (Climate::Arctic, Season::Winter) => "长达 7 个月的凛冽极冬（推荐），暴风雪频发，考验北境生存与御寒。",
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
            Season::Spring => "春",
            Season::Summer => "夏",
            Season::Autumn => "秋",
            Season::Winter => "冬",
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
            .expect("至少存在春季生态色板")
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
            .expect("至少存在温带生态色板")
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
                .ok_or_else(|| AssetError::NotFound(format!("色板字段缺失: {}.{}.{}", biome.key(), season.key(), k)))?;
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
        return Err(AssetError::NotFound(format!(
            "{} 未包含有效季节色板",
            biome.generation_json_path()
        )));
    }

    Ok(SeasonalPalettes { palettes })
}
