// A lightning flash lit inside the cloud it strikes from (cloud_flash.rs; Advanced weather). A
// helper module: no bindings, its callers pass what it reads. An engineering choice of
// NVForever's own for the enhanced look [design].

// cloud_flash.rs CORE_GAIN, RIM_GAIN, DOME_FLOOR, DOME_PEAK, DOME_SPREAD, DOME_ON (a test compares them).
const CLOUD_FLASH_CORE: f32 = 1.6;
const CLOUD_FLASH_RIM: f32 = 0.12;
const CLOUD_FLASH_DOME_FLOOR: f32 = 0.35;
const CLOUD_FLASH_DOME_PEAK: f32 = 2.0;
const CLOUD_FLASH_DOME_SPREAD: f32 = 0.12;
const CLOUD_FLASH_DOME_ON: f32 = 4.0;

// The glow a flash adds to a pixel of the far image (cloud_flash.rs `glow`, the same
// arithmetic): `light` the published premultiplied light with its transmittance in a, `dir` the
// view ray (unit), `flash` the flash's light (w 1 while on), `at` the place from the camera (w the
// inverse of its radius). Brightest where the ray passes nearest the place, weighted by the cloud
// the ray met; none in clear sky. Added after the history is written, so it leaves no trace there.
fn nvf_cloud_flash_glow(light: vec4<f32>, dir: vec3<f32>, flash: vec4<f32>, at: vec4<f32>) -> vec3<f32> {
    let a = clamp(1.0 - light.a, 0.0, 1.0);
    if flash.w < 0.5 || a <= 0.0 {
        return vec3<f32>(0.0);
    }
    let along = max(dot(at.xyz, dir), 0.0);
    let near = length(dir * along - at.xyz);
    let body = a * (0.4 + 0.6 * a);
    return flash.rgb * body * (CLOUD_FLASH_CORE * exp(-near * at.w) + CLOUD_FLASH_RIM);
}

// The dome layers' lobe for a view direction `dir` (unit), from the sky's `preset.zw`
// (cloud_flash.rs `dome_code`: the place's direction x, and z plus CLOUD_FLASH_DOME_ON; 0 off):
// the flat flash glow times this, between CLOUD_FLASH_DOME_FLOOR and CLOUD_FLASH_DOME_PEAK, and
// 1 while off (cloud_flash.rs `dome_gain`, the same arithmetic).
fn nvf_cloud_flash_dome(dir: vec3<f32>, code: vec2<f32>) -> f32 {
    if code.y < CLOUD_FLASH_DOME_ON - 1.5 {
        return 1.0;
    }
    let x = code.x;
    let z = code.y - CLOUD_FLASH_DOME_ON;
    let to = vec3<f32>(x, sqrt(max(1.0 - x * x - z * z, 0.0)), z);
    let c = clamp(dot(dir, to), -1.0, 1.0);
    return CLOUD_FLASH_DOME_FLOOR + (CLOUD_FLASH_DOME_PEAK - CLOUD_FLASH_DOME_FLOOR) * exp((c - 1.0) / CLOUD_FLASH_DOME_SPREAD);
}
