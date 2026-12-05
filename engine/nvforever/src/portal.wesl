// Seamless doors' portal composite (portal.rs, docs/design/seamless-doors.md; NVForever's own
// design, #5771): a quad over the whole main view, drawn first in its transparent phase, shows
// the portal camera's picture of the staged place where the pixel's ray goes through door A's
// opening (grown by the margin) from its front and nothing opaque of the current place
// stands before the opening (the depth prepass), and writes the opening's depth there, so the
// blended things drawn after it are hidden behind A's plane and drawn over it before it. The
// picture was drawn at the main view's render size with the main view's projection over the
// whole view, so its pixel is this pixel.
//
// Bevy world space: y up. Reverse z: depth 1 at the near plane, nearer is larger.

import bevy_pbr::{
    render::forward_io::VertexOutput,
    render::mesh_view_bindings::view,
};
@if(DEPTH_PREPASS) import bevy_pbr::prepass::utils as prepass_utils;
@if(TONEMAP_IN_SHADER) import bevy_core_pipeline::tonemapping::tone_mapping;

struct PortalParams {
    // xyz: the opening's bottom centre; w: its half width with the margin.
    origin: vec4<f32>,
    // xyz: the door's front normal (horizontal, towards the side the eye stands on); w: the
    // opening's height with the margin.
    normal: vec4<f32>,
    // xyz: the opening's width axis; w: the margin (below its bottom).
    across: vec4<f32>,
}

struct Composite {
    @location(0) colour: vec4<f32>,
    // Where the ray meets A's plane.
    @builtin(frag_depth) depth: f32,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> portal: PortalParams;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var portal_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var portal_sampler: sampler;

// What lies before the opening by this share of its distance hides it [design, #5771].
const DEPTH_SLACK: f32 = 1e-4;

// Copies of nif_material.wesl's (private there; water.wesl keeps them too): under a temporal
// upscaler the main pass covers only the render-sized region of full-sized attachments.
fn frag_coord_to_uv(fc: vec2<f32>) -> vec2<f32> {
    return (fc - view.main_pass_viewport.xy) / view.main_pass_viewport.zw;
}
fn frag_coord_to_ndc(fc: vec4<f32>) -> vec3<f32> {
    let uv = frag_coord_to_uv(fc.xy);
    return vec3(uv * vec2(2.0, -2.0) + vec2(-1.0, 1.0), fc.z);
}


@fragment
fn fragment(in: VertexOutput) -> Composite {
    // The pixel's ray, in view space through its point on the near plane (depth 1), then
    // turned into the world: no two large world coordinates are subtracted.
    let near = view.view_from_clip * vec4(frag_coord_to_ndc(vec4(in.position.xy, 1.0, 1.0)), 1.0);
    let ray_view = normalize(near.xyz / near.w);
    let ray = (view.world_from_view * vec4(ray_view, 0.0)).xyz;
    // Door A's plane, met from its front.
    let facing = dot(ray, portal.normal.xyz);
    if facing >= 0.0 {
        discard;
    }
    let to_origin = portal.origin.xyz - view.world_position.xyz;
    let t = dot(to_origin, portal.normal.xyz) / facing;
    if t <= 0.0 {
        discard;
    }
    // Inside the opening grown by the margin.
    let d = ray * t - to_origin;
    if abs(dot(d, portal.across.xyz)) > portal.origin.w || d.y < -portal.across.w || d.y > portal.normal.w {
        discard;
    }
    // Something opaque of the current place before the opening (the first-person shapes'
    // squeezed depth is nearer than any).
    let hit = view.clip_from_view * vec4(ray_view * t, 1.0);
    let depth = hit.z / hit.w;
    @if(DEPTH_PREPASS) {
        if prepass_utils::prepass_depth(in.position, 0u) > depth * (1.0 + DEPTH_SLACK) {
            discard;
        }
    }
    var colour = vec4(textureSampleLevel(portal_texture, portal_sampler, frag_coord_to_uv(in.position.xy), 0.0).rgb, 1.0);
    // A view without HDR tonemaps in its materials; the portal's picture is linear.
    @if(TONEMAP_IN_SHADER) {
        colour = tone_mapping(colour, view.color_grading);
    }
    return Composite(colour, depth);
}
