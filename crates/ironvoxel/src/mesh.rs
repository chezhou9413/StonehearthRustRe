use crate::{CHUNK_SIZE, Chunk};
use glam::{IVec3, Vec3};

//每侧多一格，供面剔除和角点遮蔽跨区块采样。
pub const SAMPLE_SIDE: usize = CHUNK_SIZE + 2;

//连续的区块快照，允许调用方在建网格前裁切局部视图。
pub struct ChunkSamples<T> {
    pub cells: [T; SAMPLE_SIDE * SAMPLE_SIDE * SAMPLE_SIDE],
}

impl<T: Copy + Eq> ChunkSamples<T> {
    //区块内沿 X 整行复制，只有外圈通过区块局部坐标查询相邻数据。
    pub fn from_chunk(chunk: &Chunk<T>, border: impl Fn(i32, i32, i32) -> T) -> Self {
        let mut cells = [chunk.get(0, 0, 0); SAMPLE_SIDE * SAMPLE_SIDE * SAMPLE_SIDE];
        let inner = 0..CHUNK_SIZE as i32;
        for (i, row) in cells.chunks_exact_mut(SAMPLE_SIDE).enumerate() {
            let y = (i / SAMPLE_SIDE) as i32 - 1;
            let z = (i % SAMPLE_SIDE) as i32 - 1;
            if inner.contains(&y) && inner.contains(&z) {
                chunk.fill_row(y as usize, z as usize, &mut row[1..=CHUNK_SIZE]);
                row[0] = border(-1, y, z);
                row[SAMPLE_SIDE - 1] = border(CHUNK_SIZE as i32, y, z);
            } else {
                for (x, value) in row.iter_mut().enumerate() {
                    *value = border(x as i32 - 1, y, z);
                }
            }
        }
        Self { cells }
    }

    //坐标范围从 -1 到区块边长，包含两端的邻格。
    #[inline]
    pub fn get(&self, x: i32, y: i32, z: i32) -> T {
        self.cells[((y + 1) as usize * SAMPLE_SIDE + (z + 1) as usize) * SAMPLE_SIDE + (x + 1) as usize]
    }
}

//立方体面的角点绕序和环境遮蔽采样方向。
pub struct FaceDef {
    pub normal: [i32; 3],
    corners: [[usize; 3]; 4],
    pub u_axis: [i32; 3],
    pub v_axis: [i32; 3],
    pub uv_signs: [(i32, i32); 4],
}

pub const FACES: [FaceDef; 6] = [
    //+Y 顶面
    FaceDef {
        normal: [0, 1, 0],
        corners: [[0, 1, 1], [1, 1, 1], [1, 1, 0], [0, 1, 0]],
        u_axis: [1, 0, 0],
        v_axis: [0, 0, 1],
        uv_signs: [(-1, 1), (1, 1), (1, -1), (-1, -1)],
    },
    //-Y 底面
    FaceDef {
        normal: [0, -1, 0],
        corners: [[0, 0, 0], [1, 0, 0], [1, 0, 1], [0, 0, 1]],
        u_axis: [1, 0, 0],
        v_axis: [0, 0, 1],
        uv_signs: [(-1, -1), (1, -1), (1, 1), (-1, 1)],
    },
    //+X 右面
    FaceDef {
        normal: [1, 0, 0],
        corners: [[1, 0, 1], [1, 0, 0], [1, 1, 0], [1, 1, 1]],
        u_axis: [0, 1, 0],
        v_axis: [0, 0, 1],
        uv_signs: [(-1, 1), (-1, -1), (1, -1), (1, 1)],
    },
    //-X 左面
    FaceDef {
        normal: [-1, 0, 0],
        corners: [[0, 0, 0], [0, 0, 1], [0, 1, 1], [0, 1, 0]],
        u_axis: [0, 1, 0],
        v_axis: [0, 0, 1],
        uv_signs: [(-1, -1), (-1, 1), (1, 1), (1, -1)],
    },
    //+Z 前面
    FaceDef {
        normal: [0, 0, 1],
        corners: [[0, 0, 1], [1, 0, 1], [1, 1, 1], [0, 1, 1]],
        u_axis: [1, 0, 0],
        v_axis: [0, 1, 0],
        uv_signs: [(-1, -1), (1, -1), (1, 1), (-1, 1)],
    },
    //-Z 背面
    FaceDef {
        normal: [0, 0, -1],
        corners: [[1, 0, 0], [0, 0, 0], [0, 1, 0], [1, 1, 0]],
        u_axis: [1, 0, 0],
        v_axis: [0, 1, 0],
        uv_signs: [(1, -1), (-1, -1), (-1, 1), (1, 1)],
    },
];

