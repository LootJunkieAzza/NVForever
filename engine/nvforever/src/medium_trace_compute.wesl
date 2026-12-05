import nvforever::volumetric_clouds_march::{CloudVolume, MediumRay, vc_horizon_fade, vc_refined_spans, vc_trace_refined};

struct MediumTrace {
    world_from_clip: mat4x4<f32>,
    origin: vec4<f32>,
    grid: vec4<f32>,
    tiles: vec4<f32>,
}

@group(0) @binding(0) var<uniform> medium: MediumTrace;
@group(0) @binding(1) var<uniform> volume: CloudVolume;
@group(0) @binding(2) var noise_base: texture_3d<f32>;
@group(0) @binding(3) var noise_sampler: sampler;
@group(0) @binding(4) var noise_erosion: texture_3d<f32>;

@group(1) @binding(0) var depth_pyramid: texture_2d<f32>;
@group(1) @binding(1) var out_light: texture_storage_2d<rgba16float, write>;
@group(1) @binding(2) var out_distance: texture_storage_2d<r32float, write>;

const F16_ONE_FROM: f32 = 0.99975586;
const EMPTY_DISTANCE: f32 = -1.0;
const OCCLUDED_DISTANCE: f32 = -2.0;

var<workgroup> wg_active: atomic<u32>;
var<workgroup> wg_compact: array<u32, 64>;

fn medium_tile_occluded(tile: vec2<u32>, side: u32) -> bool {
    // Default-mode tiles.w is the conservative opaque-sky depth bound.
    let sky_cutoff = medium.tiles.w;
    if sky_cutoff <= 0.0 {
        return false;
    }
    let pyr_base = textureDimensions(depth_pyramid, 0);
    if all(pyr_base == vec2<u32>(1u)) {
        return false;
    }
    let fsize = max(medium.grid.xy, vec2<f32>(1.0));
    // Dilate by one full tile on every side (3x3 resolve neighborhood) plus 2 half-res texels
    // (~4 full-res pixels) to cover bilinear upsample and 4x MSAA silhouette edges.
    let margin = f32(side) + 2.0;
    let uv_min = clamp((vec2<f32>(tile) * f32(side) - margin) / fsize, vec2<f32>(0.0), vec2<f32>(1.0));
    let uv_max = clamp((vec2<f32>(tile + vec2<u32>(1u)) * f32(side) + margin) / fsize, vec2<f32>(0.0), vec2<f32>(1.0));
    let mip = min(4u, textureNumLevels(depth_pyramid) - 1u);
    let mip_size = vec2<i32>(textureDimensions(depth_pyramid, i32(mip)));
    let p_min = clamp(vec2<i32>(floor(uv_min * vec2<f32>(mip_size))), vec2<i32>(0), mip_size - vec2<i32>(1));
    let p_max = clamp(vec2<i32>(floor(uv_max * vec2<f32>(mip_size))), vec2<i32>(0), mip_size - vec2<i32>(1));
    var min_d = 1.0;
    for (var py = p_min.y; py <= p_max.y; py++) {
        for (var px = p_min.x; px <= p_max.x; px++) {
            min_d = min(min_d, textureLoad(depth_pyramid, vec2<i32>(px, py), i32(mip)).r);
        }
    }
    return min_d > sky_cutoff;
}

fn medium_cloud_empty(v: CloudVolume) -> bool {
    // These two conditions give zero extinction or zero ray length. Small cover can
    // still contribute to the march and is handled by the normal sampling path.
    return v.march.z <= 0.0 || v.slab.z <= 0.0;
}

fn medium_ray_dir(frag: vec2<f32>) -> vec3<f32> {
    let uv = frag / max(medium.grid.xy, vec2<f32>(1.0));
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let p = medium.world_from_clip * vec4<f32>(ndc, 1.0, 1.0);
    return normalize(p.xyz / p.w);
}

fn medium_corner(tile: vec2<u32>, size: vec2<u32>, phase: u32, side: u32) -> vec2<u32> {
    let w = clamp(size.x - min(side * tile.x, size.x), 1u, side);
    let h = clamp(size.y - min(side * tile.y, size.y), 1u, side);
    if side == 3u {
        if w == 3u && h == 3u {
            let p = phase % 9u;
            let col = p % 3u;
            return vec2<u32>((col + tile.y) % 3u, (p / 3u + col + tile.x) % 3u);
        }
        let p = phase % (w * h);
        let col = p % w;
        return vec2<u32>((col + tile.y) % w, (p / w + col + tile.x) % h);
    }
    let k = (phase + ((tile.x + tile.y) & 1u)) & 3u;
    let odd = k & 1u;
    let row = k >> 1u;
    let x = select(0u, select(odd, odd ^ row, h == 2u), w == 2u);
    let y = select(0u, select(odd, row, w == 2u), h == 2u);
    return vec2<u32>(x, y);
}

