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
@if(MULTISAMPLED) @group(0) @binding(4) var far_normal: texture_multisampled_2d<f32>;
@if(!MULTISAMPLED) @group(0) @binding(4) var far_normal: texture_2d<f32>;
@if(MULTISAMPLED) @group(0) @binding(5) var far_motion: texture_multisampled_2d<f32>;
@if(!MULTISAMPLED) @group(0) @binding(5) var far_motion: texture_2d<f32>;
@if(MULTISAMPLED) @group(0) @binding(6) var main_depth: texture_depth_multisampled_2d;
@if(!MULTISAMPLED) @group(0) @binding(6) var main_depth: texture_depth_2d;
struct PortalFarUniform {
    corners: array<vec4<f32>, 6>,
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


@vertex
fn vertex(@builtin(vertex_index) vertex_index: u32) -> VertexOutput {
    var out: VertexOutput;
    // The corners are in the main camera's view space (the portal camera sits at its transform).
    // The clipped polygon's corners (portal/far.rs `clip_to_near`) as a triangle fan.
    let k = vertex_index % 3u;
    let corner = far.corners[select(0u, vertex_index / 3u + k, k > 0u)];
    out.world = (far_view.world_from_view * corner).xyz;
    let clip = main_view.clip_from_view * corner;
    out.position = clip;
    out.px = (clip.xy / clip.w * 0.5 + vec2<f32>(0.5)) * main_view.main_pass_viewport.zw;
    return out;
}

struct FragmentOutput {
    @builtin(frag_depth) depth: f32,
    @if(NORMAL_PREPASS) @location(0) normal: vec4<f32>,
    @if(MOTION_PREPASS && NORMAL_PREPASS) @location(1) motion: vec2<f32>,
    @if(MOTION_PREPASS && !NORMAL_PREPASS) @location(0) motion: vec2<f32>,
}

@fragment
fn fragment(in: VertexOutput, @if(MULTISAMPLED) @builtin(sample_index) sample: u32) -> FragmentOutput {
    @if(MULTISAMPLED) let own_depth = textureLoad(main_depth, vec2<i32>(in.position.xy), i32(sample));
    @if(!MULTISAMPLED) let own_depth = textureLoad(main_depth, vec2<i32>(in.position.xy), 0);
    // Reverse-Z: a larger value is nearer. The quad's own pixel holds the quad's depth (equal, to the
    // tolerance); a pixel holding nearer geometry is left alone.
    if in.position.z < own_depth - max(in.position.z, 1e-4) * 5e-4 {
        discard;
    }
    let px = in.position.xy - main_view.main_pass_viewport.xy;
    let far_texel = far.span.xy + px * far.scale.xy;
    @if(MULTISAMPLED) let nd = textureLoad(far_depth, clamp(vec2<i32>(far_texel), vec2<i32>(0), vec2<i32>(textureDimensions(far_depth)) - vec2<i32>(1)), i32(sample));
    @if(!MULTISAMPLED) let nd = textureLoad(far_depth, clamp(vec2<i32>(far_texel), vec2<i32>(0), vec2<i32>(textureDimensions(far_depth)) - vec2<i32>(1)), 0);
    let far_ndc = vec2<f32>((far_texel.x - far.span.x) / far.span.z * 2.0 - 1.0,
                            1.0 - (far_texel.y - far.span.y) / far.span.w * 2.0);
    let view_h = far_view.view_from_clip * vec4<f32>(far_ndc, nd, 1.0);
    // Cleared far depth is sky: a point far along the pixel's own ray, for the motion below.
    let sky_h = far_view.view_from_clip * vec4<f32>(far_ndc, 1e-7, 1.0);
    let view = select(view_h.xyz / view_h.w, normalize(sky_h.xyz / sky_h.w) * 1000.0, nd <= 0.0);
    var out: FragmentOutput;
    let main_clip = main_view.clip_from_view * vec4<f32>(view, 1.0);
    out.depth = select(main_clip.z / main_clip.w, 0.0, nd <= 0.0);
    @if(NORMAL_PREPASS) {
        @if(MULTISAMPLED) let n = textureLoad(far_normal, clamp(vec2<i32>(far_texel), vec2<i32>(0), vec2<i32>(textureDimensions(far_normal)) - vec2<i32>(1)), i32(sample)).rgb;
        @if(!MULTISAMPLED) let n = textureLoad(far_normal, clamp(vec2<i32>(far_texel), vec2<i32>(0), vec2<i32>(textureDimensions(far_normal)) - vec2<i32>(1)), 0).rgb;
        // The prepass holds world-space normals, the same in both views.
        out.normal = vec4<f32>(n, 1.0);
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
