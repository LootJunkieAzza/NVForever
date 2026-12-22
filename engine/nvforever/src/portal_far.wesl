// The opening's pixels in the main view's depth and other prepass outputs, with the far
// world's values and the gate plane's out (portal.rs): the quad's rasterization is discarded
// where nearer main-view depth won, so near geometry past the gate plane is untouched. The
// main pass keeps the quad's own depth, which hides what stands behind the gate plane.

import bevy_render::view::View;

@group(0) @binding(0) var<uniform> main_view: View;
@group(0) @binding(1) var<uniform> far_view: View;
@group(0) @binding(2) var<uniform> far: PortalFarUniform;
@if(MULTISAMPLED) @group(0) @binding(3) var far_depth: texture_depth_multisampled_2d;
@if(!MULTISAMPLED) @group(0) @binding(3) var far_depth: texture_depth_2d;
@if(MULTISAMPLED) @group(0) @binding(4) var far_normal: texture_multisampled_2d;
@if(!MULTISAMPLED) @group(0) @binding(4) var far_normal: texture_2d<f32>;
@if(MULTISAMPLED) @group(0) @binding(5) var far_motion: texture_multisampled_2d;
@if(!MULTISAMPLED) @group(0) @binding(5) var far_motion: texture_2d<f32>;
@if(MULTISAMPLED) @group(0) @binding(6) var main_depth: texture_depth_multisampled_2d;
@if(!MULTISAMPLED) @group(0) @binding(6) var main_depth: texture_depth_2d;
struct PortalFarUniform {
    corners: array<vec4<f32>, 4>,
    previous_clip_from_world: mat4x4<f32>,
    // Far rect origin (xy) and size (zw) in the portal target, the far target's size over
    // the main pass's size (`scale`), and 1 when previous matrices are valid (`motion_on`).
    span: vec4<f32>,
    scale: vec4<f32>,
}

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) px: vec2<f32>,
}

@if(MULTISAMPLED) fn sample_at() -> i32 {
    return i32(@builtin(sample_index));
}

@vertex
fn vertex(@builtin(vertex_index) vertex_index: u32) -> VertexOutput {
    var out: VertexOutput;
    let world = far_view.world_from_view * far.corners[vertex_index];
    out.world = world.xyz;
    let clip = main_view.clip_from_view * world;
    out.position = clip;
    out.px = (clip.xy / clip.w * 0.5 + vec2<f32>(0.5)) * main_view.main_pass_viewport.zw;
    return out;
}

struct FragmentOutput {
    @builtin(frag_depth) depth: f32,
    @if(NORMAL_PREPASS) @location(0) normal: vec4<f32>,
    @if(MOTION_PREPASS) @if(NORMAL_PREPASS) @location(1) motion: vec2<f32>,
    @if(MOTION_PREPASS) @if(!NORMAL_PREPASS) @location(0) motion: vec2<f32>,
}

@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    @if(MULTISAMPLED) let own_depth = textureLoad(main_depth, vec2<i32>(in.position.xy), sample_at());
    @if(!MULTISAMPLED) let own_depth = textureLoad(main_depth, vec2<i32>(in.position.xy), 0);
    if in.position.z <= own_depth + max(in.position.z, 1e-4) * 5e-4 {
        discard;
    }
    let px = in.position.xy - main_view.main_pass_viewport.xy;
    let far_texel = far.span.xy + px * far.scale.xy;
    @if(MULTISAMPLED) let nd = textureLoad(far_depth, clamp(vec2<i32>(far_texel), vec2<i32>(0), vec2<i32>(textureDimensions(far_depth)) - vec2<i32>(1)), sample_at());
    @if(!MULTISAMPLED) let nd = textureLoad(far_depth, clamp(vec2<i32>(far_texel), vec2<i32>(0), vec2<i32>(textureDimensions(far_depth)) - vec2<i32>(1)), 0);
    let far_ndc = vec2<f32>((far_texel.x - far.span.x) / far.span.z * 2.0 - 1.0,
                            1.0 - (far_texel.y - far.span.y) / far.span.w * 2.0);
    let view_h = far_view.view_from_clip * vec4<f32>(far_ndc, nd, 1.0);
    let view = select(view_h.xyz / view_h.w, vec3<f32>(far_ndc.x, far_ndc.y, -1.0), nd <= 0.0);
    var out: FragmentOutput;
    let main_clip = main_view.clip_from_view * vec4<f32>(view, 1.0);
    out.depth = select(main_clip.z / main_clip.w, 0.0, nd <= 0.0);
    @if(NORMAL_PREPASS) {
        @if(MULTISAMPLED) let n = textureLoad(far_normal, clamp(vec2<i32>(far_texel), vec2<i32>(0), vec2<i32>(textureDimensions(far_normal)) - vec2<i32>(1)), sample_at()).rgb;
        @if(!MULTISAMPLED) let n = textureLoad(far_normal, clamp(vec2<i32>(far_texel), vec2<i32>(0), vec2<i32>(textureDimensions(far_normal)) - vec2<i32>(1)), 0).rgb;
        let world_normal = (far_view.world_from_view * vec4<f32>(n * 2.0 - 1.0, 0.0)).xyz;
        out.normal = vec4<f32>(world_normal * 0.5 + vec3<f32>(0.5), 1.0);
    }
    @if(MOTION_PREPASS) {
        out.motion = vec2<f32>(0.0);
        if far.scale.w > 0.5 {
            if nd <= 0.0 {
                let dir = (far_view.world_from_view * vec4<f32>(normalize(view), 0.0)).xyz;
                let cur = main_view.unjittered_clip_from_world * vec4<f32>(dir, 0.0);
                let prev = far.previous_clip_from_world * vec4<f32>(dir, 0.0);
                out.motion = ((cur.xy / cur.w) - (prev.xy / prev.w)) * vec2<f32>(0.5, -0.5);
            } else {
                let world = far_view.world_from_view * vec4<f32>(view, 1.0);
                let cur = main_view.unjittered_clip_from_world * world;
                let prev = far.previous_clip_from_world * world;
                out.motion = ((cur.xy / cur.w) - (prev.xy / prev.w)) * vec2<f32>(0.5, -0.5);
            }
        }
    }
    return out;
}