fn medium_offset(texel: vec2<u32>, phase: u32, mode: u32, cycle: u32) -> f32 {
    if mode == 3u {
        return 0.5;
    }
    let p = vec2<f32>(texel);
    let turn = 0.6180339887 * f32((phase / max(cycle, 1u)) % 64u);
    if mode == 2u {
        return fract(fract(52.9829189 * fract(dot(p, vec2<f32>(0.06711056, 0.00583715)))) + turn);
    }
    let spatial = fract(0.5 + p.x * 0.7548776662 + p.y * 0.5698402910);
    if mode == 1u {
        return spatial;
    }
    return fract(spatial + turn);
}

@compute @workgroup_size(8, 8, 1)
fn medium_trace_tiles_compute(
    @builtin(workgroup_id) wg: vec3<u32>,
    @builtin(local_invocation_id) local_id: vec3<u32>,
    @builtin(local_invocation_index) lid: u32,
) {
    // All lanes, including edge lanes outside the target, reach both barriers.
    if lid == 0u {
        atomicStore(&wg_active, 0u);
    }
    workgroupBarrier();

    let out_dim = textureDimensions(out_light);
    let tile = wg.xy * vec2<u32>(8u, 8u) + local_id.xy;
    let in_bounds = tile.x < out_dim.x && tile.y < out_dim.y;
    let size = vec2<u32>(max(medium.grid.xy, vec2<f32>(1.0)));
    let phase = u32(medium.tiles.x);
    let side = clamp(u32(medium.tiles.z), 1u, 3u);

    var ray_active = false;
    var write_dist = EMPTY_DISTANCE;
    if in_bounds {
        if medium_tile_occluded(tile, side) {
            write_dist = OCCLUDED_DISTANCE;
        } else if !medium_cloud_empty(volume) {
            let texel = side * tile + medium_corner(tile, size, phase, side);
            let dir = medium_ray_dir(vec2<f32>(texel) + 0.5);
            let ray = MediumRay(medium.origin.xyz, dir, 0.0, medium.grid.w, medium.origin.w);
            let spans = vc_refined_spans(ray, volume);
            if (spans.y > spans.x && vc_horizon_fade(spans.x, volume.slab.w) > 0.0)
                || (spans.w > spans.z && vc_horizon_fade(spans.z, volume.slab.w) > 0.0)
            {
                ray_active = true;
            }
        }
    }
    if ray_active {
        let slot = atomicAdd(&wg_active, 1u);
        wg_compact[slot] = lid;
    } else if in_bounds {
        textureStore(out_light, vec2<i32>(tile), vec4<f32>(0.0, 0.0, 0.0, 1.0));
        textureStore(out_distance, vec2<i32>(tile), vec4<f32>(write_dist, 0.0, 0.0, 0.0));
    }
    workgroupBarrier();

    // A lane's compacted index is independent of the source tile. Each original
    // active tile occurs exactly once and inactive tiles were already cleared.
    let active_count = atomicLoad(&wg_active);
    if active_count == 0u || lid >= active_count {
        return;
    }
    let orig_lid = wg_compact[lid];
    let orig_tile = wg.xy * vec2<u32>(8u, 8u) + vec2<u32>(orig_lid & 7u, orig_lid >> 3u);
    let texel = side * orig_tile + medium_corner(orig_tile, size, phase, side);
    let dir = medium_ray_dir(vec2<f32>(texel) + 0.5);
    let ray = MediumRay(medium.origin.xyz, dir, 0.0, medium.grid.w, medium.origin.w);
    let s = vc_trace_refined(ray, medium_offset(texel, phase, u32(medium.tiles.y), side * side), noise_base, noise_sampler, noise_erosion, volume);
    if s.transmittance >= F16_ONE_FROM {
        textureStore(out_light, vec2<i32>(orig_tile), vec4<f32>(0.0, 0.0, 0.0, 1.0));
        textureStore(out_distance, vec2<i32>(orig_tile), vec4<f32>(EMPTY_DISTANCE, 0.0, 0.0, 0.0));
    } else {
        textureStore(out_light, vec2<i32>(orig_tile), vec4<f32>(s.colour, s.transmittance));
        textureStore(out_distance, vec2<i32>(orig_tile), vec4<f32>(s.hit_distance, 0.0, 0.0, 0.0));
    }
}
