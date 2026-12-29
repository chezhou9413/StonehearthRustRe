use crate::{defs::ResourceCatalog, error::{AssetError, Result}, vfs::ModVfs, manifest::ModRegistry};
use serde::{Deserialize, Serialize};

//坐标锚点是家具模型包围盒中的相对位置，半径与各装饰尺寸用世界格表示。
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Decoration {
    pub anchor: [f32; 3],
    pub half_extent: [f32; 3],
    pub themes: Vec<Theme>,
}

//底床轮廓为低分辨率高度图，颜色从底部向顶部插值。
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Theme {
    pub name: String,
    pub weight: u16,
    pub bed: Option<Bed>,
    pub layers: Vec<Layer>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Bed {
    pub height: f32,
    pub relief: f32,
    pub colors: [[u8; 3]; 2],
    pub profile: Vec<Vec<u8>>,
}

#[derive(Debug, Default, Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Motion { #[default] Fixed, Sway, Swim, Patrol }

//高度按底床到容器顶部的相对比例填写，速度为弧度每秒。
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Layer {
    pub models: Vec<String>,
    pub count: u8,
    pub size: [f32; 2],
    #[serde(default)]
    pub altitude: [f32; 2],
    #[serde(default)]
    pub motion: Motion,
    #[serde(default)]
    pub speed: f32,
    #[serde(default)]
    pub glow: f32,
}

impl Decoration {
    //按实物编号选定主题，搬迁和读档不重新抽取。
    pub fn theme(&self, id: u32) -> &Theme {
        let roll = (id.wrapping_mul(2654435761) ^ (id >> 9)) as u64;
        let sum: u64 = self.themes.iter().map(|t| u64::from(t.weight)).sum();
        let mut index = (roll * sum) >> 32;
        self.themes.iter().find(|theme| {
            if index < theme.weight.into() { return true; }
            index -= u64::from(theme.weight);
            false
        }).unwrap()
    }

    //拒绝非家具、越界尺寸和不存在的模型，避免渲染时解析失败。
    pub(crate) fn bind(&mut self, uri: &str, resources: &ResourceCatalog, vfs: &ModVfs, registry: &ModRegistry) -> Result<()> {
        let invalid = |key| AssetError::Definition(format!("{uri} 的局部装饰配置 {key} 无效"));
        if !resources.find(uri).is_some_and(|i| resources.get(i).meta.furniture.is_some())
            || !(1..=32).contains(&self.themes.len()) || self.anchor.iter().any(|v| !(0.0..=1.0).contains(v))
            || self.half_extent.iter().any(|v| !(0.02..=32.0).contains(v)) { return Err(invalid("bounds")); }
        let max = self.half_extent.into_iter().fold(f32::INFINITY, f32::min) * 2.0;
        for theme in &mut self.themes {
            if theme.weight == 0 || theme.name.is_empty() || theme.layers.iter().map(|l| u32::from(l.count)).sum::<u32>() > 128 {
                return Err(invalid("theme"));
            }
            if let Some(bed) = &theme.bed
                && (!(0.001..max).contains(&bed.height) || !(0.0..max - bed.height).contains(&bed.relief)
                    || !(1..=32).contains(&bed.profile.len()) || !(1..=32).contains(&bed.profile[0].len())
                    || bed.profile.iter().any(|r| r.len() != bed.profile[0].len())) { return Err(invalid("bed")); }
            for layer in &mut theme.layers {
                if layer.count == 0 || !(1..=64).contains(&layer.models.len())
                    || !(0.001..=max).contains(&layer.size[0]) || !(layer.size[0]..=max).contains(&layer.size[1])
                    || !(0.0..=1.0).contains(&layer.altitude[0]) || !(layer.altitude[0]..=1.0).contains(&layer.altitude[1])
                    || !(0.0..=20.0).contains(&layer.speed) || !(0.0..=1.0).contains(&layer.glow) {
                    return Err(invalid("layer"));
                }
                for path in &mut layer.models {
                    *path = registry.resolve_uri(path, "")?;
                    if !path.ends_with(".qb") || !vfs.contains_file(path) {
                        return Err(AssetError::Definition(format!("{uri} 的装饰模型不存在，{path}")));
                    }
                }
            }
        }
        Ok(())
    }
}
