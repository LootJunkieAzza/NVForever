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

// Screen-door fade across the opening's bottom line, where the far texture
// meets the near terrain in a dead-straight edge (the quad's own bottom edge,
// QUAD_BELOW under the opening in portal.rs, sits far below that line on
// screen and is hidden by the near ground). Over `FADE_PX` screen rows
// straddling the line, fragments are discarded by interleaved gradient noise
// (Jimenez 2014, as `air_dither_ign` in medium_air_compose.wesl) with a keep
// share rising from 0 below the band to 1 above it, so the near terrain
// shows through progressively instead of at one row; below the band the quad
// is discarded outright (the near terrain behind it is what belongs there).
// Distance from the line in pixels is (uv.y - BASE_UV) / fwidth(uv.y):
// resolution- and tilt-independent. `portal_prepass.wesl` discards identically
// in the depth prepass. Above the band the sampling and tonemapping below
// are unchanged; the oblique clip and the portal camera's viewport rect are
// untouched.
const FADE_PX: f32 = 24.0;
// QUAD_BELOW / QUAD_UV_SCALE in portal.rs (64 / 512): where the opening's
// bottom (rect_mesh local y = 0) sits in the quad's UV.
const BASE_UV: f32 = 0.125;

fn portal_ign(p: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(p, vec2<f32>(0.06711056, 0.00583715))));
}

// Whether this fragment is discarded by the bottom-line fade.
fn portal_faded(in: VertexOutput) -> bool {
    let rows_from_line = (in.uv.y - BASE_UV) / max(fwidth(in.uv.y), 1e-6);
    if rows_from_line >= FADE_PX * 0.5 {
        return false;
    }
    let keep = clamp((rows_from_line + FADE_PX * 0.5) / FADE_PX, 0.0, 1.0);
    return portal_ign(in.position.xy) > keep;
}

@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    if portal_faded(in) {
        discard;
    }
    let uv = (in.position.xy - view.viewport.xy) / view.viewport.zw;
    var colour = textureSampleLevel(portal_texture, portal_sampler, uv, 0.0).rgb;
    @if(TONEMAP_IN_SHADER) {
        colour = tone_mapping(colour, view.color_grading);
    }
    var out: FragmentOutput;
    out.color = vec4(colour, 1.0);
    return out;
}
