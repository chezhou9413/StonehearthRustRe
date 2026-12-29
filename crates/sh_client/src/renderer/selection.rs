use super::{GpuMesh, InstancedDraw};
use crate::mesh::{InstanceRaw, VoxelVertex};
use crate::ui::SelectedTarget;
use glam::{Mat4, Vec2, Vec4};

//悬停和主动选择各保留一个引用，相同实体只画一次。
#[derive(Clone, Copy)]
pub(crate) struct EntitySelection {
    pub hovered: Option<SelectedTarget>,
    pub selected: Option<SelectedTarget>,
}

impl EntitySelection {
    //选中对象也持有高亮请求，沿用所属方的颜色。
    pub fn color(self, target: SelectedTarget) -> Option<[f32; 4]> {
        if self.hovered != Some(target) && self.selected != Some(target) {
            return None;
        }
        Some(match target {
            SelectedTarget::Mount(_) => [1.0, 0.72, 0.19, 1.0],
            SelectedTarget::HarvestNode(_) => [0.7, 0.5, 0.2, 1.0],
            _ => [1.0; 4],
        })
    }

    //魅力探针为同一实体提交了高亮色时，轮廓也采用该读数的颜色。
    pub fn item_color(self, target: SelectedTarget, probe: [f32; 4]) -> Option<[f32; 4]> {
        self.color(target).map(|base| {
            if probe[3] < 0.0 { [probe[0], probe[1], probe[2], 1.0] } else { base }
        })
    }
}

//使用主场景的最终模型矩阵，只收集当前真正高亮的几何实例。
#[derive(Default)]
pub(super) struct SelectionInstances<'a> {
    groups: Vec<(&'a GpuMesh, std::ops::Range<u32>, Vec<InstanceRaw>)>,
}

impl<'a> SelectionInstances<'a> {
    //同网格的建筑体素、居民部件或地块合在一个绘制批次。
    pub fn push(&mut self, mesh: &'a GpuMesh, model: Mat4, color: [f32; 4]) {
        self.push_range(mesh, 0..mesh.index_count, model, color);
    }

    //家具带透明子网格（水、玻璃）时同时登记两套网格，预览与描边保持完整轮廓。
    pub fn push_pair(&mut self, mesh: &'a GpuMesh, extra: Option<&'a GpuMesh>, model: Mat4, color: [f32; 4]) {
        self.push(mesh, model, color);
        if let Some(extra) = extra {
            self.push(extra, model, color);
        }
    }

    //负透明度通知蒙版顶点着色器沿用蓝图的深度偏移，已建成的部分仍按实体描边。
    pub fn push_preview(&mut self, mesh: &'a GpuMesh, model: Mat4, mut color: [f32; 4]) {
        color[3] = -color[3];
        self.push(mesh, model, color);
    }

    //合批后的建筑仅提交选中楼栋的索引范围，邻楼不参与描边。
    pub fn push_range(&mut self, mesh: &'a GpuMesh, indices: std::ops::Range<u32>, model: Mat4, color: [f32; 4]) {
        let instance = InstanceRaw {
            model: model.to_cols_array_2d(),
            tint: color,
        };
        if let Some((_, _, instances)) = self.groups.iter_mut().find(|(m, r, _)| std::ptr::eq(*m, mesh) && *r == indices) {
            instances.push(instance);
        } else {
            self.groups.push((mesh, indices, vec![instance]));
        }
    }

    //只在高亮模型的投影范围内合成轮廓，给两像素描边和一像素补缝留出边缘。
    pub fn scissor(&self, view_proj: Mat4, width: u32, height: u32) -> Option<[u32; 4]> {
        let screen = Vec2::new(width as f32, height as f32);
        let mut lo = Vec2::splat(f32::INFINITY);
        let mut hi = Vec2::splat(f32::NEG_INFINITY);
        for (mesh, _, instances) in &self.groups {
            let (a, b) = (mesh.model_min, mesh.model_max);
            for instance in instances {
                let m = view_proj * Mat4::from_cols_array_2d(&instance.model);
                for x in [a.x, b.x] {
                    for y in [a.y, b.y] {
                        for z in [a.z, b.z] {
                            let p = m * Vec4::new(x, y, z, 1.0);
                            //包围盒穿过相机平面时，角点投影无法包住全部可见部分。
                            if p.w <= 0.0 { return Some([0, 0, width, height]); }
                            let pixel = (Vec2::new(p.x, -p.y) / p.w + Vec2::ONE) * 0.5 * screen;
                            lo = lo.min(pixel);
                            hi = hi.max(pixel);
                        }
                    }
                }
            }
        }
        let start = (lo.floor() - Vec2::splat(3.0)).max(Vec2::ZERO);
        let end = (hi.ceil() + Vec2::splat(3.0)).min(screen);
        if start.cmpge(end).any() { return None; }
        let size = end - start;
        Some([start.x as u32, start.y as u32, size.x as u32, size.y as u32])
    }

