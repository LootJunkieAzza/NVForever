// Local lights on the rain (rain_light.rs; docs/design/weather-wind.md §4 "Close by"): the light a
// falling drop or a splash sends to the eye from the lamps near the camera. Imported as
// `nvforever::rain_light` by the shaders that draw rain near the camera; rain_light.rs holds the
// same arithmetic for the CPU and its tests compare them.
//
// The table (rain_light.rs `RainLightGpu`, Rgba32Float, one row, read with textureLoad): texel 0
// x the lights in it (0: nothing to do), y 1 under Physical lighting (its falloff) else the game's;
// then three texels a light: xyz its place (Bevy world), w its range; rgb its light on a white
// surface at full in the scene's own units (display values in Classic, linear in Physical),
// already weighed, w the cosine of a spot's inner angle (-1 for a point light); xyz the way a spot
// points, w the cosine of its outer angle (-2 for a point light).
//
// No bindings here: the function takes the table. An engineering choice of NVForever's own, not
// the original game's [design].

// rain_light.rs MAX_LIGHTS, PHASE_BACK, PHASE_FORWARD, MOST.
const NVF_RAIN_LIGHT_MAX: i32 = 16;
const NVF_RAIN_LIGHT_BACK: f32 = 0.4;
const NVF_RAIN_LIGHT_FORWARD: f32 = 3.0;
const NVF_RAIN_LIGHT_MOST: f32 = 6.0;
// rain_light.rs SIDE_SOFT.
const NVF_RAIN_LIGHT_SIDE_SOFT: f32 = 0.25;

struct RainLit {
    // The light sent to the eye (scene units), at most NVF_RAIN_LIGHT_MOST a channel.
    colour: vec3<f32>,
    // The mean way to the lights, each by how much it gives; its length (0..1) is how much of
    // the light comes one way.
    toward: vec3<f32>,
}

// The engine's falloff for the lighting (lights/display_shader.rs GAME_ATTENUATION,
// PHYSICAL_ATTENUATION): 0 at the range.
fn nvf_rain_light_falloff(d2: f32, r2: f32, physical: bool) -> f32 {
    let u = d2 / max(r2, 1.0e-6);
    if physical {
        let w = clamp(1.0 - u * u, 0.0, 1.0);
        return w * w * (0.22 / (u + 0.09));
    }
    return clamp(1.0 - u, 0.0, 1.0);
}

// How much of a light coming from `to_light` a drop sends along `to_eye`: the most with the light
// straight behind the drop as seen, light passing through a drop mostly forwards.
fn nvf_rain_light_phase(to_light: vec3<f32>, to_eye: vec3<f32>) -> f32 {
    let behind = clamp(0.5 - 0.5 * dot(to_light, to_eye), 0.0, 1.0);
    let b2 = behind * behind;
    return NVF_RAIN_LIGHT_BACK + (NVF_RAIN_LIGHT_FORWARD - NVF_RAIN_LIGHT_BACK) * (b2 * b2);
}

// The lights of `table` at `world` (Bevy), seen along `to_eye` (unit, from the place to the eye).
// A falling drop has no side: every light in range counts.
fn nvf_rain_light(table: texture_2d<f32>, world: vec3<f32>, to_eye: vec3<f32>) -> RainLit {
    return nvf_rain_light_facing(table, world, to_eye, vec3<f32>(0.0));
}

// How much of a light coming from `to_light` reaches spray standing on a surface of normal `n`: 1
// on the surface's side, 0 from NVF_RAIN_LIGHT_SIDE_SOFT (a cosine) below its plane, so a lamp
// under an awning does not light the splashes on the awning's top. `n` zero: 1 for every light
// [design: an NVForever adaptation; the spray stands a few units off its surface, so the edge is
// soft].
fn nvf_rain_light_side(n: vec3<f32>, to_light: vec3<f32>) -> f32 {
    return clamp(1.0 + dot(n, to_light) / NVF_RAIN_LIGHT_SIDE_SOFT, 0.0, 1.0);
}

// As `nvf_rain_light` for spray on a surface of normal `n` (unit; zero for none): each light
// weighed by `nvf_rain_light_side`. The impacts light every part of one splash (crown, foot,
// droplets thrown from it) with one call at the splash's foot, so they agree.
fn nvf_rain_light_facing(table: texture_2d<f32>, world: vec3<f32>, to_eye: vec3<f32>, n: vec3<f32>) -> RainLit {
    let head = textureLoad(table, vec2<i32>(0, 0), 0);
    let count = clamp(i32(head.x), 0, NVF_RAIN_LIGHT_MAX);
    if count == 0 {
        return RainLit(vec3<f32>(0.0), vec3<f32>(0.0));
    }
    let physical = head.y > 0.5;
    var colour = vec3<f32>(0.0);
    var toward = vec3<f32>(0.0);
    var total = 0.0;
    for (var i = 0; i < count; i += 1) {
        let at = textureLoad(table, vec2<i32>(1 + 3 * i, 0), 0);
        let offset = at.xyz - world;
        let d2 = dot(offset, offset);
        let r2 = at.w * at.w;
        if d2 >= r2 {
            continue;
        }
        let light = textureLoad(table, vec2<i32>(2 + 3 * i, 0), 0);
        let cone = textureLoad(table, vec2<i32>(3 + 3 * i, 0), 0);
        let to_light = offset / sqrt(max(d2, 1.0e-4));
        let s = clamp((dot(cone.xyz, -to_light) - cone.w) / max(light.w - cone.w, 1.0e-4), 0.0, 1.0);
        let e = max(light.rgb, vec3<f32>(0.0)) * (nvf_rain_light_falloff(d2, r2, physical) * s * s * nvf_rain_light_side(n, to_light));
        let weight = dot(e, vec3<f32>(0.2126, 0.7152, 0.0722));
        colour += e * nvf_rain_light_phase(to_light, to_eye);
        toward += to_light * weight;
        total += weight;
    }
    return RainLit(min(colour, vec3<f32>(NVF_RAIN_LIGHT_MOST)), toward / max(total, 1.0e-4));
}
