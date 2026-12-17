// Placed plants (creosote bushes, yuccas, Joshua trees: nvf_assets model/plant.rs): the
// vertex stage of their NIF material in the main pass, the prepass and the shadow maps
// (nif_material.rs `specialize`), so every pass moves a vertex alike and the depth the
// prepass holds is the one the main pass tests for equality. Bevy's mesh vertex stage
// otherwise, output for output.
//
// UV_1 of a plant's mesh: x the share of the bend the vertex takes (0 at the model's foot,
// up to its stiffness at the top; negative on the leaves, which also flutter), y its height
// above the foot in the shape's own units.
//
// Wind: the frame's one wind and its gust field (wind_field.wesl), read as the trees read it
// (tree.wesl): the gust at the plant's place, without the small ripples (they would set the
// shapes of one plant apart), pushes as it pushes every plant (`nvf_wind_push`); the plant
// bends rather than stretches (grass.wesl `sway`); no plant has a rhythm of its own. Leaves
// flutter within the gust, quicker and wider the harder it blows. With Advanced weather off
// (the field switched off) or no wind, every vertex is where Bevy's stage puts it.

import bevy_pbr::{
    render::mesh_functions,
    render::view_transformations::position_world_to_clip,
};
import bevy_render::globals::Globals;
import nvforever::wind_field::{nvf_wind_gust, nvf_wind_push};
@if(PREPASS_PIPELINE) import bevy_pbr::prepass::io::{Vertex, VertexOutput, decompress_vertex};
@if(!PREPASS_PIPELINE) import bevy_pbr::render::forward_io::{Vertex, VertexOutput, decompress_vertex};
@if(!PREPASS_PIPELINE) import bevy_pbr::render::mesh_view_bindings::globals;
// The prepass view bind group holds the globals at binding 1 (the main pass at 11).
@if(PREPASS_PIPELINE) @group(0) @binding(1) var<uniform> globals: Globals;

// How far the top of a fully bending plant (a bush) leans along the wind for a push of 1, as a
// share of its height [design: about 20 % of a bush's height in a gust of a usual breeze
// (strength 0.2, push about 0.27), about half in a storm's (0.7, push about 0.7); tree.wesl's
// shrubs alike]. A stiffer plant takes its stiffness of it (model/plant.rs `STIFF_HEIGHT`).
const LEAN: f32 = 0.7;
// The lean held under this share of the height however hard the push (grass.wesl `sway`).
const MOST: f32 = 0.9;
// How far a leaf flutters, as a share of its height times its weight, at a push of 1 in a
// mean gust [tuned by eye]; wider in a strong gust (`flutter`).
const FLUTTER: f32 = 0.06;
// The distance the gust is read as from: too far for the ripples (tree.wesl `GUST_FROM`).
const GUST_FROM: f32 = 5000.0;
// The flutter's two speeds (rad/s): the slow one in a lull, the quick one in a strong gust
// [tuned by eye].
const FLUTTER_SLOW: f32 = 5.3;
const FLUTTER_QUICK: f32 = 11.7;

// Whether the plants move at all: the shared field on in that frame (Advanced weather) and some
// wind.
fn bending(on: f32, wind: vec4<f32>) -> bool {
    return on > 0.5 && wind.w > 0.0;
}

// World-space offset of a vertex of the plant shape placed by `world_from_local`: `bend` its
// UV_1, `base` where Bevy's stage puts it, `carried` how far the gusts have been carried.
fn plant_offset(world_from_local: mat4x4<f32>, bend: vec2<f32>, base: vec3<f32>, wind: vec4<f32>, carried: vec2<f32>, time: f32) -> vec3<f32> {
    let weight = abs(bend.x);
    let lever = max(bend.y, 0.0) * length(world_from_local[0].xyz);
    let gust = nvf_wind_gust(world_from_local[3].xz, carried, wind.w, GUST_FROM);
    let push = nvf_wind_push(wind.w, gust);
    // Bent, not stretched: the vertex keeps its distance from the foot.
    let lean = LEAN * push * weight;
    let across = lever * lean / sqrt(1.0 + (lean / MOST) * (lean / MOST));
    let drop = lever - sqrt(max(lever * lever - across * across, 0.0));
    var offset = wind.xyz * across - vec3<f32>(0.0, drop, 0.0);
    if bend.x < 0.0 {
        offset += flutter(bend, base, wind, gust, push, lever, time);
    }
    return offset;
}

