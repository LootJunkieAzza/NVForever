// Volumetric clouds (volumetric_clouds.rs; docs/design/graphics-enhanced.md §3.23, a
// prototype): the fragment of the sky proxy (the dome's own mesh, drawn depth-Equal on it).
// The slab is no longer marched here: the volumetric medium's trace pass (medium.rs,
// medium_trace.wesl) marched it before the main pass into the far buffer, and this fragment
// reads that buffer where its own view ray lies (medium_upsample.wesl) and writes it
// premultiplied over the sky dome, the stars and the moon. The colour is the weather's linear
// colours, as sky.wesl's are, mapped through the shared tonemapper input (nvf_assets tone_input.wesl) as the sky's
// are, once, here. An engineering choice, not the original
// game's.
//
// Placed view (NVF_PLACES, a view that shows another place through a seamless door): the
// trace is a pass of its own over the screen (medium.rs), not a mesh, and is seen only through
// this proxy, a mesh drawn only outdoors (VOLUME_LAYER, slot A's code, as the sky's parts):
// the fragment starts with the doorway's mask (bevy_pbr nvf_places.wesl) at the proxy's own
// place, as sky.wesl's, so the clouds show where the dome they lie on shows.

import bevy_pbr::render::{forward_io::VertexOutput, mesh_view_bindings::view};
import nvforever::medium_upsample::{medium_screen_uv, medium_far};
import nvf_assets::tone_input::to_tonemap_input_each;
@if(NVF_PLACES) import bevy_pbr::render::nvf_places::{nvf_drawn, nvf_place_code};

// volumetric_clouds.rs CloudComposeUniform: x the view's tonemapper curve (lights.rs
// `ToneCurve::code`: 1 the colour goes in as it is, for display values clipped or, under
// Physical lighting, linear light; 0 the Tony inverse); y 1 to hold (nothing added: the proxy is drawn so that its pipeline is
// made, while the flat layers still show); z, w unused.
struct CloudCompose {
    flags: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> compose: CloudCompose;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var far_light: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var far_sampler: sampler;

fn cloud_radiance(colour: vec3<f32>) -> vec3<f32> {
    return to_tonemap_input_each(colour, compose.flags.x);
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    @if(NVF_PLACES) if !nvf_drawn(in.world_position.xyz, nvf_place_code(in.instance_index)) {
        discard;
    }
    if compose.flags.y > 0.5 {
        return vec4<f32>(0.0);
    }
    let uv = medium_screen_uv(view.unjittered_clip_from_world, in.world_position.xyz);
    let c = medium_far(far_light, far_sampler, uv);
    // A texel with next to no coverage (a bilinear silhouette's edge) adds nothing: its colour
    // cannot be divided out to convert, and passed on unconverted it would add linear light in
    // the framebuffer's tonemapper-input space. Premultiplied, zero leaves the sky as it was
    // (to 1e-4 of it).
    if c.a <= 1e-4 {
        return vec4<f32>(0.0);
    }
    // Convert to the framebuffer's lighting space before compositing.
    return vec4<f32>(cloud_radiance(c.rgb / c.a) * c.a, c.a);
}
