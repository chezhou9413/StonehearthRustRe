use std::collections::BTreeMap;
use serde::{Deserialize, Serialize};
use crate::{defs::{ResourceCatalog, ResourceId}, vfs::ModVfs};

//家具与自然实体独立索引，同一树种的种子也可以是库存中的物品。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Actions {
    pub fixtures: BTreeMap<String, Vec<u16>>,
    pub landscape: BTreeMap<String, Vec<u16>>,
    pub options: Vec<Alter<ResourceId>>,
    pub effects: Vec<String>,
    pub recovery: [BTreeMap<ResourceId, Vec<(ResourceId, u16)>>; 3],
}

//工人动作由玩法定义指定，次数决定实际施工时间。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Motion {
    Fiddle, FiddleFrostfeast, Saw, LightFire, Chisel, Mine,
    #[serde(rename = "combat_1h_forehand")] Strike,
}

//原料均按实物编号匹配，雕刻结果在载入时检查是否可部署。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, bound(deserialize = "I: Deserialize<'de>"))]
pub struct Alter<I> {
    pub source: String,
    pub landscape: bool,
    pub label: String,
    pub icon: String,
    pub jobs: Vec<String>,
    pub work: Motion,
    pub actions: u8,
    pub keep: bool,
    pub auto: bool,
    pub effect: Option<String>,
    pub effect_index: Option<u16>,
    #[serde(default)] pub inputs: Vec<I>,
    pub stop: Option<String>,
    pub target: Option<String>,
    pub sculpture: Option<Sculpture>,
    pub music: Option<Music>,
    pub device: Option<super::devices::Device>,
    #[serde(default)] pub drops: Vec<Prize<I>>,
}

//毛坯可再次成为本轮结果，未完成前仍可取消和重派。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sculpture {
    pub model: String,
    pub actions: u8,
    pub repeat: u16,
    pub products: Vec<(String, u16)>,
}

//计时单位是游戏小时，权重和曲目顺序由包提供。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Music {
    pub hours: u16,
    pub volume: u8,
    pub tracks: Vec<String>,
}

//每一组独立决定件数，组内按权重有放回抽取。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prize<I> {
    pub rolls: [u8; 2],
    pub items: Vec<(I, u16)>,
}

impl Actions {
    //所有界面命令和特效都按固定加载顺序编号。
    pub(super) fn add(&mut self, raw: Alter<String>, resources: &ResourceCatalog, vfs: &ModVfs) -> Result<(), String> {
        let fixture = |key: &str| resources.find(key).is_some_and(|id| resources.get(id).meta.furniture.is_some());
        let resolve = |s: &str| resources.find(s).ok_or_else(|| format!("现场作业缺少物品 {s}"));
        let file = |path: &str| if vfs.contains_file(path) { Ok(()) } else { Err(format!("现场作业缺少资源 {path}")) };
        let index = u16::try_from(self.options.len()).map_err(|_| "现场作业数量超限")?;
        if raw.actions == 0 || raw.label.is_empty() || raw.source.is_empty()
            || !raw.landscape && !fixture(&raw.source)
            || raw.target.as_deref().is_some_and(|s| !fixture(s))
            || raw.landscape && raw.stop.is_none() && raw.target.is_none()
            || raw.stop.is_some() && !raw.landscape
            || raw.auto && raw.landscape {
            return Err(format!("现场作业 {} 的动作、对象或目标无效", raw.source));
        }
        file(&raw.icon)?;
        let effect_index = if let Some(path) = &raw.effect {
            file(path)?;
            let n = self.effects.iter().position(|p| p == path).unwrap_or_else(|| {
                self.effects.push(path.clone());
                self.effects.len() - 1
            });
            Some(n as u16)
        } else { None };
        if let Some(s) = &raw.sculpture {
            file(&s.model)?;
            if s.actions == 0 || s.products.is_empty() || s.products.len() > 256
                || s.products.iter().any(|(k, w)| *w == 0 || !fixture(k)) {
                return Err(format!("{} 的雕刻产物无效", raw.source));
            }
        }
        if let Some(m) = &raw.music {
            if m.hours == 0 || m.tracks.is_empty() || m.volume > 100 { return Err(format!("{} 的乐曲参数无效", raw.source)); }
            for path in &m.tracks { file(path)?; }
        }
        let inputs = raw.inputs.iter().map(|s| resolve(s)).collect::<Result<_, _>>()?;
        let mut drops = Vec::new();
        for prize in raw.drops {
            let [min, max] = prize.rolls;
            if min > max || max > 64 || prize.items.is_empty() || prize.items.len() > 4096
                || prize.items.iter().any(|(_, w)| *w == 0) {
                return Err(format!("{} 的礼品权重或抽取次数无效", raw.source));
            }
            let items = prize.items.iter().map(|(s, w)| resolve(s).map(|id| (id, *w))).collect::<Result<_, _>>()?;
            drops.push(Prize { rolls: prize.rolls, items });
        }
        let table = if raw.landscape { &mut self.landscape } else { &mut self.fixtures };
        table.entry(raw.source.clone()).or_default().push(index);
        self.options.push(Alter { source: raw.source, landscape: raw.landscape, label: raw.label,
            icon: raw.icon, jobs: raw.jobs, work: raw.work, actions: raw.actions, keep: raw.keep,
            auto: raw.auto, effect: raw.effect, effect_index, inputs, stop: raw.stop, target: raw.target,
            sculpture: raw.sculpture, music: raw.music, device: raw.device, drops });
        Ok(())
    }
}
