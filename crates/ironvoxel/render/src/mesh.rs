use bytemuck::{Pod, Zeroable};
use glam::Vec3;
use std::ops::Range;
use wgpu::util::DeviceExt;

//体素通用渲染顶点格式
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct VoxelVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub color: [f32; 3],
    pub ao_spec: [f32; 2],
}

impl VoxelVertex {
    //描述着色器读取的属性和字节偏移。
    pub fn desc() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<VoxelVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute { offset: 0, shader_location: 0, format: wgpu::VertexFormat::Float32x3 },
                wgpu::VertexAttribute { offset: 12, shader_location: 1, format: wgpu::VertexFormat::Float32x3 },
                wgpu::VertexAttribute { offset: 24, shader_location: 2, format: wgpu::VertexFormat::Float32x3 },
                wgpu::VertexAttribute { offset: 36, shader_location: 3, format: wgpu::VertexFormat::Float32x2 },
            ],
        }
    }
}

//GPU 硬件实例化数据（顶点槽 1，每个实例一个 4x4 矩阵与染色/高亮）
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct InstanceRaw {
    pub model: [[f32; 4]; 4],
    pub tint: [f32; 4],
}

impl InstanceRaw {
    //描述着色器读取的属性和字节偏移。
    pub fn desc() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<InstanceRaw>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &[
                wgpu::VertexAttribute { offset: 0, shader_location: 4, format: wgpu::VertexFormat::Float32x4 },
                wgpu::VertexAttribute { offset: 16, shader_location: 5, format: wgpu::VertexFormat::Float32x4 },
                wgpu::VertexAttribute { offset: 32, shader_location: 6, format: wgpu::VertexFormat::Float32x4 },
                wgpu::VertexAttribute { offset: 48, shader_location: 7, format: wgpu::VertexFormat::Float32x4 },
                wgpu::VertexAttribute { offset: 64, shader_location: 8, format: wgpu::VertexFormat::Float32x4 },
            ],
        }
    }
}

//一批已生成的体素表面。
#[derive(Default)]
pub struct MeshData {
    pub vertices: Vec<VoxelVertex>,
    pub indices: Vec<u32>,
}

//模型的顶点、索引和可见范围。
pub struct GpuMesh {
    pub vertex_buffer: wgpu::Buffer,
    pub index_buffer: wgpu::Buffer,
    pub index_count: u32,
    //供视锥剔除、拾取与落地定位使用。
    pub model_min: Vec3,
    pub model_max: Vec3,
    pub model_height: f32,
}

impl GpuMesh {
    //静态模型只上传一次，保留紧凑的顶点和索引缓冲。
    pub fn upload(device: &wgpu::Device, data: &MeshData, label: &str) -> Self {
        Self::allocate(device, data, label, wgpu::BufferUsages::empty())
    }

    //地形和建筑需要在施工过程中写入，首次分配仍按实际网格大小申请。
    pub fn allocate(device: &wgpu::Device, data: &MeshData, label: &str, extra: wgpu::BufferUsages) -> Self {
        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(&format!("{label}_vb")),
            contents: bytemuck::cast_slice(&data.vertices),
            usage: wgpu::BufferUsages::VERTEX | extra,
        });
        let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(&format!("{label}_ib")),
            contents: bytemuck::cast_slice(&data.indices),
            usage: wgpu::BufferUsages::INDEX | extra,
        });
        let mut mesh = Self {
            vertex_buffer,
            index_buffer,
            index_count: 0,
            model_min: Vec3::ZERO,
            model_max: Vec3::ZERO,
            model_height: 0.0,
        };
        mesh.measure(data);
        mesh
    }

    //开挖和砌筑时复用已有显存，只有对应缓冲放不下时才扩容。
    pub fn update(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, data: &MeshData) {
        let write = |buffer: &mut wgpu::Buffer, bytes: &[u8]| {
            let size = bytes.len() as u64;
            if size > buffer.size() {
                *buffer = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("construction_mesh"),
                    size: size.next_power_of_two().min(device.limits().max_buffer_size),
                    usage: buffer.usage(),
                    mapped_at_creation: false,
                });
            }
            queue.write_buffer(buffer, 0, bytes);
        };
        write(&mut self.vertex_buffer, bytemuck::cast_slice(&data.vertices));
        write(&mut self.index_buffer, bytemuck::cast_slice(&data.indices));
        self.measure(data);
    }

    //裁剪范围和绘制数量始终取自本次几何数据，不能使用扩容后的缓冲长度。
    fn measure(&mut self, data: &MeshData) {
        let (mut min, mut max) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
        for vertex in &data.vertices {
            let point = Vec3::from_array(vertex.position);
            min = min.min(point);
            max = max.max(point);
        }
        if data.vertices.is_empty() {
            min = Vec3::ZERO;
            max = Vec3::ZERO;
        }
        self.index_count = data.indices.len() as u32;
        self.model_min = min;
        self.model_max = max;
        self.model_height = max.y - min.y;
    }
}

//实例范围和索引范围允许多个批次共用缓冲区。
pub struct InstancedDraw<'a> {
    pub mesh: &'a GpuMesh,
    pub instances: Range<u32>,
    pub indices: Range<u32>,
}

impl<'a> InstancedDraw<'a> {
    //默认绘制整个模型，建筑轮廓可以单独指定网格中的一段。
    pub fn new(mesh: &'a GpuMesh, instances: Range<u32>) -> Self {
        Self { mesh, instances, indices: 0..mesh.index_count }
    }
}

//按实例数量分配可重复写入的顶点缓冲。
pub fn create_instance_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("vulkan_instance_buffer"),
        size: (capacity * std::mem::size_of::<InstanceRaw>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}
