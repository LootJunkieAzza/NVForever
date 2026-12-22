// The portal quad (portal.rs): the far world through a seam gate's opening,
// drawn by the portal camera into its texture (linear HDR, at the window's
// physical size) and shown here at each fragment's screen position, so the
// far world seen through the opening is the far world drawn from the main
// camera's eye. No lighting, no fog: the texture already carries both, from
// the portal camera's own pass with the main camera's fog.
//
// The texture is linear (the portal camera's Tonemapping::Linear), so this
// fragment applies the main view's tonemapping, as distant_lights.wesl does
// for its linear colour; without TONEMAP_IN_SHADER (a Linear main view) the
// values pass through unchanged.

import bevy_pbr::render::forward_io::{VertexOutput, FragmentOutput};
import bevy_pbr::render::mesh_view_bindings::view;
@if(TONEMAP_IN_SHADER) import bevy_core_pipeline::tonemapping::tone_mapping;

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var portal_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var portal_sampler: sampler;

@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    let uv = (in.position.xy - view.main_pass_viewport.xy) / view.main_pass_viewport.zw;
    var colour = textureSampleLevel(portal_texture, portal_sampler, uv, 0.0).rgb;
    @if(TONEMAP_IN_SHADER) {
        colour = tone_mapping(colour, view.color_grading);
    }
    var out: FragmentOutput;
    out.color = vec4(colour, 1.0);
    return out;
}
