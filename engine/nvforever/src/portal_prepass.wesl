// The portal quad's depth-prepass fragment (portal.rs `prepass_fragment_shader`):
// Bevy's default prepass fragment (`bevy_pbr` prepass.wesl) plus the same
// screen-door discard across the opening's bottom line as `portal.wesl`, so
// the near terrain behind the quad shows through in depth as well as colour
// (a quad fragment kept in the prepass would depth-cull the terrain the main
// pass's discard is meant to reveal). `BASE_UV` and `FADE_PX` must match
// portal.wesl's.

import bevy_pbr::prepass::io::{VertexOutput, FragmentOutput};
@if(MOTION_VECTOR_PREPASS) import bevy_pbr::render::mesh_view_bindings::view;
@if(MOTION_VECTOR_PREPASS) import bevy_pbr::prepass::bindings::previous_view_uniforms;
@if(DEFERRED_PREPASS) import bevy_pbr::render::rgb9e5::vec3_to_rgb9e5_;

const FADE_PX: f32 = 24.0;
const BASE_UV: f32 = 0.125;

fn portal_ign(p: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(p, vec2<f32>(0.06711056, 0.00583715))));
}

@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    let rows_from_line = (in.uv.y - BASE_UV) / max(fwidth(in.uv.y), 1e-6);
    if rows_from_line < FADE_PX * 0.5 {
        let keep = clamp((rows_from_line + FADE_PX * 0.5) / FADE_PX, 0.0, 1.0);
        if portal_ign(in.position.xy) > keep {
            discard;
        }
    }
    var out: FragmentOutput;

    @if(NORMAL_PREPASS)
    out.normal = vec4(in.world_normal * 0.5 + vec3(0.5), 1.0);

    @if(UNCLIPPED_DEPTH_ORTHO_EMULATION)
    out.frag_depth = in.unclipped_depth;

    @if(MOTION_VECTOR_PREPASS) {
        let clip_position_t = view.unjittered_clip_from_world * in.world_position;
        let clip_position = clip_position_t.xy / clip_position_t.w;
        let previous_clip_position_t = previous_view_uniforms.unjittered_clip_from_world * in.previous_world_position;
        let previous_clip_position = previous_clip_position_t.xy / previous_clip_position_t.w;
        out.motion_vector = (clip_position - previous_clip_position) * vec2(0.5, -0.5);
    }

    @if(DEFERRED_PREPASS) {
        out.deferred = vec4(0u, vec3_to_rgb9e5_(vec3(1.0, 0.0, 1.0)), 0u, 0u);
        out.deferred_lighting_pass_id = 1u;
    }

    return out;
}
