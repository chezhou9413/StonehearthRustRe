use serde::{Deserialize, Serialize};

use super::PlayerId;

const WORDS: usize = crate::MAX_TOWNS / u64::BITS as usize;

//按玩家编号分段，广播、公告和天气提醒共用同一套成员运算。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "PlayerBits", into = "PlayerBits")]
pub struct PlayerSet([u64; WORDS]);

impl PlayerSet {
    pub const ALL: Self = Self([u64::MAX; WORDS]);

    //只给指定玩家发送。
    pub fn single(id: PlayerId) -> Self {
        let mut players = Self::default();
        players.insert(id);
        players
    }

    //定位编号所在的字和位。
    fn bit(id: PlayerId) -> (usize, u64) {
        (id as usize / 64, 1u64 << (id % 64))
    }

    //检查玩家是否在集合内。
    pub fn contains(self, id: PlayerId) -> bool {
        let (word, bit) = Self::bit(id);
        self.0[word] & bit != 0
    }

    //加入玩家。
    pub fn insert(&mut self, id: PlayerId) {
        let (word, bit) = Self::bit(id);
        self.0[word] |= bit;
    }

    //移除玩家。
    pub fn remove(&mut self, id: PlayerId) {
        let (word, bit) = Self::bit(id);
        self.0[word] &= !bit;
    }

    //检查是否还有接收者。
    pub fn is_empty(self) -> bool {
        self.0 == [0; WORDS]
    }

    //取两组共有的玩家。
    pub fn intersection(self, other: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] & other.0[i]))
    }

    //从待同步组移走本轮已发送的玩家。
    pub fn exclude(&mut self, other: Self) {
        for (word, mask) in self.0.iter_mut().zip(other.0) { *word &= !mask; }
    }

    //合并同步进度相同的玩家。
    pub fn extend(&mut self, other: Self) {
        for (word, mask) in self.0.iter_mut().zip(other.0) { *word |= mask; }
    }
}

//常规房间的公告只需保存一个数字，大房间用完整位集。
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum PlayerBits {
    Compact(u64),
    Full([u64; WORDS]),
}

impl From<PlayerBits> for PlayerSet {
    //展开存档或网络中的成员记录。
    fn from(bits: PlayerBits) -> Self {
        match bits {
            PlayerBits::Compact(word) => Self([word, 0, 0, 0]),
            PlayerBits::Full(words) => Self(words),
        }
    }
}

impl From<PlayerSet> for PlayerBits {
    //仅在有高位玩家时写出多段数据。
    fn from(set: PlayerSet) -> Self {
        match set.0 {
            [word, 0, 0, 0] => Self::Compact(word),
            words => Self::Full(words),
        }
    }
}
