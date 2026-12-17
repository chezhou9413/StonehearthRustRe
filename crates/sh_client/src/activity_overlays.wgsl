@group(0) @binding(0) var maps: texture_2d_array<f32>;
@group(0) @binding(1) var pixels: sampler;

struct SpriteVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) layer: u32,
}

//四角使用屏幕坐标，深度来自同一个世界锚点。
@vertex
fn vs_main(@location(0) bounds: vec4<f32>, @location(1) depth: f32, @location(2) layer: u32,
           @builtin(vertex_index) index: u32) -> SpriteVertex {
    let corners = array(vec2f(0,0),vec2f(1,0),vec2f(0,1),vec2f(0,1),vec2f(1,0),vec2f(1,1));
    let uv = corners[index];
    return SpriteVertex(vec4f(mix(bounds.xy,bounds.zw,uv),depth,1.0),uv,layer);
}

struct SpritePixel {
    @location(0) color: vec4<f32>,
    @builtin(frag_depth) depth: f32,
}

//原版半透明边缘使用远面深度，实心部分随场景遮挡。
@fragment
fn fs_main(input: SpriteVertex) -> SpritePixel {
    let color = textureSample(maps,pixels,input.uv,input.layer);
    return SpritePixel(color,select(1.0,input.position.z,color.a>0.5));
}