impl FaceDef {
    //由包围盒两端取出当前面的四个顶点，保持朝外绕序。
    #[inline]
    pub fn positions(&self, min: Vec3, max: Vec3) -> [[f32; 3]; 4] {
        let bounds = [min, max];
        self.corners.map(|[x, y, z]| [bounds[x].x, bounds[y].y, bounds[z].z])
    }

    //相对面外侧的邻格采样，按顶点顺序返回四角遮蔽等级。
    #[inline]
    pub fn ao_levels(&self, filled: impl Fn(IVec3) -> bool) -> [u8; 4] {
        let u = IVec3::from_array(self.u_axis);
        let v = IVec3::from_array(self.v_axis);
        self.uv_signs.map(|(su, sv)| {
            let a = u * su;
            let b = v * sv;
            compute_ao_level(filled(a), filled(b), filled(a + b))
        })
    }
}

//两条相邻边均被遮挡时，对角格不再影响遮蔽等级。
#[inline]
pub fn compute_ao_level(side1: bool, side2: bool, corner: bool) -> u8 {
    if side1 && side2 { 3 } else { (side1 as u8) + (side2 as u8) + (corner as u8) }
}

//按顶点亮度选择四边形对角线，避免两个三角形插值出明显的阴影接缝。
#[inline]
pub fn quad_indices(base: u32, light: [f32; 4]) -> [u32; 6] {
    if light[0] + light[2] < light[1] + light[3] {
        [base + 1, base + 2, base + 3, base + 1, base + 3, base]
    } else {
        [base, base + 1, base + 2, base, base + 2, base + 3]
    }
}

//扫描区块六个方向。采样返回 None 时跳过该面，只合并允许合并且值相同的面。
//输出矩形的起点是区块局部坐标，跨度沿世界坐标轴排列。
pub fn greedy_mesh<T: Copy + Eq>(
    face_at: impl Fn(&FaceDef, [i32; 3]) -> Option<T>,
    can_merge: impl Fn(&FaceDef, T) -> bool,
    mut emit: impl FnMut(&FaceDef, [i32; 3], [f32; 3], T),
) {
    //沿三个轴扫描六个面。
    const SWEEPS: [(usize, usize, usize, usize); 6] = [
        (0, 1, 0, 2), //+Y
        (1, 1, 0, 2), //-Y
        (2, 0, 1, 2), //+X
        (3, 0, 1, 2), //-X
        (4, 2, 0, 1), //+Z
        (5, 2, 0, 1), //-Z
    ];

    let mut mask = [None::<T>; CHUNK_SIZE * CHUNK_SIZE];

    for (face_idx, d_axis, u_axis, v_axis) in SWEEPS {
        let face = &FACES[face_idx];

        for slice in 0..CHUNK_SIZE {
            //每个切片复用同一块可见面掩码。
            for v in 0..CHUNK_SIZE {
                for u in 0..CHUNK_SIZE {
                    let mut l = [0i32; 3];
                    l[d_axis] = slice as i32;
                    l[u_axis] = u as i32;
                    l[v_axis] = v as i32;

                    mask[u + v * CHUNK_SIZE] = face_at(face, l);
                }
            }

            //先沿行扩展，再向下合并完整且相同的行段。
            for v in 0..CHUNK_SIZE {
                let mut u = 0;
                while u < CHUNK_SIZE {
                    let Some(cell) = mask[u + v * CHUNK_SIZE] else {
                        u += 1;
                        continue;
                    };

                    let mut w = 1usize;
                    let mut h = 1usize;
                    if can_merge(face, cell) {
                        while u + w < CHUNK_SIZE && mask[(u + w) + v * CHUNK_SIZE] == Some(cell) {
                            w += 1;
                        }
                        'height: while v + h < CHUNK_SIZE {
                            for du in 0..w {
                                if mask[(u + du) + (v + h) * CHUNK_SIZE] != Some(cell) {
                                    break 'height;
                                }
                            }
                            h += 1;
                        }
                    }

                    for dv in 0..h {
                        for du in 0..w {
                            mask[(u + du) + (v + dv) * CHUNK_SIZE] = None;
                        }
                    }

                    let mut l = [0i32; 3];
                    l[d_axis] = slice as i32;
                    l[u_axis] = u as i32;
                    l[v_axis] = v as i32;
                    let mut span = [1.0f32; 3];
                    span[u_axis] = w as f32;
                    span[v_axis] = h as f32;

                    emit(face, l, span, cell);
                    u += w;
                }
            }
        }
    }
}
