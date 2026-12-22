use sh_mod_api::{Call, CONTINUE, ERROR, handlers};

//格点插值使用欧氏余数，负坐标和零之间没有断层。
fn noise(seed: u32, x: i32, z: i32, size: i32) -> f32 {
    let hash = |u: i32, v: i32| {
        let mut n = (u as u32).wrapping_mul(0x9e3779b9) ^ (v as u32).wrapping_mul(0x85ebca6b) ^ seed;
        n = (n ^ (n >> 16)).wrapping_mul(0x7feb352d);
        n = (n ^ (n >> 15)).wrapping_mul(0x846ca68b);
        (n ^ (n >> 16)) as f32 / u32::MAX as f32
    };
    let blend = |p: i32| {
        let t = p.rem_euclid(size) as f32 / size as f32;
        t * t * (3.0 - 2.0 * t)
    };
    let (u, v) = (x.div_euclid(size), z.div_euclid(size));
    let tx = blend(x);
    let line = |row| hash(u, row) * (1.0 - tx) + hash(u + 1, row) * tx;
    line(v) * (1.0 - blend(z)) + line(v + 1) * blend(z)
}

//以城镇边缘为起点过渡到两层噪声山地，回调可由多个生成线程并发调用。
unsafe extern "C" fn uplands(ptr: *mut Call<'_>) -> i32 {
    let call = unsafe { &mut *ptr };
    let seed = call.input as u32;
    let [x0, z0, sea, top] = call.args;
    let Some(cols) = (unsafe { call.map_columns() }) else { return ERROR };
    for (i, c) in cols.iter_mut().enumerate() {
        if c.distance == 0 { continue; }
        let (x, z) = (x0 as i32 + (i % 64) as i32, z0 as i32 + (i / 64) as i32);
        let t = ((c.distance - 1) as f32 / 48.0).min(1.0);
        let high = sea as f32 + 2.0 + 23.0 * noise(seed, x, z, 96) + 5.0 * noise(seed, x, z, 24);
        c.height = ((1.0 - t) * c.edge as f32 + t * high).round().clamp(1.0, top as f32) as i32;
        c.surface = if c.height > sea as i32 + 20 { 15 } else { 12 };
        c.soil = 10;
        c.depth = 3;
        c.rock = 3;
    }
    CONTINUE
}

handlers!("uplands" => uplands);
