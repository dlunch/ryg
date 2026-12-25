@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var picture_sampler: sampler;

struct Vertex {
    @location(0) position: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
}

struct Fragment {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
}

@vertex
fn vertex(vertex: Vertex) -> Fragment {
    return Fragment(vec4(vertex.position, 0.0, 1.0), vertex.uv, vertex.color);
}

@fragment
fn fragment(in: Fragment) -> @location(0) vec4<f32> {
    return textureSample(picture, picture_sampler, in.uv) * in.color;
}
