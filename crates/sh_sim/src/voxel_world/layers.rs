use super::{VoxelMaterial as Mat, VoxelWorld};
use ironvoxel::stream::{Column, ColumnSource, Landscape, REGION_SIZE, Stream};
use sh_assets::native::{NativeMods, Point, abi::{self, MapColumn}};
use std::{collections::HashMap, ffi::c_void, sync::{Arc, Mutex}};

type Columns = Arc<[Option<Column<Mat>>]>;
const SIDE: usize = REGION_SIZE as usize;
const _: () = assert!(SIDE == 64);

//只有已启用的地图提供者才持有边界采样和回调。跨线程保留库句柄直到生成结束。
pub(super) struct Layers {
    native: Arc<NativeMods>,
    biome: String,
    seed: u32,
    width: i32,
    depth: i32,
    sea: i32,
    top: i32,
    rim: Vec<i32>,
    cache: Mutex<HashMap<(i32, i32), Columns>>,
}

//生成阶段没有城镇写权限，只借出当前批次的列缓冲区。
unsafe extern "C" fn request(ctx: *mut c_void, op: u32, _: abi::Text<'_>, _: abi::Text<'_>, _: i64) -> i64 {
    if op == abi::MAP_COLUMNS { ctx as i64 } else { abi::INVALID }
}

impl Layers {
    //边界只取建图时的高度，避免给后台生成线程暴露可变的城镇数据。
    fn column(&self, x: i32, z: i32) -> MapColumn {
        let (u, v) = (x.clamp(0, self.width - 1), z.clamp(0, self.depth - 1));
        let edge = if z != v { 2 * u + i32::from(z > v) }
            else { 2 * (self.width + v) + i32::from(x > u) };
        MapColumn { distance: x.abs_diff(u).max(z.abs_diff(v)), edge: self.rim[edge as usize], ..Default::default() }
    }

    //漫步和镜头命中共享同一块缓存，越过区域边界时才需要向模组请求新列。
    fn height(&self, x: i32, z: i32) -> Option<i32> {
        let dx = x.rem_euclid(REGION_SIZE);
        let dz = z.rem_euclid(REGION_SIZE);
        match self.columns(x - dx, z - dz) {
            Ok(cols) => cols[dz as usize * SIDE + dx as usize].map(|c| c.height),
            Err(e) => { log::error!("{e}"); None }
        }
    }
}

impl ColumnSource<Mat> for Layers {
    //每批只跨一次模组边界，按清单顺序合并所有匹配当前群系的提供者。
    fn columns(&self, x: i32, z: i32) -> Result<Columns, String> {
        if let Some(cols) = self.cache.lock().unwrap().get(&(x, z)) { return Ok(cols.clone()); }
        let mut rows = (0..SIDE * SIDE).map(|i|
            self.column(x + (i % SIDE) as i32, z + (i / SIDE) as i32)).collect::<Vec<_>>();
        for hook in self.native.hooks(Point::MapColumns) {
            if !hook.def.subject.is_empty() && hook.def.subject != self.biome { continue; }
            let mut call = abi::Call::new(&self.biome, self.seed as f64);
            call.context = rows.as_mut_ptr().cast();
            call.service = Some(request);
            call.args = [x as f64, z as f64, self.sea as f64, self.top as f64];
            if hook.invoke(&mut call) != abi::CONTINUE { return Err(format!("地图图层回调失败 {}", hook.def.id)); }
        }
        let mut out = Vec::with_capacity(rows.len());
        for (i, c) in rows.into_iter().enumerate() {
            let (u,v) = (x + (i % SIDE) as i32, z + (i / SIDE) as i32);
            if (0..self.width).contains(&u) && (0..self.depth).contains(&v) {
                out.push(None);
                continue;
            }
            let [surface, soil, rock] = [c.surface, c.soil, c.rock].map(Mat::from_u8);
            if !(0..=self.top).contains(&c.height) || ![surface, soil, rock].iter().all(|m| m.is_solid()) {
                return Err(format!("地图图层在 ({u}, {v}) 提供了无效高度或材质"));
            }
            out.push(Some(Column { height: c.height, surface, soil, rock, depth: c.depth }));
        }
        let result: Columns = out.into();
        let mut cache = self.cache.lock().unwrap();
        if cache.len() >= 192 {
            let oldest = *cache.keys().max_by_key(|&&(u, v)| u.abs_diff(x).max(v.abs_diff(z))).unwrap();
            cache.remove(&oldest);
        }
        cache.insert((x, z), result.clone());
        Ok(result)
    }
}

impl VoxelWorld {
    //未声明地图图层时沿用原有地图边界，不创建额外区域或高度缓存。
    pub(crate) fn bind_map_layers(&mut self, native: Arc<NativeMods>, biome: &str, seed: u32) {
        if !native.hooks(Point::MapColumns).iter().any(|h| h.def.subject.is_empty() || h.def.subject == biome) { return; }
        let (width, depth) = (self.size_x(), self.size_z());
        let at = |x, z| self.surface_y(x, z).unwrap_or(0);
        let mut rim = Vec::with_capacity((width + depth) as usize * 2);
        for x in 0..width { rim.extend([at(x, 0), at(x, depth - 1)]); }
        for z in 0..depth { rim.extend([at(0, z), at(width - 1, z)]); }
        self.layers = Some(Arc::new(Layers { native, biome: biome.into(), seed, width, depth, rim,
            top: self.size_y() - 4, sea: self.water_level, cache: Mutex::default() }));
    }

    //只对接管该位置的图层开放漫步。
    pub fn layer_at(&self, x: i32, z: i32) -> bool {
        self.layers.is_some() && (x < 0 || z < 0 || x >= self.size_x() || z >= self.size_z())
    }

    //有提供者时镜头可以跟随外部图层。
    pub fn has_layers(&self) -> bool { self.layers.is_some() }

    //主地形优先，外部图层不覆盖原有列。
    pub fn landscape_y(&self, x: i32, z: i32) -> Option<i32> {
        if self.layer_at(x, z) { self.layers.as_ref()?.height(x, z) } else { self.surface_y(x, z) }
    }

    //漫步身体与脚底都读取同一份列高度。
    pub fn landscape_support(&self, x: i32, y: i32, z: i32) -> bool {
        if self.layer_at(x, z) { self.landscape_y(x, z).is_some_and(|h| y <= h) } else { self.is_solid_support(x, y, z) }
    }

    //每个视口按自己的预算装入模组区域。
    pub fn layer_stream(&self) -> Option<Stream<Mat>> {
        let source = self.layers.as_ref()?.clone();
        Some(Stream::new(Landscape { source, air: Mat::Air }))
    }
}