    //把蒙版实例追加到当帧的公共实例缓冲。
    pub fn append(self, staging: &mut Vec<InstanceRaw>) -> Vec<InstancedDraw<'a>> {
        self.groups
            .into_iter()
            .map(|(mesh, indices, instances)| {
                let start = staging.len() as u32;
                staging.extend(instances);
                InstancedDraw {
                    mesh,
                    indices,
                    instances: start..staging.len() as u32,
                }
            })
            .collect()
    }
}

//在深度测试后的几何蒙版上画两物理像素的内轮廓。
pub(super) struct SelectionRenderer {
    mask: wgpu::RenderPipeline,
    composite: wgpu::RenderPipeline,
    texture_layout: wgpu::BindGroupLayout,
    view: wgpu::TextureView,
    texture_bind: wgpu::BindGroup,
}

impl SelectionRenderer {
    //蒙版顶点沿用主场景体素顶点和实例布局。
    pub fn new(
        device: &wgpu::Device,
        main_layout: &wgpu::PipelineLayout,
        world_shader: &wgpu::ShaderModule,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
    ) -> Self {
        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("selection_mask_texture"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let screen_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("selection_composite_layout"),
            bind_group_layouts: &[&texture_layout],
            push_constant_ranges: &[],
        });
        let screen_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("selection_outline"),
            source: wgpu::ShaderSource::Wgsl(include_str!("selection.wgsl").into()),
        });
        let mask = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("selection_geometry_mask"),
            layout: Some(main_layout),
            vertex: wgpu::VertexState {
                module: world_shader,
                entry_point: Some("vs_selection"),
                compilation_options: Default::default(),
                buffers: &[VoxelVertex::desc(), InstanceRaw::desc()],
            },
            fragment: Some(wgpu::FragmentState {
                module: world_shader,
                entry_point: Some("fs_selection"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::TextureFormat::Rgba8Unorm.into())],
            }),
            primitive: wgpu::PrimitiveState {
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        let composite = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("selection_outline"),
            layout: Some(&screen_layout),
            vertex: wgpu::VertexState {
                module: &screen_shader,
                entry_point: Some("screen_vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &screen_shader,
                entry_point: Some("outline_fs"),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        let (view, texture_bind) = Self::target(device, &texture_layout, width, height);
        Self {
            mask,
            composite,
            texture_layout,
            view,
            texture_bind,
        }
    }

    //离屏纹理保持与游戏窗口的物理像素一一对应。
    fn target(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        width: u32,
        height: u32,
    ) -> (wgpu::TextureView, wgpu::BindGroup) {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("selection_mask"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("selection_mask"),
            layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            }],
        });
        (view, bind)
    }

    //窗口改变尺寸时只重建蒙版目标。
    pub fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        (self.view, self.texture_bind) = Self::target(device, &self.texture_layout, width, height);
    }

    //先用场景深度留下可见像素，再在相同的裁剪框内叠加轮廓。
    pub fn draw(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        frame: &wgpu::BindGroup,
        instances: &wgpu::Buffer,
        draws: &[InstancedDraw<'_>],
        [x, y, width, height]: [u32; 4],
    ) {
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("selection_mask"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth,
                    depth_ops: None,
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.mask);
            pass.set_scissor_rect(x, y, width, height);
            pass.set_bind_group(0, frame, &[]);
            pass.set_vertex_buffer(1, instances.slice(..));
            for draw in draws {
                pass.set_vertex_buffer(0, draw.mesh.vertex_buffer.slice(..));
                pass.set_index_buffer(draw.mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(draw.indices.clone(), 0, draw.instances.clone());
            }
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("selection_composite"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        pass.set_pipeline(&self.composite);
        pass.set_scissor_rect(x, y, width, height);
        pass.set_bind_group(0, &self.texture_bind, &[]);
        pass.draw(0..3, 0..1);
    }
}
