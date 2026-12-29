use super::{CHUNK_SIZE, VanillaWorldBlueprint, VoxelChunk, VoxelMaterial, map_hooks::Generator};
use glam::IVec2;
use sh_assets::{defs::ResourceCatalog, map_options::MapSettings, native::{Point, abi::{self, MapSpan, SpanMap}}};
use std::ffi::c_void;

//宿主只复制区间。所有插件交付完毕后统一检查相邻关系。
struct Batch {
    limit: usize,
    spans: Vec<MapSpan>,
    refused: bool,
}

unsafe extern "C" fn append(ctx: *mut c_void, ptr: *const MapSpan, count: usize) -> i32 {
    let batch = unsafe { &mut *ctx.cast::<Batch>() };
    if count > batch.limit - batch.spans.len() || ptr.is_null() {
        batch.refused = true;
        return 0;
    }
    batch.spans.extend_from_slice(unsafe { std::slice::from_raw_parts(ptr, count) });
    1
}

//按 z、x、地板高度排好，区块并行生成时只读连续切片。
#[derive(Default)]
pub(super) struct Plan {
    width: usize,
    offsets: Vec<u32>,
    spans: Vec<MapSpan>,
}

impl Plan {
    //使用落点对应的实际高度，水面与地层厚度已包含前置模组修正。
    pub fn build(bp: &VanillaWorldBlueprint, resources: &ResourceCatalog, options: &MapSettings, origin: IVec2,
        width: usize, surface: &[i32], water: &[i32], openings: &[i32]) -> Result<Self, String> {
        if !resources.native.hooks(Point::MapSpans).iter().any(|h|
            h.def.subject.is_empty() || h.def.subject == bp.biome_id) { return Ok(Self::default()); }
        let depth = surface.len() / width;
        let bottom: Vec<i32> = surface.iter().enumerate().map(|(i, &top)| {
            let wx = origin.x + (i % width) as i32;
            let wz = origin.y + (i / width) as i32;
            let bed = if bp.is_cavern() { 0 } else { (top + 1 - i32::from(bp.thickness_at(wx, wz))).max(0) };
            bed.max(openings.get(i).copied().unwrap_or_default())
        }).collect();
        let mut batch = Batch { limit: (surface.len() * 4).min(4_000_000), spans: Vec::new(), refused: false };
        let mut map = SpanMap {
            width: width as u32, depth: depth as u32, origin_x: origin.x, origin_z: origin.y,
            surface: surface.as_ptr(), water: water.as_ptr(), bottom: bottom.as_ptr(),
            context: std::ptr::from_mut(&mut batch).cast(), submit: append,
        };
        let generator = Generator::new(resources, &bp.biome_id, bp.seed, options)?;
        generator.invoke(Point::MapSpans, abi::MAP_SPANS, std::ptr::from_mut(&mut map).cast(),
            [width as f64, depth as f64, origin.x as f64, origin.y as f64])?;
        if batch.refused { return Err(format!("{} 的地图区间提交失败，上限 {} 段", bp.biome_id, batch.limit)); }
        if batch.spans.is_empty() { return Ok(Self::default()); }

        batch.spans.sort_unstable_by_key(|s| (s.z, s.x, s.floor));
        let mut plan = Self { width, offsets: vec![0; surface.len() + 1], spans: batch.spans };
        let mut last = None;
        let mut count = 0;
        for s in &plan.spans {
            let (x, z) = (s.x as usize, s.z as usize);
            let invalid = |why| format!("{} 的地图区间 ({x}, {z}) 地板 {} 顶板 {} 无效，{why}", bp.biome_id, s.floor, s.ceiling);
            if x < 2 || z < 2 || x + 2 >= width || z + 2 >= depth { return Err(invalid("超出地图内部边界")); }
            let i = x + z * width;
            let (lo, hi) = (i32::from(s.floor), i32::from(s.ceiling));
            let entrance = hi == surface[i] + 1;
            let material = |v| matches!(v, 0 | 2..=17 | 20..=26);
            if !material(s.floor_material) || !material(s.roof_material) || s.reserved != 0 || s.habitat > 4 {
                return Err(invalid("材质或生态标记无效"));
            }
            if lo <= bottom[i] || hi - lo < 4 || !entrance && hi >= surface[i] {
                return Err(invalid("地板、净高或顶板厚度不足"));
            }
            if (s.water != 0 && (s.water <= s.floor || s.water >= s.ceiling - 1))
                || entrance && water[i] > surface[i] || s.habitat == 4 && s.water == 0
                || matches!(s.habitat, 1..=3) && s.water > 0 || s.habitat == 2 && !entrance {
                return Err(invalid("水深或生境不符合区间"));
            }
            if let Some((j, previous)) = last && i == j {
                if lo < previous { return Err(invalid("多层区间重叠")); }
                count += 1;
            } else { count = 1; }
            if count > 8 { return Err(invalid("每列最多八层")); }
            last = Some((i, hi));
            plan.offsets[i + 1] += 1;
        }
        for i in 1..plan.offsets.len() { plan.offsets[i] += plan.offsets[i - 1]; }
        plan.validate_links(surface, water, &bottom).map_err(|e| format!("{} · {e}", bp.biome_id))?;
        Ok(plan)
    }

