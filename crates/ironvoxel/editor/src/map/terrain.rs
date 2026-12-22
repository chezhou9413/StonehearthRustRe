use super::MATERIALS;
use glam::IVec3;
use ironvoxel::{
    CHUNK_SIZE, Chunk, MapId, cell_index,
    stream::{Edits, Page, RegionKey, RegionSource},
};
use ironvoxel_io::regions::RegionStore;

//同一世界的地表与地下采用不同的生成规则和独立的区域目录。
pub(super) struct Source {
    pub id: MapId,
    pub seed: u64,
    pub store: RegionStore,
    //试运行独立记录分区增量，卸载和重新加载都不接触原文件的写入路径。
    pub preview: Option<std::sync::Mutex<std::collections::BTreeMap<RegionKey, Edits<u8>>>>,
}

impl Source {
    //在整数格点上取值，远处的高度不依赖浮点世界坐标精度。
    fn sample(&self, x: i32, z: i32) -> f32 {
        let mut h =
            self.seed ^ (x as u64).wrapping_mul(0x9e3779b97f4a7c15) ^ (z as u64).wrapping_mul(0xc2b2ae3d27d4eb4f);
        h = (h ^ (h >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        h = (h ^ (h >> 27)).wrapping_mul(0x94d049bb133111eb);
        (h >> 40) as f32 / 16777216.0
    }

    //山谷用相邻四个格点插值，地下用连通走廊和岩柱，保持开顶以便观察。
    fn height(&self, x: i32, z: i32) -> i32 {
        if self.id != MapId::HOME {
            let pillar = x.rem_euclid(16) > 5 && z.rem_euclid(16) > 5;
            return if pillar && self.sample(x.div_euclid(16), z.div_euclid(16)) > 0.28 { 14 } else { 6 };
        }
        let blend = |n: i32| {
            let t = n.rem_euclid(24) as f32 / 24.0;
            t * t * (3.0 - 2.0 * t)
        };
        let (u, v) = (blend(x), blend(z));
        let (x, z) = (x.div_euclid(24), z.div_euclid(24));
        let row = |j| self.sample(x, j) * (1.0 - u) + self.sample(x + 1, j) * u;
        (7.0 + 20.0 * (row(z) * (1.0 - v) + row(z + 1) * v)).round() as i32
    }

    //区块按世界格坐标独立生成，不依赖相邻区域的完成顺序。
    fn chunk(&self, origin: IVec3) -> Chunk<u8> {
        if origin.y >= 32 {
            return Chunk::Uniform(0);
        }
        let mut chunk = Chunk::Uniform(0);
        for z in 0..CHUNK_SIZE {
            for x in 0..CHUNK_SIZE {
                let h = self.height(origin.x + x as i32, origin.z + z as i32) - origin.y;
                for y in 0..CHUNK_SIZE {
                    let depth = h - y as i32;
                    if depth < 0 {
                        break;
                    }
                    let material = match depth {
                        0 if self.id == MapId::HOME => 1,
                        0 if h > 6 => 4,
                        0..=3 => 2,
                        _ => 3,
                    };
                    chunk.replace(cell_index(x, y, z), material);
                }
            }
        }
        chunk.compact();
        chunk
    }
}

impl RegionSource<u8> for Source {
    //读取该区域持久化的体素增量，先核对调色板下标。
    fn load(&self, key: RegionKey) -> Result<Page<u8>, String> {
        let cached = match &self.preview {
            Some(data) => data.lock().map_err(|e| e.to_string())?.get(&key).cloned(),
            None => None,
        };
        let edits = match cached {
            Some(edits) => edits,
            None => self.store.edits::<Edits<u8>>(key)?.unwrap_or_default(),
        };
        if edits.values().any(|&id| id as usize >= MATERIALS.len()) {
            return Err(format!("区域 {:?} 使用了未知材质", key.0));
        }
        Page::generate(key, edits, |origin| self.chunk(origin))
    }

    //同一帧内对同一格的重复编辑只保存最后一个值。
    fn save(&self, key: RegionKey, edits: &Edits<u8>) -> Result<(), String> {
        if let Some(data) = &self.preview {
            data.lock().map_err(|e| e.to_string())?.insert(key, edits.clone());
            return Ok(());
        }
        self.store.write_edits(key, edits)
    }
}
