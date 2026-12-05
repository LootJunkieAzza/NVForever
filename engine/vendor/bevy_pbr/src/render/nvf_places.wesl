//! NVForever places (#5771, engine/vendor/README.md "NVForever places"; nvforever places.rs is
//! the Rust twin): the seamless doors' placed view. The staged place is drawn by the view's
//! own camera at its place behind door A's opening, and each fragment is kept or cut by the
//! place it belongs to (its code) and where it lies against the opening.
//!
//! Codes: 0 no place (always drawn; lit as the place it is seen in, `nvf_lighting_place`),
//! 1/2/3 the place slot A/B/C, carried by the mesh's flags (`MESH_FLAGS_PLACE_MASK`) and the
//! light's (`POINT_LIGHT_FLAGS_NVF_PLACE_MASK`, `DIRECTIONAL_LIGHT_FLAGS_NVF_PLACE_MASK`).
//!
//! `View::nvf_place` (bevy_render view/mod.rs `NvfPlaceMask`; zero, off, for a view without
//! it), in draw space (Bevy world space):
//! - row 0: xyz `O0`, the bottom centre of door A's opening `O` (on its sill); w the half
//!   width of `O` (the margin included).
//! - row 1: xyz `n`, the unit front normal of the opening's plane `P`; w the height of `O`
//!   above `O0` (the margin included).
//! - row 2: xyz `across`, the unit axis of `P` along the opening's width; w the margin of `O`
//!   below the sill.
//! - row 3: x the current place's code, y the staged place's, z the phase (0 off: everything
//!   drawn and lit as upstream; 1 warming: only E's place drawn; 2 shown), w 1 when E (the
//!   place the eye is in) is the staged place, 0 when it is the current place.
//! - row 4: the lit gap, `O` narrowed from the hinge side: x its centre's offset along
//!   `across`, y its half width (0: none, both doors shut); z the code of the place whose
//!   directional lights cross the doorway (the exterior's sun and moon; 0: none, so an
//!   interior's directional light lights its own place only); w 0.
//!
//! Axes and signs: a point `p` is *in front* of `P` when `dot(p - O0, n) > 0` and *behind*
//! when it is `< 0`; the current place lies in front, the staged place behind. The opening's
//! up axis is `up = cross(n, across)` (the Rust twin makes `across = normalize(cross(up, n))`,
//! so seen from the front `across` points right). A point `q` of `P` is in `O` when
//! `a = dot(q - O0, across)` and `u = dot(q - O0, up)` have `|a| <= row0.w` and
//! `-row2.w <= u <= row1.w`; in the lit gap when `|a - row4.x| <= row4.y` with the same `u`.

import package::render::{
    mesh_view_bindings as view_bindings,
    mesh_view_types,
    mesh_types::{MESH_FLAGS_PLACE_MASK, MESH_FLAGS_PLACE_SHIFT},
};
@if(!MESHLET_MESH_MATERIAL_PASS)
import package::render::mesh_functions::get_flags;

/// The place code of the fragment `pbr_functions::apply_pbr_lighting` is lighting, set at its
/// start (0, the current place's, before and outside it): `pbr_ambient::ambient_light`, whose
/// callers pass no place, takes its fragment's ambient light by it.
var<private> nvf_fragment_place: u32;

/// The place code in a mesh's flags (`MeshFlags`, `PbrInput::flags`).
fn nvf_place_of(mesh_flags: u32) -> u32 {
    return (mesh_flags & MESH_FLAGS_PLACE_MASK) >> MESH_FLAGS_PLACE_SHIFT;
}

/// The place code of a mesh instance.
@if(!MESHLET_MESH_MATERIAL_PASS)
fn nvf_place_code(instance_index: u32) -> u32 {
    return nvf_place_of(get_flags(instance_index));
}

/// The place code in a light's flags, clustered or directional (bits 8-9 of both).
fn nvf_light_place(light_flags: u32) -> u32 {
    return (light_flags & mesh_view_types::POINT_LIGHT_FLAGS_NVF_PLACE_MASK)
        >> mesh_view_types::POINT_LIGHT_FLAGS_NVF_PLACE_SHIFT;
}

/// Whether `q`, a point of `P` less `O0`, lies in the opening's rectangle centred `centre`
/// along `across`, `half_width` to either side, from the margin below the sill to its height.
fn nvf_in_opening(q: vec3<f32>, centre: f32, half_width: f32) -> bool {
    let rows = view_bindings::view.nvf_place;
    let across = rows[2].xyz;
    let u = dot(q, cross(rows[1].xyz, across));
    return abs(dot(q, across) - centre) <= half_width && u >= -rows[2].w && u <= rows[1].w;
}

/// Rule 3's *through*: `p` lies on the side of `P` away from E's (E current: behind; E
/// staged: in front) and the segment from the eye to `p` meets `P` inside `O`. A point on
/// `P`, or seen from an eye not on E's side, is not through.
fn nvf_through(p: vec3<f32>) -> bool {
    let rows = view_bindings::view.nvf_place;
    // E's side: +1 in front, -1 behind.
    let side = select(1.0, -1.0, rows[3].w > 0.5);
    let o = rows[0].xyz;
    let n = rows[1].xyz;
    let d_p = dot(p - o, n) * side;
    let eye = view_bindings::view.world_position;
    let d_eye = dot(eye - o, n) * side;
    if d_p >= 0.0 || d_eye < 0.0 {
        return false;
    }
    let hit = eye + (p - eye) * (d_eye / (d_eye - d_p));
    return nvf_in_opening(hit - o, 0.0, rows[0].w);
}

