use super::{MapMarks, MarkFace};

//用同一组实例数据分两次绘制地图标记，避免按格切换渲染状态。
pub struct MarkRenderer {
    buffer: wgpu::Buffer,
    capacity: usize,
    visible: wgpu::RenderPipeline,
    through: wgpu::RenderPipeline,
    split: u32,
    end: u32,
}

impl MarkRenderer {
    //标记与地形共用相机矩阵。
    pub fn new(
        device: &wgpu::Device,
        layout: &wgpu::PipelineLayout,
        format: wgpu::TextureFormat,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("map_marks"),
            source: wgpu::ShaderSource::Wgsl(include_str!("marks.wgsl").into()),
        });
        let pipeline = |compare| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("map_marks"),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("mark_vs"),
                    compilation_options: Default::default(),
                    buffers: &[wgpu::VertexBufferLayout {
                        array_stride: size_of::<MarkFace>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &wgpu::vertex_attr_array![
                            0 => Float32x3, 1 => Uint32, 2 => Float32x3, 3 => Uint32,
                            4 => Float32x3, 5 => Float32, 6 => Unorm8x4, 7 => Unorm8x4
                        ],
                    }],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("mark_fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    cull_mode: Some(wgpu::Face::Back),
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: false,
                    depth_compare: compare,
                    stencil: Default::default(),
                    bias: wgpu::DepthBiasState {
                        constant: -4,
                        slope_scale: -0.05,
                        clamp: 0.0,
                    },
                }),
                multisample: Default::default(),
                multiview: None,
                cache: None,
            })
        };
        Self {
            buffer: Self::buffer(device, 256),
            capacity: 256,
            split: 0,
            end: 0,
            visible: pipeline(wgpu::CompareFunction::LessEqual),
            //同一片半透明面只混合一次，淡色仅保留在确实被挡住的像素上。
            through: pipeline(wgpu::CompareFunction::Greater),
        }
    }

    //实例缓冲按实际需要扩容。
    fn buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("map_mark_instances"),
            size: (capacity * size_of::<MarkFace>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    //合并同类面并返回本帧实际绘制批数。
    pub fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        marks: &MapMarks,
    ) -> usize {
        self.split = marks.through.len() as u32;
        self.end = self.split + marks.visible.len() as u32;
        if self.end as usize > self.capacity {
            self.capacity = (self.end as usize).next_power_of_two();
            self.buffer = Self::buffer(device, self.capacity);
        }
        if !marks.through.is_empty() {
            queue.write_buffer(&self.buffer, 0, bytemuck::cast_slice(&marks.through));
        }
        if !marks.visible.is_empty() {
            let offset = (marks.through.len() * size_of::<MarkFace>()) as u64;
            queue.write_buffer(&self.buffer, offset, bytemuck::cast_slice(&marks.visible));
        }
        usize::from(self.split > 0) + usize::from(self.end > self.split)
    }

    //先画被遮挡的淡色部分，再画深度测试通过的外壳。
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, frame: &wgpu::BindGroup) {
        if self.end == 0 {
            return;
        }
        pass.set_bind_group(0, frame, &[]);
        pass.set_vertex_buffer(0, self.buffer.slice(..));
        if self.split > 0 {
            pass.set_pipeline(&self.through);
            pass.draw(0..6, 0..self.split);
        }
        if self.end > self.split {
            pass.set_pipeline(&self.visible);
            pass.draw(0..6, self.split..self.end);
        }
    }
}
