use super::MATERIALS;
use glam::IVec3;
use ironvoxel::{
    CHUNK_SIZE, Chunk, MapId, cell_index,
    stream::{Edits, Page, RegionKey, RegionSource},
};
use ironvoxel_io::regions::RegionStore;

//井壁每转一周下降 64 格，分区边缘的高度由相同的角度函数决定。
fn ramp_top(angle: f32) -> i32 {
    18 - (angle.rem_euclid(std::f32::consts::TAU) * 64.0 / std::f32::consts::TAU) as i32
}

//只对实际落在井壁栈道上的起终点使用螺旋路标，手工改造后的路径仍逐格验证。
pub(super) fn on_ramp(feet: IVec3) -> bool {
    let (x, z) = (feet.x as f32, feet.z as f32);
    (56.0..=86.0).contains(&x.hypot(z))
        && (-2047..=19).contains(&feet.y)
        && (ramp_top(z.atan2(x)) + 1 - feet.y).rem_euclid(64) == 0
}

//各地图采用独立的生成规则和区域目录。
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
        if self.id > super::BELOW {
            return self.shaft(origin);
        }
        if origin.y < 0 { return Chunk::Uniform(3); }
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

    //用绝对高度生成连续的螺旋栈道。每圈下降一个区域，岩壁、石桥和中央石柱可跨分区。
    fn shaft(&self, origin: IVec3) -> Chunk<u8> {
        const FLOOR: i32 = -2048;
        let side = CHUNK_SIZE as i32;
        if origin.y < FLOOR { return Chunk::Uniform(3); }
        let radial = origin.x.unsigned_abs().max(origin.z.unsigned_abs());
        if radial > 112 && origin.y < 0 { return Chunk::Uniform(3); }
        let mut chunk = Chunk::Uniform(0);
        let phase = self.sample(self.id.0 as i32, 0) * std::f32::consts::TAU;
        for z in 0..CHUNK_SIZE {
            for x in 0..CHUNK_SIZE {
                let (wx, wz) = (origin.x + x as i32, origin.z + z as i32);
                let r = (wx as f32).hypot(wz as f32);
                let angle = (wz as f32).atan2(wx as f32);
                let ramp = ramp_top(angle);
                let ridge = self.sample(wx.div_euclid(5), wz.div_euclid(5));
                let wall = 76.0 + 6.0 * (angle * 7.0 + phase).sin() + 4.0 * ridge;
                let rim = 18 + (ridge * 4.0) as i32;
                for y in 0..side {
                    let h = origin.y + y;
                    if h > rim { break; }
                    let layer = (-h).rem_euclid(64);
                    let road = (ramp - h).rem_euclid(64);
                    let material = if h == FLOOR || r >= wall - (layer - 32).unsigned_abs() as f32 * 0.25 {
                        if h == rim { 1 } else if layer < 3 { 2 } else { 3 }
                    } else if (56.0..=86.0).contains(&r) && road <= 3 {
                        if road == 0 { 2 } else { 6 }
                    } else if h <= -14 && r < 8.0 + 0.22 * (layer - 24).abs() as f32 + ridge * 2.0 {
                        if layer == 14 { 5 } else { 4 }
                    } else if h <= -46 && (h + 47).rem_euclid(128) < 2 && wz.unsigned_abs() <= 3 && (0..=60).contains(&wx) {
                        6
                    } else {
                        continue;
                    };
                    chunk.replace(cell_index(x, y as usize, z), material);
                }
            }
        }
        chunk.pack_rows();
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
