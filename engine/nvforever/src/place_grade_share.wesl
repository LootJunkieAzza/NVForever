// The placed view's added light (place_grade.rs, seamless doors #5771): right after the
// transparent pass, at the main pass's own resolution (before an upscaler, the temporal
// anti-aliasing and the light glow), the share of each pixel's light that the transparent
// shapes added over the opaque frame (place_grade.rs copies it before the transparent pass), per
// channel. The grade pass (place_grade.wesl) grades that share of a pixel seen through the
// doorway as the place the eye is in, and the rest, the room's own surfaces, as the room.

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;
import bevy_render::view::View;

// The picture after the transparent pass and the opaque frame before it, both laid out as the
// main texture (the main pass draws into `view.main_pass_viewport`).
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var behind: texture_2d<f32>;
@group(0) @binding(2) var<uniform> view: View;

@fragment
fn added_share(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let p = vec2<i32>(view.main_pass_viewport.xy + floor(in.position.xy));
    let c = max(textureLoad(picture, p, 0).rgb, vec3<f32>(0.0));
    let o = max(textureLoad(behind, p, 0).rgb, vec3<f32>(0.0));
    return vec4<f32>(clamp((c - o) / max(c, vec3<f32>(1e-6)), vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