    //逐连通分量检查通道、池岸和入口。相邻台阶最多相差一格。
    fn validate_links(&self, surface: &[i32], water: &[i32], bottom: &[i32]) -> Result<(), String> {
        let mut visited = vec![false; self.spans.len()];
        let mut todo = Vec::new();
        for (start, first) in self.spans.iter().enumerate() {
            if visited[start] { continue; }
            let mut exit = false;
            visited[start] = true;
            todo.push(start);
            while let Some(at) = todo.pop() {
                let s = self.spans[at];
                let i = s.x as usize + s.z as usize * self.width;
                let level = s.floor.max(s.water);
                let mut bank = false;
                for j in [i - 1, i + 1, i - self.width, i + self.width] {
                    if s.water > 0 && (surface[j] < i32::from(s.water) || bottom[j] > i32::from(s.floor)) {
                        return Err(format!("水池在 ({}, {}) 与地图外部连通", s.x, s.z));
                    }
                    if i32::from(s.ceiling) == surface[i] + 1 && surface[j].abs_diff(i32::from(s.floor)) <= 1
                        && water[j] <= surface[j] && self.range(j).all(|k| i32::from(self.spans[k].ceiling) <= surface[j]) { exit = true; }
                    for k in self.range(j) {
                        let other = self.spans[k];
                        if s.water > 0 && other.floor < s.water && other.ceiling > s.floor + 1 && s.water != other.water {
                            return Err(format!("水池在 ({}, {}) 存在漏水边界", s.x, s.z));
                        }
                        let adjacent = other.floor.max(other.water);
                        if level.abs_diff(adjacent) > 1 || s.ceiling.min(other.ceiling) - level.max(adjacent) < 3 { continue; }
                        bank |= other.water != 0;
                        if !visited[k] { visited[k] = true; todo.push(k); }
                    }
                }
                if s.habitat == 3 && !bank { return Err(format!("池边标记 ({}, {}) 不邻水", s.x, s.z)); }
            }
            if !exit { return Err(format!("洞厅 ({}, {}, {}) 无可通行的地表入口", first.x, first.floor, first.z)); }
        }
        Ok(())
    }

    #[inline]
    fn range(&self, i: usize) -> std::ops::Range<usize> {
        self.offsets[i] as usize..self.offsets[i + 1] as usize
    }

    //在压缩区块和建立寻路缓存前切出空腔，保留区间外的地层。
    #[inline]
    pub fn carve(&self, chunk: &mut VoxelChunk, i: usize, x: usize, z: usize, base: i32, top: i32) {
        if self.spans.is_empty() { return; }
        for s in &self.spans[self.range(i)] {
            let (lo, hi) = (i32::from(s.floor), i32::from(s.ceiling));
            let end = hi.min(top).min(base + CHUNK_SIZE as i32 - 1);
            for y in lo.max(base)..=end {
                let material = if y == lo { s.floor_material } else if y == hi { s.roof_material } else { 0 };
                if material == 0 && (y == lo || y == hi) { continue; }
                let mat = if material != 0 { VoxelMaterial::from_u8(material) }
                    else if y == i32::from(s.water) { VoxelMaterial::WaterShallow }
                    else if y < i32::from(s.water) { VoxelMaterial::WaterDeep }
                    else { VoxelMaterial::Air };
                chunk.set_local(x, (y - base) as usize, z, mat);
            }
        }
    }

    //入口下移地表缓存。只有带生态标记的格子交给新局布置。
    pub fn finish(mut self, surface: &mut [i32]) -> Vec<MapSpan> {
        self.spans.retain(|s| {
            let i = s.x as usize + s.z as usize * self.width;
            if i32::from(s.ceiling) > surface[i] { surface[i] = i32::from(s.floor); }
            s.habitat != 0
        });
        self.spans
    }
}
