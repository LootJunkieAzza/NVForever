// The placed view's grade (place_grade.rs, seamless doors #5771): while a seamless door shows
// the staged place, each pixel is graded with the image-space grade of the place it shows, by
// the mask's own rule (bevy_pbr nvf_places.wesl, rule 3) on the surface the depth prepass
// holds there: through the doorway, the other place's (X's), else that of the place the eye is
// in (E's). A pixel with no surface (the sky, the staged interior's backdrop) belongs to the
// place its ray reaches through or past the opening. Under multisampling, an edge pixel mixes
// both grades by its samples. The grade is imagespace.wesl's; the pixels come out marked as the
// Pip-Boy's screen is (its SCREEN_MARK), so the grade pass after this one lays only the screen's
// effects over them, and the Pip-Boy's own screen keeps out of both.

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;

// place_grade.rs `PlaceGrade`.
struct PlaceGrade {
    // The view's mask (bevy_render NvfPlaceMask, nvf_places.wesl): [0] the opening's sill
    // centre, its half width; [1] the plane's front normal (towards the current place), the
    // opening's height; [2] its across axis, how far below the sill it reaches; [3] the current
    // and staged place's codes, the phase, 1 when E is the staged place; [4] the lit gap.
    rows: array<vec4<f32>, 5>,
    // World (draw space) from clip space.
    world_from_clip: mat4x4<f32>,
    // The eye (draw space); w 1 while the pass grades.
    eye: vec4<f32>,
    // E's and X's grade: saturation, contrast, the luminance contrast turns round, brightness;
    // the tint's colour and amount.
    e_grade: vec4<f32>,
    e_tint: vec4<f32>,
    x_grade: vec4<f32>,
    x_tint: vec4<f32>,
}

@group(0) @binding(0) var screen: texture_2d<f32>;
@group(0) @binding(1) var screen_sampler: sampler;
@group(0) @binding(2) var<uniform> place: PlaceGrade;
@if(MULTISAMPLED) @group(0) @binding(3) var depth: texture_depth_multisampled_2d;
@if(!MULTISAMPLED) @group(0) @binding(3) var depth: texture_depth_2d;

// imagespace.wesl's mark of the Pip-Boy's screen, and the luminance weights of its grade.
const SCREEN_MARK: f32 = 0.25;
const LUMA: vec3<f32> = vec3<f32>(0.2125, 0.7154, 0.0721);

fn to_srgb(c: vec3<f32>) -> vec3<f32> {
    return select(1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055, c * 12.92, c <= vec3(0.0031308));
}

fn to_linear(c: vec3<f32>) -> vec3<f32> {
    return select(pow((c + 0.055) / 1.055, vec3(2.4)), c / 12.92, c <= vec3(0.04045));
}

// Rule 3's *through* for the surface at clip-space depth `d` under the screen point `ndc`: it
// lies on the side of the doorway's plane away from E's, and the ray from the eye meets the
// plane inside the opening. The point is taken in homogeneous form, `w` times its offset from
// the eye, so a point at infinity (depth 0: the sky, the backdrop) is its ray's direction.
fn through(ndc: vec2<f32>, d: f32) -> bool {
    // E's side: +1 in front of the plane, -1 behind.
    let side = select(1.0, -1.0, place.rows[3].w > 0.5);
    let o = place.rows[0].xyz;
    let n = place.rows[1].xyz * side;
    let eye = place.eye.xyz;
    let d_eye = dot(eye - o, n);
    let h = place.world_from_clip * vec4<f32>(ndc, d, 1.0);
    let q = h.xyz - eye * h.w;
    let qn = dot(q, n);
    // The eye on X's side sees nothing through; the point must lie beyond the plane.
    if d_eye < 0.0 || qn >= -d_eye * h.w {
        return false;
    }
    // Where the ray meets the plane, against the opening's rectangle (nvf_places.wesl
    // `nvf_in_opening`).
    let hit = eye + q * (d_eye / -qn) - o;
    let across = place.rows[2].xyz;
    let up = dot(hit, cross(place.rows[1].xyz, across));
    return abs(dot(hit, across)) <= place.rows[0].w && up >= -place.rows[2].w && up <= place.rows[1].w;
}

// The share of the pixel's surface that lies through the doorway: 0 or 1, or under
// multisampling the share of its samples.
fn through_share(uv: vec2<f32>) -> f32 {
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let dims = vec2<i32>(textureDimensions(depth));
    let p = clamp(vec2<i32>(uv * vec2<f32>(dims)), vec2<i32>(0), dims - 1);
    var samples = 1;
    @if(MULTISAMPLED) {
        samples = i32(textureNumSamples(depth));
    }
    var count = 0.0;
    for (var i = 0; i < samples; i++) {
        @if(MULTISAMPLED) let d = textureLoad(depth, p, i);
        @if(!MULTISAMPLED) let d = textureLoad(depth, p, 0);
        if through(ndc, d) {
            count += 1.0;
        }
    }
    return count / f32(samples);
}

// imagespace.wesl's grade on display values: saturation, tint, brightness, contrast.
fn graded(c: vec3<f32>, grade: vec4<f32>, tint: vec4<f32>) -> vec3<f32> {
    let lum = dot(c, LUMA);
    var o = mix(vec3<f32>(lum), c, grade.x);
    o = mix(o, lum * tint.rgb, tint.a);
    o = o * grade.w;
    o = mix(vec3<f32>(grade.z), o, grade.y);
    return clamp(o, vec3<f32>(0.0), vec3<f32>(1.0));
}

// The same on the light above 1 of an HDR output (imagespace.wesl's `excess`): no contrast.
fn graded_excess(e: vec3<f32>, grade: vec4<f32>, tint: vec4<f32>) -> vec3<f32> {
    let lum = dot(e, LUMA);
    var o = mix(vec3<f32>(lum), e, grade.x);
    o = mix(o, lum * tint.rgb, tint.a);
    return max(o * grade.w, vec3<f32>(0.0));
}

@fragment
fn place_grade(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let src = textureSampleLevel(screen, screen_sampler, in.uv, 0.0);
    // The Pip-Boy's screen: no grade.
    if abs(src.a - SCREEN_MARK) < 0.02 {
        return src;
    }
    let k = through_share(in.uv);
    let c = to_srgb(clamp(src.rgb, vec3<f32>(0.0), vec3<f32>(1.0)));
    let excess = max(src.rgb - vec3<f32>(1.0), vec3<f32>(0.0));
    let shown = mix(graded(c, place.e_grade, place.e_tint), graded(c, place.x_grade, place.x_tint), k);
    let above = mix(graded_excess(excess, place.e_grade, place.e_tint), graded_excess(excess, place.x_grade, place.x_tint), k);
    return vec4<f32>(to_linear(shown) + above, SCREEN_MARK);
}
