// Volumetric clouds (volumetric_clouds.rs; docs/design/graphics-enhanced.md §3.23, a
// prototype): the fragment of the sky proxy (the dome's own mesh, drawn depth-Equal on it).
// The slab is no longer marched here: the volumetric medium's trace pass (medium.rs,
// medium_trace.wesl) marched it before the main pass into the far buffer, and this fragment
// reads that buffer where its own view ray lies (medium_upsample.wesl) and writes it
// premultiplied over the sky dome, the stars and the moon. The colour is the weather's linear
// colours, as sky.wesl's are, mapped through the shared tonemapper input (nvf_assets tone_input.wesl) as the sky's
// are, once, here. An engineering choice, not the original
// game's.

import bevy_pbr::render::{forward_io::VertexOutput, mesh_view_bindings::view};
import nvforever::medium_upsample::{medium_screen_uv, medium_far, medium_far_bicubic};
import nvf_assets::tone_input::to_tonemap_input_each;
import nvforever::sun_disc::{sun_uv, sun_peak};

// volumetric_clouds.rs CloudComposeUniform: x the view's tonemapper curve (lights.rs
// `ToneCurve::code`: 1 the colour goes in as it is, for display values clipped or, under
// Physical lighting, linear light; 0 the Tony inverse); y 1 to hold (nothing added: the proxy is drawn so that its pipeline is
// made, while the flat layers still show); z 1 for bicubic upsampling (Physical lighting);
// w the main view's sun mode (volumetric_clouds.rs `sun_lab`, 11 ships; 0 off). The last three
// vectors mirror the live dome's sun while w is set.
struct CloudCompose {
    flags: vec4<f32>,
    disc_dir: vec4<f32>,
    disc_rgb: vec4<f32>,
    disc_warp: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> compose: CloudCompose;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var far_light: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var far_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var sun_texture: texture_2d<f32>;

fn cloud_radiance(colour: vec3<f32>) -> vec3<f32> {
    return to_tonemap_input_each(colour, compose.flags.x);
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    if compose.flags.y > 0.5 {
        return vec4<f32>(0.0);
    }
    let uv = medium_screen_uv(view.unjittered_clip_from_world, in.world_position.xyz);
    var c: vec4<f32>;
    if compose.flags.z > 0.5 {
        c = medium_far_bicubic(far_light, far_sampler, uv);
    } else {
        c = medium_far(far_light, far_sampler, uv);
    }
    // Measure the actual reconstructed T. Include a grey calibration strip (T = u^2)
    // through the same tonemapper as the sky, with more precision near opaque.
    let mode = compose.flags.w;
    let trans = 1.0 - c.a;
    if mode == 3.0 {
        let value = select(sqrt(trans), uv.x, uv.y < 0.035);
        return vec4<f32>(vec3<f32>(value), 1.0);
    }
    // A texel with next to no coverage (a bilinear silhouette's edge) adds nothing: its colour
    // cannot be divided out to convert, and passed on unconverted it would add linear light in
    // the framebuffer's tonemapper-input space. Premultiplied, zero leaves the sky as it was
    // (to 1e-4 of it).
    if c.a <= 1e-4 {
        return vec4<f32>(0.0);
    }
    // [design] The sun through the clouds (volumetric_clouds.rs `sun_lab` gives the reasoning).
    // Physical HDR only. The blend adds T * dome, including T * core. Cancel just
    // the unwanted part in signed linear light, leaving cloud, texture and glare
    // untouched. Mode 7 should therefore match disabling the core on the dome.
    if mode >= 4.0 && trans < 1.0 {
        let ray = normalize(in.world_position.xyz - view.world_position.xyz);
        let sd = normalize(compose.disc_dir.xyz);
        let mu = dot(ray, sd);
        // The enlarged fair disc can extend beyond the analytic core. Enclose
        // the peak's 1.6 radii before projecting or sampling the climate texture.
        let edge = select(8.0 / 512.0, compose.disc_warp.x * compose.disc_warp.y, compose.disc_warp.x > 1.0);
        let reach = 3.2 * compose.disc_rgb.w * edge;
        let sample_peak = mode >= 9.0 && compose.disc_warp.w > 0.5 && trans < 0.45 &&
            mu > 0.0 && mu * mu * (1.0 + reach * reach) >= 1.0;
        if mu > 0.99978 || sample_peak {
            let core = smoothstep(0.99978, 0.99993, mu) * 18.0;
            var keep = smoothstep(0.10, 0.45, trans);
            if mode == 7.0 { keep = 0.0; }
            var removed = compose.disc_rgb.rgb * (core * trans * (1.0 - keep));
            if sample_peak {
                let uv_sun = sun_uv(ray, sd, compose.disc_rgb.w);
                let peak = sun_peak(sun_texture, far_sampler, uv_sun, compose.disc_warp.xyz);
                let strength = min(1.0, 0.5 + 0.25 * (mode - 9.0));
                let peak_keep = select(keep, smoothstep(0.025, 0.12, trans), mode == 12.0);
                removed += compose.disc_rgb.rgb * peak * (2.4 * strength * trans * (1.0 - peak_keep));
            }
            return vec4<f32>(c.rgb - removed, c.a);
        }
    }
    // Convert to the framebuffer's lighting space before compositing.
    return vec4<f32>(cloud_radiance(c.rgb / c.a) * c.a, c.a);
}
