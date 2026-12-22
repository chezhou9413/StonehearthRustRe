use glam::IVec3;

//模型解码失败时由调用方附加资源路径与本地化说明。
#[derive(Debug)]
pub enum QbError {
    Size,
    Truncated,
}

type Result<T> = std::result::Result<T, QbError>;

const CODE_FLAG: u32 = 2;
const NEXT_SLICE_FLAG: u32 = 6;

//Qubicle 单个体素矩阵部件，颜色替换后的体素参与模型去重。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct QbMatrix {
    pub name: String,
    pub size: [u32; 3],
    pub pos: IVec3,
    //以 x + y * size_x + z * size_x * size_y 排列，RGBA 打包为 [r, g, b, a]，a == 0 表示空气
    pub voxels: Vec<[u8; 4]>,
}

impl QbMatrix {
    //局部坐标按模型文件中的行、层顺序读取。
    #[inline]
    pub fn get(&self, x: u32, y: u32, z: u32) -> [u8; 4] {
        let idx = (x + y * self.size[0] + z * self.size[0] * self.size[1]) as usize;
        self.voxels[idx]
    }
}

//Qubicle (.qb) 完整体素模型
#[derive(Debug, Clone)]
pub struct QbModel {
    pub version: u32,
    pub z_axis_right_handed: bool,
    pub matrices: Vec<QbMatrix>,
}

//解析 Qubicle 1.1 二进制格式
pub fn parse_qb(data: &[u8]) -> Result<QbModel> {
    let mut cur = ByteReader::new(data);
    let version = cur.read_u32()?;
    let color_format = cur.read_u32()?;
    let z_axis_orientation = cur.read_u32()?;
    let compressed = cur.read_u32()?;
    let _visibility_mask_encoded = cur.read_u32()?;
    let num_matrices = cur.read_u32()?;

    let mut matrices = Vec::with_capacity(num_matrices as usize);
    for _ in 0..num_matrices {
        let name_len = cur.read_u8()? as usize;
        let name_bytes = cur.read_slice(name_len)?;
        let name = String::from_utf8_lossy(name_bytes).to_string();

        let sx = cur.read_u32()?;
        let sy = cur.read_u32()?;
        let sz = cur.read_u32()?;
        let px = cur.read_i32()?;
        let py = cur.read_i32()?;
        let pz = cur.read_i32()?;

        let total =
            (sx as usize).checked_mul(sy as usize).and_then(|v| v.checked_mul(sz as usize)).ok_or(QbError::Size)?;

        let mut voxels = vec![[0u8; 4]; total];
        if compressed == 0 {
            for z in 0..sz {
                for y in 0..sy {
                    for x in 0..sx {
                        let raw = cur.read_u32()?;
                        let rgba = decode_color(raw, color_format);
                        if rgba[3] != 0 {
                            let idx = (x + y * sx + z * sx * sy) as usize;
                            voxels[idx] = rgba;
                        }
                    }
                }
            }
        } else {
            //解压 Qubicle RLE 切片编码
            for z in 0..sz {
                let mut slice_idx: usize = 0;
                loop {
                    let word = cur.read_u32()?;
                    if word == NEXT_SLICE_FLAG {
                        break;
                    } else if word == CODE_FLAG {
                        let count = cur.read_u32()? as usize;
                        let color_raw = cur.read_u32()?;
                        let rgba = decode_color(color_raw, color_format);
                        for _ in 0..count {
                            if slice_idx < (sx * sy) as usize && rgba[3] != 0 {
                                let x = (slice_idx as u32) % sx;
                                let y = (slice_idx as u32) / sx;
                                let idx = (x + y * sx + z * sx * sy) as usize;
                                voxels[idx] = rgba;
                            }
                            slice_idx += 1;
                        }
                    } else {
                        let rgba = decode_color(word, color_format);
                        if slice_idx < (sx * sy) as usize && rgba[3] != 0 {
                            let x = (slice_idx as u32) % sx;
                            let y = (slice_idx as u32) / sx;
                            let idx = (x + y * sx + z * sx * sy) as usize;
                            voxels[idx] = rgba;
                        }
                        slice_idx += 1;
                    }
                }
            }
        }

        matrices.push(QbMatrix { name, size: [sx, sy, sz], pos: IVec3::new(px, py, pz), voxels });
    }

    Ok(QbModel { version, z_axis_right_handed: z_axis_orientation == 1, matrices })
}

//解码小端 32 位体素颜色（注意 visMask 开启时 Alpha 通道非零即实体，非透明语义）
#[inline]
fn decode_color(raw: u32, color_format: u32) -> [u8; 4] {
    let b = raw.to_le_bytes();
    if b[3] == 0 {
        return [0, 0, 0, 0];
    }
    if color_format == 0 { [b[0], b[1], b[2], 255] } else { [b[2], b[1], b[0], 255] }
}

//顺序读取小端模型字段。
struct ByteReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> ByteReader<'a> {
    //从文件头开始读取。
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    //检查当前字段长度并推进游标。
    fn read_slice(&mut self, len: usize) -> Result<&'a [u8]> {
        if self.pos + len > self.data.len() {
            return Err(QbError::Truncated);
        }
        let s = &self.data[self.pos..self.pos + len];
        self.pos += len;
        Ok(s)
    }

    //读取单字节。
    fn read_u8(&mut self) -> Result<u8> {
        Ok(self.read_slice(1)?[0])
    }

    //读取无符号整数。
    fn read_u32(&mut self) -> Result<u32> {
        let bytes: [u8; 4] = self.read_slice(4)?.try_into().unwrap();
        Ok(u32::from_le_bytes(bytes))
    }

    //读取有符号偏移。
    fn read_i32(&mut self) -> Result<i32> {
        let bytes: [u8; 4] = self.read_slice(4)?.try_into().unwrap();
        Ok(i32::from_le_bytes(bytes))
    }
}
