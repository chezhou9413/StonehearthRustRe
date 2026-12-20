use std::{collections::BTreeSet, num::NonZeroU16};
use serde::{Deserialize, Serialize};

//伸缩方向按局部体素给出，绘制偏移采用千分之一格，缩放采用万分之一格。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtensionAxis {
    pub direction: [i8; 3],
    pub turn: i16,
    pub lo: [i8; 3],
    pub hi: [i8; 3],
    pub model: Vec<String>,
    pub origin: [i16; 3],
    pub offset: [i16; 3],
    pub scale: NonZeroU16,
}

//桥面和绳梯参与寻路，传动轴连接齿轮箱，水管复用泵的水路与容量。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtensionKind { Bridge, Ladder, Fixture, Decoration, Axle, Pipe }

//可分段展开的设施，端点和根部替代模型跟随伸展状态。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Extension {
    pub kind: ExtensionKind,
    pub max_length: u8,
    pub axes: Vec<ExtensionAxis>,
    pub random: bool,
    pub end: Option<String>,
    pub opened: Option<String>,
}

impl Extension {
    //只允许单位轴向，防止重复或斜穿相邻区域。
    pub(super) fn valid(&self, vfs: &crate::vfs::ModVfs) -> bool {
        let mut directions = BTreeSet::new();
        (1..=64).contains(&self.max_length) && (1..=6).contains(&self.axes.len())
            && self.axes.iter().all(|axis| {
                axis.direction.iter().map(|d| i16::from(*d).abs()).sum::<i16>() == 1
                    && directions.insert(axis.direction) && axis.turn % 90 == 0
                    && (0..3).all(|i| (-16..=16).contains(&axis.lo[i]) && (axis.lo[i]..=16).contains(&axis.hi[i]))
                    && !axis.model.is_empty() && axis.model.iter().all(|name| name.rsplit_once('#')
                        .is_some_and(|(path, part)| !part.is_empty() && vfs.contains_file(path)))
            })
            && self.opened.iter().chain(&self.end).all(|key| vfs.contains_file(key))
    }
}
