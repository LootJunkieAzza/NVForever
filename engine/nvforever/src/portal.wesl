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
//
// The volumetric clouds (volumetric_clouds.rs): while the volume draws, the portal camera
// draws the far dome without the weather's flat cloud layers, and this fragment composes
// the medium's far buffer (the volume the main view's trace marched, one ray per main-pass
// pixel) over the pixels where the far world shows sky, premultiplied, as the proxy
// (volumetric_clouds.wesl) composes it over the main view's dome. The far buffer holds the
// opening's pixels already: portal_far.wesl wrote the far world's depth into the main
// prepass there, so the trace marched them as sky. Where the far view shows sky is read
// from that same prepass depth, with the medium's own test (cleared, or at or beyond
// `sky.x` from the eye), per MSAA sample so a skyline's edge pixel takes the cloud in
// proportion to its sky share.

import bevy_pbr::render::forward_io::{VertexOutput, FragmentOutput};
import bevy_pbr::render::mesh_view_bindings::view;
@if(TONEMAP_IN_SHADER) import bevy_core_pipeline::tonemapping::tone_mapping;
@if(DEPTH_PREPASS) import bevy_pbr::render::mesh_view_bindings::depth_prepass_texture;
import nvforever::medium_upsample::{medium_screen_uv, medium_far, medium_far_bicubic};
import nvf_assets::tone_input::to_tonemap_input_each;

// portal.rs PortalCloudsUniform. flags: x the view's tonemapper curve (as volumetric_clouds.wesl's
// `CloudCompose`), y 1 to add nothing, z 1 for bicubic upsampling, w unused. sky: x the
// distance (game units) from which depth is the dome's, yzw unused.
struct PortalClouds {
    flags: vec4<f32>,
    sky: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var portal_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var portal_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var<uniform> clouds: PortalClouds;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var far_light: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var far_sampler: sampler;

// Whether a reversed-Z prepass depth is sky at this pixel: cleared, or its distance from the
// eye reaches `sky.x`.
fn depth_is_sky(depth: f32, ndc: vec2<f32>) -> bool {
    if depth <= 0.0 {
        return true;
    }
    let m = view.clip_from_view;
    let x = (ndc.x + m[2][0]) / m[0][0];
    let y = (ndc.y + m[2][1]) / m[1][1];
    let distance = (m[3][2] / depth) * sqrt(1.0 + x * x + y * y);
    return distance >= clouds.sky.x;
}

// The share of the pixel's samples that show far sky.
@if(DEPTH_PREPASS)
fn sky_share(frag: vec4<f32>) -> f32 {
    let uv = (frag.xy - view.main_pass_viewport.xy) / view.main_pass_viewport.zw;
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let at = vec2<i32>(frag.xy);
    @if(MULTISAMPLED) {
        let n = i32(textureNumSamples(depth_prepass_texture));
        var sky = 0.0;
        for (var s = 0; s < n; s++) {
            if depth_is_sky(textureLoad(depth_prepass_texture, at, s), ndc) {
                sky += 1.0;
            }
        }
        return sky / f32(max(n, 1));
    }
    @if(!MULTISAMPLED) {
        return select(0.0, 1.0, depth_is_sky(textureLoad(depth_prepass_texture, at, 0), ndc));
    }
}

@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    let uv = (in.position.xy - view.main_pass_viewport.xy) / view.main_pass_viewport.zw;
    var colour = textureSampleLevel(portal_texture, portal_sampler, uv, 0.0).rgb;
    @if(TONEMAP_IN_SHADER) {
        colour = tone_mapping(colour, view.color_grading);
    }
    @if(DEPTH_PREPASS) {
        if clouds.flags.y < 0.5 {
            let share = sky_share(in.position);
            if share > 0.0 {
                let far_uv = medium_screen_uv(view.unjittered_clip_from_world, in.world_position.xyz);
                var c: vec4<f32>;
                if clouds.flags.z > 0.5 {
                    c = medium_far_bicubic(far_light, far_sampler, far_uv);
                } else {
                    c = medium_far(far_light, far_sampler, far_uv);
                }
                // As the proxy: next to no coverage adds nothing (its colour cannot be divided out).
                if c.a > 1e-4 {
                    let added = to_tonemap_input_each(c.rgb / c.a, clouds.flags.x) * c.a;
                    colour = colour * (1.0 - c.a * share) + added * share;
                }
            }
        }
    }
    var out: FragmentOutput;
    out.color = vec4(colour, 1.0);
    return out;
}
