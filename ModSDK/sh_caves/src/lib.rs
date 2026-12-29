use sh_mod_api::*;

//同一地图种子和世界坐标必须得到相同候选顺序。
fn noise(mut n: u32) -> u32 {
    n ^= n >> 16;
    n = n.wrapping_mul(0x7feb352d);
    n ^= n >> 15;
    n.wrapping_mul(0x846ca68b) ^ (n >> 16)
}

//入口局部坐标系。前向指入山体，侧向沿山壁。
struct Slope<'a> {
    width: i32,
    surface: &'a [i32],
    water: &'a [i32],
    bottom: &'a [i32],
    x: i32,
    z: i32,
    dx: i32,
    dz: i32,
    seed: u32,
}

impl Slope<'_> {
    //搜索候选时已保留四周边界。
    fn index(&self, forward: i32, side: i32) -> usize {
        let x = self.x + self.dx * forward + self.dz * side;
        let z = self.z + self.dz * forward - self.dx * side;
        (z * self.width + x) as usize
    }

    //同时检查洞顶和地板，拒绝海底、悬空地层和已有水系。
    fn span(&self, out: &mut Vec<MapSpan>, d: i32, side: i32, y: i32, height: i32, site: u8, pool: bool) -> Option<()> {
        let i = self.index(d, side);
        let top = self.surface[i];
        let floor = y - if pool { 3 } else { 0 };
        if floor <= self.bottom[i] || self.water[i] > top || top - y < 3 { return None; }
        //浮岛和现有洞穴的底界可能在岸下陡升，池边也要留下完整的挡水层。
        let w = self.width as usize;
        if pool && [i - 1, i + 1, i - w, i + w].into_iter().any(|j| self.bottom[j] > floor) {
            return None;
        }
        let ceiling = if d == 0 { top + 1 } else { (y + height + 1).min(top - 1) };
        if ceiling < y + 4 { return None; }
        out.push(MapSpan {
            x: (i % self.width as usize) as u16, z: (i / self.width as usize) as u16, floor: floor as i16,
            ceiling: ceiling as i16, water: if pool { y as i16 } else { 0 },
            floor_material: if pool { 20 } else if d <= 3 { 15 } else { 4 },
            roof_material: 3, habitat: site, reserved: 0,
        });
        Some(())
    }

    //各层中心保留水池，两侧平台留给连接上下层的阶梯。
    fn chamber(&self, out: &mut Vec<MapSpan>, y: i32, level: i32) -> Option<()> {
        for d in 10..=22 {
            for side in -6i32..=6 {
                let r2 = (d - 16) * (d - 16) + side * side;
                let roll = noise(self.seed ^ self.index(d,side) as u32 ^ ((level as u32) << 24));
                if r2 > 56 && side.abs() != 6 { continue; }
                let pool = r2 <= 6;
                let site = if pool { if r2 == 0 || r2 == 4 && d == 18 { 4 } else { 0 } }
                    else if r2 == 9 && side == 0 { 3 }
                    else if r2 >= 16 && roll.is_multiple_of(23) && side.abs() < 6 { 1 } else { 0 };
                self.span(out, d, side, y, 8 - r2 / 15 + (roll % 2) as i32, site, pool)?;
            }
        }
        Some(())
    }

    //洞厅层高相差十三格，楼梯每步下降一格，材料和净高一起交付。
    fn plan(&self, out: &mut Vec<MapSpan>, base: i32) -> Option<()> {
        for d in 0..10 {
            for side in -1..=1 {
                self.span(out, d, side, base, 5, if d == 0 && side == 1 { 2 } else { 0 }, false)?;
            }
        }
        self.chamber(out, base, 0)?;
        for level in 1..=2 {
            let saved = out.len();
            let y = base - level * 13;
            let sign = if level == 1 { 1 } else { -1 };
            let stairs = (0..=12).all(|k| (7..=8).all(|s|
                self.span(out, 10 + k, sign * s, y + 13 - k, 4, 0, false).is_some()));
            if !stairs || self.chamber(out, y, level).is_none() {
                out.truncate(saved);
                break;
            }
        }
        Some(())
    }
}

//按悬崖外侧地面找入口，山脚和半山可各自成洞，彼此不切穿。
unsafe extern "C" fn tunnels(ptr: *mut Call<'_>) -> i32 {
    let call = unsafe { &*ptr };
    let Some(map) = (unsafe { call.map_spans() }) else { return ERROR };
    let (bottom, surface, water) = unsafe { map.columns() };
    let width = map.width as i32;
    let depth = map.depth as i32;
    let seed = call.input as u32;
    let mut selected = Vec::new();
    let mut out = Vec::new();
    let mut spans = Vec::new();
    let limit = (surface.len() / 16384).clamp(6, 96);
    for z in (26..depth-26).step_by(3) {
        for x in 26..width-26 {
            let key = noise(seed ^ ((map.origin_x + x) as u32).wrapping_mul(5119) ^ ((map.origin_z + z) as u32).wrapping_mul(65537));
            if key % 3 != 0 { continue; }
            for (dx, dz) in [(1,0),(-1,0),(0,1),(0,-1)] {
                let slope = Slope { width, surface, water, bottom, x, z, dx, dz, seed: key };
                let outside = slope.index(-1,0);
                let y = surface[outside];
                if y < 12 || water[outside] > 0 || surface[slope.index(0,0)] < y + 3
                    || surface[slope.index(16,0)] < y + 7 || surface[slope.index(22,0)] < y + 5 { continue; }
                if selected.iter().any(|&(a,b): &(i32,i32)| (a-x).abs().max((b-z).abs()) < 48) { break; }
                spans.clear();
                if slope.plan(&mut spans, y).is_none() { continue; }
                selected.push((x,z));
                out.append(&mut spans);
                break;
            }
            if selected.len() >= limit { break; }
        }
        if selected.len() >= limit { break; }
    }
    if !out.is_empty() && !unsafe { map.append(&out) } { return ERROR; }
    CONTINUE
}

handlers! { "tunnels" => tunnels }
