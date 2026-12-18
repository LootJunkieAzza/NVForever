// Aperture mask (nvforever aperture.rs, docs/design/seamless-locations.md #8713):
// with a seam staged, the far world is drawn under the staged root, translated so
// its opening coincides with the near world's. Both worlds are on screen, layered
// alike, so each fragment is kept only on its own side of the opening: far-world
// fragments only where the view ray passes through the opening rectangle, near
// fragments seen through the opening dropped (the far world shows there instead).
//
// Imported only with the shader def NVF_APERTURE, which a view's pipelines have
// exactly when its mesh view bind group holds binding 57 (bevy_pbr
// mesh_view_bindings.rs `NvfApertureBindings`). Every fragment that writes colour
// or depth calls `nvf_aperture_discard` under that def.
//
// Shadow exception (deliberate): depth-only shadow passes have no fragment stage
// to discard in, so far-world casters keep casting. That is what keeps the far
// street's shadows continuous across the seam swap.
//
// Bevy world axes throughout (y up); positions in game units.

struct NvfAperture {
    // The opening plane (in the near world's frame, Bevy space): xyz unit normal,
    // w = -dot(origin, normal).
    plane: vec4<f32>,
    // The opening's bottom centre (xyz); w unused.
    origin: vec4<f32>,
    // The width axis (xyz unit) and the opening's half width (w), measured from
    // `origin`, the bottom centre.
    axis_u: vec4<f32>,
    // The up axis (xyz unit) and the opening's height (w).
    axis_v: vec4<f32>,
    // x: active (1 masked, 0 not); y: near place slot (1=A, 2=B, 3=C);
    // z: far place slot; w unused.
    params: vec4<f32>,
    // The view's world position (Bevy space), filled each frame by the host for
    // the main view; the mask is judged from here.
    eye: vec4<f32>,
}

@group(0) @binding(57) var<uniform> nvf_aperture: NvfAperture;

// Discard the fragment at world position `p` (mesh flags `flags`, bits 16-17 the
// place slot, bit 18 exempt) when it is on the wrong side of the opening for its
// place, seen from the uniform's eye. Slot 0 and exempt fragments are never masked.
fn nvf_aperture_discard(p: vec3<f32>, flags: u32) {
    let eye = nvf_aperture.eye.xyz;
    if nvf_aperture.params.x == 0.0 {
        return;
    }
    let slot = (flags >> 16u) & 3u;
    if slot == 0u {
        return;
    }
    if (flags & (1u << 18u)) != 0u {
        return;
    }
    let n = nvf_aperture.plane.xyz;
    let d_eye = dot(eye, n) + nvf_aperture.plane.w;
    let d_p = dot(p, n) + nvf_aperture.plane.w;
    var through = false;
    if (d_eye >= 0.0 && d_p < 0.0) || (d_eye < 0.0 && d_p >= 0.0) {
        // The view segment crosses the plane: through the opening only where the
        // crossing falls inside the rectangle.
        let t = d_eye / (d_eye - d_p);
        let rel = mix(eye, p, t) - nvf_aperture.origin.xyz;
        let u = dot(rel, nvf_aperture.axis_u.xyz);
        let v = dot(rel, nvf_aperture.axis_v.xyz);
        through = abs(u) <= nvf_aperture.axis_u.w && v >= 0.0 && v <= nvf_aperture.axis_v.w;
    }
    let far = u32(nvf_aperture.params.z);
    if (slot == far) != through {
        discard;
    }
}
