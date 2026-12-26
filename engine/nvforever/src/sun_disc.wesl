// A texture spread over the angular square of half-size atan(half_tan) around the sun
// (as on a billboard facing the camera), added as colour × alpha.
fn sun_uv(dir: vec3<f32>, sd: vec3<f32>, half_tan: f32) -> vec2<f32> {
    let c = dot(dir, sd);
    if c <= 0.0 {
        return vec2(-1.0);
    }
    // Point on the plane through the sun's direction, perpendicular to it.
    let p = dir / c - sd;
    var up = vec3(0.0, 1.0, 0.0);
    if abs(sd.y) > 0.999 {
        up = vec3(0.0, 0.0, 1.0);
    }
    let u = normalize(cross(up, sd));
    let v = cross(sd, u);
    return vec2(dot(p, u), -dot(p, v)) / (2.0 * half_tan) + 0.5;
}

// Both the dome and the cloud lab must read the same warped, alpha-weighted texel.
fn sun_at_uv(t: texture_2d<f32>, s: sampler, uv: vec2<f32>, disc: vec3<f32>) -> vec3<f32> {
    if any(uv < vec2(0.0)) || any(uv > vec2(1.0)) {
        return vec3(0.0);
    }
    if disc.x > 1.0 {
        // The middle (radius disc.y) drawn disc.x times as large, easing back to the texture's
        // own scale further out; the radius read never falls as the radius drawn grows.
        let q = uv - 0.5;
        let r = length(q);
        let edge = disc.x * disc.y;
        let scale = mix(1.0 / disc.x, 1.0, smoothstep(edge * 1.2, min(edge * 4.0, 0.48), r));
        let w = textureSampleLevel(t, s, q * scale + 0.5, 0.0);
        return w.rgb * w.a * mix(1.0, disc.z, smoothstep(edge * 0.85, edge * 1.15, r));
    }
    let texel = textureSampleLevel(t, s, uv, 0.0);
    return texel.rgb * texel.a;
}

// [design] Only the excess over the nearby halo. The four samples lie outside
// the bright middle, in the same drawn UV space as the warp above. Use a single
// colour for the whole centre so there is no seam where the radial direction flips.
fn sun_peak(t: texture_2d<f32>, s: sampler, uv: vec2<f32>, disc: vec3<f32>) -> vec3<f32> {
    let edge = select(8.0 / 512.0, disc.x * disc.y, disc.x > 1.0);
    let r = length(uv - 0.5) / edge;
    if r >= 1.6 {
        return vec3<f32>(0.0);
    }
    let h = edge * 1.5;
    let halo = 0.25 * (
        sun_at_uv(t, s, vec2<f32>(0.5 + h, 0.5), disc) +
        sun_at_uv(t, s, vec2<f32>(0.5 - h, 0.5), disc) +
        sun_at_uv(t, s, vec2<f32>(0.5, 0.5 + h), disc) +
        sun_at_uv(t, s, vec2<f32>(0.5, 0.5 - h), disc));
    let excess = max(sun_at_uv(t, s, uv, disc) - halo, vec3<f32>(0.0));
    return excess * (1.0 - smoothstep(0.85, 1.6, r));
}