// A leaf's flutter: along the wind, across it and a little up and down, quicker and wider in
// a strong gust. The phase runs over the leaf's place, so a plant's leaves move as a ripple,
// not as one piece.
fn flutter(bend: vec2<f32>, base: vec3<f32>, wind: vec4<f32>, gust: f32, push: f32, lever: f32, time: f32) -> vec3<f32> {
    let phase = dot(base.xz, vec2<f32>(0.0023, 0.0031)) + 0.0185 * bend.y;
    let slow = sin(FLUTTER_SLOW * time + 6.2831853 * fract(phase));
    let quick = sin(FLUTTER_QUICK * time + 6.2831853 * fract(1.9 * phase + 0.31));
    let along = mix(slow, quick, gust);
    let other = mix(quick, slow, gust);
    let side = vec3<f32>(-wind.z, 0.0, wind.x);
    let reach = lever * abs(bend.x) * FLUTTER * push * (0.5 + gust);
    return (wind.xyz * along + side * (0.6 * other) + vec3<f32>(0.0, 0.3 * other, 0.0)) * reach;
}

@vertex
fn vertex(vertex_no_morph: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let v = decompress_vertex(vertex_no_morph, vertex_no_morph.instance_index);
    let world_from_local = mesh_functions::get_world_from_local(vertex_no_morph.instance_index);
    out.world_position = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(v.position, 1.0));
    @if(VERTEX_UVS_B) {
        let wind = globals.nvf_wind;
        if bending(globals.nvf_weather.x, wind) {
            let base = out.world_position.xyz;
            out.world_position = vec4<f32>(base + plant_offset(world_from_local, v.uv_b, base, wind, globals.nvf_drift.xy, globals.time), 1.0);
        }
    }
    out.position = position_world_to_clip(out.world_position.xyz);
    @if(PREPASS_PIPELINE && UNCLIPPED_DEPTH_ORTHO_EMULATION) {
        out.unclipped_depth = out.position.z;
        out.position.z = min(out.position.z, 1.0);
    }

    @if(VERTEX_UVS_A) out.uv = v.uv;
    @if(VERTEX_UVS_B) out.uv_b = v.uv_b;

    // Normals as Bevy's stage gives them: the bend is too gentle to shade.
    @if(!PREPASS_PIPELINE && VERTEX_NORMALS) out.world_normal = mesh_functions::mesh_normal_local_to_world(v.normal, vertex_no_morph.instance_index);
    @if(!PREPASS_PIPELINE && VERTEX_TANGENTS) out.world_tangent = mesh_functions::mesh_tangent_local_to_world(world_from_local, v.tangent, vertex_no_morph.instance_index);
    @if(PREPASS_PIPELINE && NORMAL_PREPASS_OR_DEFERRED_PREPASS && VERTEX_NORMALS) out.world_normal = mesh_functions::mesh_normal_local_to_world(v.normal, vertex_no_morph.instance_index);
    @if(PREPASS_PIPELINE && NORMAL_PREPASS_OR_DEFERRED_PREPASS && VERTEX_TANGENTS) out.world_tangent = mesh_functions::mesh_tangent_local_to_world(world_from_local, v.tangent, vertex_no_morph.instance_index);

    @if(VERTEX_COLORS) out.color = v.color;

    // Where the vertex was the frame before: its place then, bent by that frame's wind.
    @if(PREPASS_PIPELINE && MOTION_VECTOR_PREPASS) {
        let previous_model = mesh_functions::get_previous_world_from_local(vertex_no_morph.instance_index);
        var previous_world = mesh_functions::mesh_position_local_to_world(previous_model, vec4<f32>(v.position, 1.0));
        @if(VERTEX_UVS_B) {
            let previous_wind = globals.nvf_previous_wind;
            if bending(globals.nvf_weather.z, previous_wind) {
                let previous_time_unwrapped = globals.time - globals.delta_time;
                let previous_time = select(previous_time_unwrapped, previous_time_unwrapped + 3600.0, previous_time_unwrapped < 0.0);
                let previous_base = previous_world.xyz;
                previous_world = vec4<f32>(previous_base + plant_offset(previous_model, v.uv_b, previous_base, previous_wind, globals.nvf_drift.zw, previous_time), 1.0);
            }
        }
        out.previous_world_position = previous_world;
    }

    @if(VERTEX_OUTPUT_INSTANCE_INDEX) out.instance_index = vertex_no_morph.instance_index;
    @if(VISIBILITY_RANGE_DITHER) out.visibility_range_dither = mesh_functions::get_visibility_range_dither_level(
        vertex_no_morph.instance_index, world_from_local[3]);
    return out;
}
