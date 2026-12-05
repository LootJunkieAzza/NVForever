// Seamless doors' backdrop (place_backdrop.rs, docs/design/seamless-doors.md; NVForever's own
// design, #5771, placed-interior plan rule 6): a staged interior's void (the doorway pixels its
// meshes leave empty) shows its fog colour, as the interior's own view clears to it. A quad
// under the main camera, put at the far end of the view (reverse z: depth 0, behind
// everything drawn), unlit, on the staged place's layer: the placed view's mask (bevy_pbr
// nvf_places.wesl) keeps it only where the staged place shows.
//
// Vertex: the quad's corners (-1..1, location 0) are the view's corners in clip space.
// Fragment: its world position, for the mask, is along the pixel's ray `BACKDROP_DISTANCE`
// from the eye: beyond door A's plane wherever the doorway can be seen, so a pixel through the
// opening is *through* and one beside it is not.
//
// Bevy world space: y up. Reverse z: depth 1 at the near plane, 0 at infinity.

import bevy_pbr::render::mesh_view_bindings::view;
@if(TONEMAP_IN_SHADER) import bevy_core_pipeline::tonemapping::tone_mapping;
@if(NVF_PLACES) import bevy_pbr::render::nvf_places::{nvf_drawn, nvf_place_code};

struct BackdropParams {
    // rgb: the staged interior's fog colour, linear (the colour its own view clears to).
    colour: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> backdrop: BackdropParams;

// How far along the pixel's ray the fragment is taken to lie for the mask (game units):
// beyond any door's plane the doorway is seen through (place_backdrop.rs).
const BACKDROP_DISTANCE: f32 = 100000.0;

struct BackdropVertex {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
}

struct BackdropOut {
    @builtin(position) position: vec4<f32>,
    // The mesh's instance, for the placed view's mask (NVF_PLACES).
    @location(0) @interpolate(flat) instance_index: u32,
}

@vertex
fn vertex(vertex: BackdropVertex) -> BackdropOut {
    var out: BackdropOut;
    out.position = vec4<f32>(vertex.position.xy, 0.0, 1.0);
    out.instance_index = vertex.instance_index;
    return out;
}

// The point `BACKDROP_DISTANCE` along the ray of the pixel at `frag` (the main pass's own
// region under an upscaler), through its point on the near plane in view space, then turned
// into the world: no two large world coordinates are subtracted.
fn backdrop_point(frag: vec2<f32>) -> vec3<f32> {
    let uv = (frag - view.main_pass_viewport.xy) / view.main_pass_viewport.zw;
    let near = view.view_from_clip * vec4<f32>(uv * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), 1.0, 1.0);
    let ray = normalize((view.world_from_view * vec4<f32>(normalize(near.xyz / near.w), 0.0)).xyz);
    return view.world_position.xyz + ray * BACKDROP_DISTANCE;
}

@fragment
fn fragment(in: BackdropOut) -> @location(0) vec4<f32> {
    @if(NVF_PLACES) if !nvf_drawn(backdrop_point(in.position.xy), nvf_place_code(in.instance_index)) {
        discard;
    }
    var colour = vec4<f32>(backdrop.colour.rgb, 1.0);
    // A view without HDR tonemaps in its materials.
    @if(TONEMAP_IN_SHADER) {
        colour = tone_mapping(colour, view.color_grading);
    }
    return colour;
}
