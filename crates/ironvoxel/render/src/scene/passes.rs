use super::Scene;
use crate::{InstancedDraw, pipeline::ParticleLayer};
use glam::Mat4;

//绘制批次借用现有网格，不复制模型和实例。
pub struct DrawList<'a> {
    pub main: &'a [InstancedDraw<'a>],
    pub shadow: Option<&'a [InstancedDraw<'a>]>,
    pub water: &'a [InstancedDraw<'a>],
    pub overlays: &'a [InstancedDraw<'a>],
    pub view_proj: Mat4,
    pub sky: [f32; 3],
    pub mirror_height: f32,
    pub volume: bool,
    pub reflection_source: bool,
}

impl Scene {
    //按深度依赖顺序记录各通道。标记与粒子由应用补充，返回镜像的额外绘制次数。
    pub fn draw<'a>(
        &'a self,
        encoder: &'a mut wgpu::CommandEncoder,
        draws: DrawList<'_>,
        marks: impl FnOnce(&mut wgpu::RenderPass<'_>, &wgpu::BindGroup),
        particles: impl FnOnce(&mut wgpu::RenderPass<'a>, &'a [wgpu::RenderPipeline; ParticleLayer::ALL.len()]),
    ) -> usize {
        let mut mirror_draws = 0;
        //太阳光束与地面阴影共用一次深度绘制。
        if let Some(shadow_draws) = draws.shadow {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("shadow_pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow_view,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.shadow_pipeline);
            pass.set_bind_group(0, &self.shadow_frame_bind_group, &[]);
            pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
            for draw in shadow_draws {
                if draw.mesh.index_count == 0 {
                    continue;
                }
                pass.set_vertex_buffer(0, draw.mesh.vertex_buffer.slice(..));
                pass.set_index_buffer(draw.mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(draw.indices.clone(), 0, draw.instances.clone());
            }
        }

        //先画天空和不透明体素，保留河床深度和岸上的景物。
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("main_scene_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: self.post.color(),
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: draws.sky[0] as f64,
                            g: draws.sky[1] as f64,
                            b: draws.sky[2] as f64,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });

            //全屏天空、大气与日月。
            pass.set_pipeline(&self.sky_pipeline);
            pass.set_bind_group(0, &self.frame_bind_group, &[]);
            pass.draw(0..3, 0..1);

            //绘制不透明体素。
            pass.set_pipeline(&self.main_pipeline);
            pass.set_bind_group(0, &self.frame_bind_group, &[]);
            pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
            for draw in draws.main {
                if draw.mesh.index_count == 0 {
                    continue;
                }
                pass.set_vertex_buffer(0, draw.mesh.vertex_buffer.slice(..));
                pass.set_index_buffer(draw.mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(draw.indices.clone(), 0, draw.instances.clone());
            }
        }
        if draws.mirror_height >= 0.0 {
            mirror_draws = self.optics.draw_mirror(
                encoder,
                &self.frame_bind_group,
                &self.instance_buffer,
                draws.main,
                draws.view_proj,
                draws.mirror_height,
            );
        }
        self.optics.prepare(encoder, &self.frame_bind_group, draws.volume, draws.reflection_source);
        {
            //水面、透明预览和地图标记都不写深度，水面可同时采样只读深度附件。
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("water_and_effects"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: self.post.color(),
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: None,
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            if draws.volume {
                self.optics.resolve(&mut pass, &self.frame_bind_group);
            }
            if !draws.water.is_empty() {
                pass.set_pipeline(&self.optics.water);
                pass.set_bind_group(1, self.optics.riverbed(), &[]);
                pass.set_bind_group(0, &self.frame_bind_group, &[]);
                pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
                for draw in draws.water {
                    if draw.mesh.index_count == 0 {
                        continue;
                    }
                    pass.set_vertex_buffer(0, draw.mesh.vertex_buffer.slice(..));
                    pass.set_index_buffer(draw.mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(draw.indices.clone(), 0, draw.instances.clone());
                }
            }

            if !draws.overlays.is_empty() {
                pass.set_pipeline(&self.overlay_pipeline);
                pass.set_bind_group(0, &self.frame_bind_group, &[]);
                pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
                for draw in draws.overlays {
                    pass.set_vertex_buffer(0, draw.mesh.vertex_buffer.slice(..));
                    pass.set_index_buffer(draw.mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(draw.indices.clone(), 0, draw.instances.clone());
                }
            }

            marks(&mut pass, &self.frame_bind_group);
        }
        {
            //只在粒子通道绑定第二个颜色附件。关闭泛光时不回存未使用的附件。
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("particles"),
                color_attachments: &[
                    Some(wgpu::RenderPassColorAttachment {
                        view: self.post.color(),
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                    }),
                    Some(wgpu::RenderPassColorAttachment {
                        view: self.post.particle_glow(),
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: if self.options.effects.bloom {
                                wgpu::StoreOp::Store
                            } else {
                                wgpu::StoreOp::Discard
                            },
                        },
                    }),
                ],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: None,
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_bind_group(0, &self.frame_bind_group, &[]);
            pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
            particles(&mut pass, &self.particle_pipelines);
        }

        mirror_draws
    }
}