/// Rule 3: whether the view draws a fragment of place `code` at `world_pos`. Drawn when the
/// view's mask is off or the code is 0; while warming, when it is E's code; while shown, when
/// it is E's and not through, or X's (the other place's) and through.
fn nvf_drawn(world_pos: vec3<f32>, code: u32) -> bool {
    let state = view_bindings::view.nvf_place[3];
    if state.z < 0.5 || code == 0u {
        return true;
    }
    let e_staged = state.w > 0.5;
    let e_code = u32(select(state.x, state.y, e_staged));
    if state.z < 1.5 {
        return code == e_code;
    }
    let x_code = u32(select(state.y, state.x, e_staged));
    return select(code == e_code, code == x_code, nvf_through(world_pos));
}

/// The place whose lights, ambient light and fog a fragment of place `code` at `world_pos`
/// takes: its own; for code 0 (no place layer: the player's body and arms, and what is drawn
/// whole across the doorway, nvforever places.rs rule 10) while the doorway shows, the place it
/// is seen in: X's where it is through the doorway (`nvf_through`), else E's. So an arm
/// reaching through the doorway takes the room's light past P, a body beside the building
/// keeps the street's, and a door leaf swung in behind P is lit by the room both before and
/// after the crossing (which turns the plane and the roles round together). Code 0 otherwise
/// (lit as the current place).
fn nvf_lighting_place(code: u32, world_pos: vec3<f32>) -> u32 {
    let state = view_bindings::view.nvf_place[3];
    if code != 0u || state.z < 1.5 {
        return code;
    }
    return u32(select(state.x, state.y, (state.w > 0.5) != nvf_through(world_pos)));
}

/// Rule 4: how much of a light of place `light_code` reaches a fragment of place `frag_code`
/// (its `nvf_lighting_place`) at `frag_pos`, 1 or 0. Code 0 counts as the current place's. A
/// light lights its own place's fragments as upstream (1, as everything while the mask is
/// off). It lights the other place's only when it is on its own place's side of `P` (current:
/// in front; staged: behind), the fragment is on the other side, and the segment from the
/// light to the fragment meets `P` inside the lit gap. `light_pos_or_dir` is a point light's
/// position, or with `directional` a directional light's direction towards the light: then the
/// ray from the fragment towards it, and only the lights of row 4's z code cross.
fn nvf_lit_through(
    light_code: u32,
    light_pos_or_dir: vec3<f32>,
    directional: bool,
    frag_pos: vec3<f32>,
    frag_code: u32,
) -> f32 {
    let rows = view_bindings::view.nvf_place;
    if rows[3].z < 0.5 {
        return 1.0;
    }
    let current = u32(rows[3].x);
    let light = select(light_code, current, light_code == 0u);
    if light == select(frag_code, current, frag_code == 0u) {
        return 1.0;
    }
    let in_front = light == current;
    if rows[4].y <= 0.0 || !(in_front || light == u32(rows[3].y)) || (directional && light != u32(rows[4].z)) {
        return 0.0;
    }
    // The light's own side: +1 in front, -1 behind.
    let side = select(-1.0, 1.0, in_front);
    let o = rows[0].xyz;
    let n = rows[1].xyz;
    let d_frag = dot(frag_pos - o, n) * side;
    if d_frag >= 0.0 {
        return 0.0;
    }
    var hit: vec3<f32>;
    if directional {
        let d_dir = dot(light_pos_or_dir, n) * side;
        if d_dir <= 0.0 {
            return 0.0;
        }
        hit = frag_pos - light_pos_or_dir * (d_frag / d_dir);
    } else {
        let d_light = dot(light_pos_or_dir - o, n) * side;
        if d_light < 0.0 {
            return 0.0;
        }
        hit = light_pos_or_dir + (frag_pos - light_pos_or_dir) * (d_light / (d_light - d_frag));
    }
    return select(0.0, 1.0, nvf_in_opening(hit - o, rows[4].x, rows[4].y));
}

/// Whether a fragment of place `code` takes the staged place's ambient light and fog: the
/// mask is on and the code is the staged place's (not 0, not the current place's).
fn nvf_is_staged(code: u32) -> bool {
    let state = view_bindings::view.nvf_place[3];
    return state.z > 0.5 && code != 0u && code == u32(state.y) && code != u32(state.x);
}

/// The ambient light (`Lights::ambient_color`'s encoding) of a fragment of place `code`: the
/// staged place's (`Lights::nvf_staged_ambient`) for its fragments, else the view's.
fn nvf_ambient_of(code: u32) -> vec4<f32> {
    if nvf_is_staged(code) {
        return view_bindings::lights.nvf_staged_ambient;
    }
    return view_bindings::lights.ambient_color;
}

/// The fog of a fragment of place `code`: the staged place's (`Fog::staged`) for its
/// fragments, else the view's.
@if(DISTANCE_FOG)
fn nvf_fog_of(code: u32) -> mesh_view_types::Fog {
    if !nvf_is_staged(code) {
        return view_bindings::fog;
    }
    let s = view_bindings::fog.staged;
    return mesh_view_types::Fog(s.base_color, s.directional_light_color, s.be, s.directional_light_exponent, s.bi, s.mode, s.nvf_params, s);
}
