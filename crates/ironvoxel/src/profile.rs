use serde::Serialize;

//同一线程内嵌套的计时会扣除子区间，其他工作线程单独统计。
#[derive(Default, Clone, Copy, Debug, Serialize)]
pub struct Stat {
    pub calls: u64,
    pub total_ns: u64,
    pub self_ns: u64,
    pub max_ns: u64,
}

impl Stat {
    //累计期间保留最慢一次调用。
    pub fn merge(&mut self, other: Self) {
        self.calls += other.calls;
        self.total_ns += other.total_ns;
        self.self_ns += other.self_ns;
        self.max_ns = self.max_ns.max(other.max_ns);
    }
}

//采样时统计实际驻留的区块、网格内存与主线程和显卡的耗时。
#[derive(Default, Clone, Copy, Debug, Serialize)]
pub struct TerrainStats {
    pub regions: usize,
    pub meshes: usize,
    pub buffer_bytes: u64,
    pub mesh_ms: f32,
    pub gpu_ms: Option<f32>,
}
