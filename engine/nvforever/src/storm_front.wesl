// Localized storm fronts (storm_front.rs; docs/design/weather-wind.md): while a rain weather
// fades in over a dry one, or out to one, the rain arrives and leaves as a front crossing the land
// with the wind instead of everywhere at once. `nvf_front_share` is the share of the weather's own
// rain at a place (world x, z, game units) against the weather-wide intensity of the moment, the
// same arithmetic in the same order as storm_front.rs `FrontNow::share`: a soft leading edge across
// NVF_FRONT_EDGE units (sprinkles first), a heavier core band just behind it in a thunderstorm, a
// trailing edge when the rain fades out, scaled so the rain behind the front is the weather's full
// rain. 1 exactly when there is no front (`edge.z` <= 0: one uniform test). No bindings and no
// uniform: rain_haze.wesl passes its own. An NVForever adaptation [design; after Weick and Zhou,
// "Simulating Tropical Weather in Far Cry 6", GDC 2022, guide sections 05 and 30: one shared,
// world-anchored weather signal every consumer reads; no code or numbers taken].

// front: begin

// The soft edge's width, the core band's width behind it and the most the share may reach (game
// units; storm_front.rs EDGE_WIDTH, CORE_WIDTH, SHARE_MOST).
const NVF_FRONT_EDGE: f32 = 6144.0;
const NVF_FRONT_CORE: f32 = 8192.0;
const NVF_FRONT_MOST: f32 = 64.0;

// `at`: xy the anchor (world x, z where the change began), zw the heading (unit, downwind);
// `edge`: x the leading edge's distance downwind of the anchor, y the trailing edge's, z the scale
// (the weather's full rain over its rain now; 0: no front), w the core band's gain; `bend`: x the
// bend's wavenumber across the wind (per unit), y its phase, z its amplitude (units).
fn nvf_front_share(xz: vec2<f32>, at: vec4<f32>, edge: vec4<f32>, bend: vec4<f32>) -> f32 {
    if edge.z <= 0.0 {
        return 1.0;
    }
    let rel = xz - at.xy;
    let along = rel.x * at.z + rel.y * at.w;
    let across = rel.x * -at.w + rel.y * at.z;
    let d = along + bend.z * sin(across * bend.x + bend.y);
    let behind = edge.x - d;
    let soft = 0.5 * NVF_FRONT_EDGE;
    let lead = smoothstep(-soft, soft, behind);
    let band = smoothstep(0.0, NVF_FRONT_EDGE, behind) * (1.0 - smoothstep(NVF_FRONT_EDGE, NVF_FRONT_EDGE + NVF_FRONT_CORE, behind));
    let trail = smoothstep(-soft, soft, d - edge.y);
    return min(lead * (1.0 + edge.w * band) * trail * edge.z, NVF_FRONT_MOST);
}

// front: end
