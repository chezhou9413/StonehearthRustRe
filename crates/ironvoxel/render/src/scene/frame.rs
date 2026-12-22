use crate::lighting::{self, WallShadow};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};

//与场景着色器的帧参数逐项对齐，光照分区和主视图共用一次上传。
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct FrameUniforms {
    pub relative_vp: [[f32; 4]; 4],
    pub camera_pos: [f32; 4],
    pub inv_relative_vp: [[f32; 4]; 4],
    pub light_view_proj: [[f32; 4]; 4],
    pub sun_dir: [f32; 4],
    pub sun_color: [f32; 4],
    pub sky_color: [f32; 4],
    pub ground_color: [f32; 4],
    pub fog_params: [f32; 4],
    pub point_light_meta: [f32; 4],
    pub grass_colors: [[f32; 4]; 6],
    pub weather_extra: [f32; 4],
    pub point_lights_pos: [[f32; 4]; 48],
    pub point_lights_col: [[f32; 4]; 48],
    pub light_walls: [WallShadow; 48],
    pub terrain_size: [u32; 2],
    pub sight_step: f32,
    pub sight_blend: f32,
    pub static_instances: u32,
    pub grid_instance: u32,
    pub tile_scale: [f32; 2],
    pub light_tiles: [[u32; 4]; lighting::SIDE],
    pub effects: [u32; 3],
    pub reflection_mix: f32,
    pub preview_start: u32,
    //局部坐标系的雾顶、向下增密的高度范围和单位距离消光系数。
    pub fog_top: f32,
    pub fog_depth: f32,
    pub fog_extinction: f32,
}

impl FrameUniforms {
    //按调用方的优先顺序上传动态点光，位置与相机使用相同的浮动原点。
    pub fn point_sources(&mut self, sources: impl Iterator<Item = ([f32; 4], [f32; 4])>,
        vp: Mat4, projection: Mat4, near: f32, size: [u32; 2]) {
        let mut count = 0;
        for (pos, color) in sources.take(self.point_lights_pos.len()) {
            self.point_lights_pos[count] = pos;
            self.point_lights_col[count] = color;
            count += 1;
        }
        self.point_light_meta[0] = count as f32;
        self.light_tiles = lighting::project(&self.point_lights_pos[..count], vp, projection, near).0;
        self.tile_scale = size.map(|pixels| lighting::SIDE as f32 / pixels as f32);
    }

    //去掉视图平移，在着色器中先减相机位置，降低远处贴地表面的深度误差。
    pub fn camera(view_proj: Mat4, projection: Mat4, eye: Vec3, mirror_height: f32) -> Self {
        let relative = Mat4::from_cols(view_proj.x_axis, view_proj.y_axis, view_proj.z_axis, projection.w_axis);
        Self {
            relative_vp: relative.to_cols_array_2d(),
            camera_pos: eye.extend(mirror_height).to_array(),
            inv_relative_vp: relative.inverse().to_cols_array_2d(),
            ..Self::zeroed()
        }
    }
}

//按地图边长分配视野和积雪数据，扩容时沿用管线布局与阴影资源。
pub(super) fn terrain_bindings(
    device: &wgpu::Device,
    frame_layout: &wgpu::BindGroupLayout,
    frame_buffer: &wgpu::Buffer,
    shadow_view: &wgpu::TextureView,
    shadow_sampler: &wgpu::Sampler,
    width: usize,
) -> (wgpu::Texture, wgpu::Buffer, wgpu::BindGroup) {
    let sight_texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("terrain_sight"),
        size: wgpu::Extent3d { width: width as u32, height: width as u32, depth_or_array_layers: 1 },
        format: wgpu::TextureFormat::Rg8Unorm,
        dimension: wgpu::TextureDimension::D2,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        mip_level_count: 1,
        sample_count: 1,
        view_formats: &[],
    });
    let skyline_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("skyline"),
        size: (width * width * std::mem::size_of::<[u16; 2]>()) as u64,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let group =
        frame_group(device, frame_layout, frame_buffer, shadow_view, shadow_sampler, &sight_texture, &skyline_buffer);
    (sight_texture, skyline_buffer, group)
}

//更换阴影精度时复用视野和屋顶高度数据。
pub(super) fn frame_group(
    device: &wgpu::Device,
    frame_layout: &wgpu::BindGroupLayout,
    frame_buffer: &wgpu::Buffer,
    shadow_view: &wgpu::TextureView,
    shadow_sampler: &wgpu::Sampler,
    sight_texture: &wgpu::Texture,
    skyline_buffer: &wgpu::Buffer,
) -> wgpu::BindGroup {
    let sight_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("frame_bg"),
        layout: frame_layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: frame_buffer.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(shadow_view) },
            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(shadow_sampler) },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(&sight_texture.create_view(&Default::default())),
            },
            wgpu::BindGroupEntry { binding: 4, resource: skyline_buffer.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::Sampler(&sight_sampler) },
        ],
    })
}
