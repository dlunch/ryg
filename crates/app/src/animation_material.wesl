import bevy_sprite_render::mesh2d::vertex_output::VertexOutput;
import bevy_render::color_operations::srgb_to_linear;

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var picture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var picture_sampler: sampler;

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    return vec4(srgb_to_linear(textureSample(picture, picture_sampler, in.uv).rgb), 1.0);
}
