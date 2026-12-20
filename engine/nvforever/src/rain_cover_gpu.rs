//! The weather's cover on the GPU (rain_cover.rs; docs/design/weather-wind.md §4 "Roofs"): the
//! cover grid's sub-squares as one texture every rain shader near the camera reads, and the
//! shader module that reads it (rain_cover.wesl, imported as `nvforever::rain_cover`).
//!
//! - **The texture** ([`CoverGpu`]): Rgba32Float, [`TEXTURE_WIDTH`] x [`TEXTURE_HEIGHT`],
//!   not filterable, read with `textureLoad` only (no sampler, no storage buffer: weak devices
//!   lack those in the vertex stage). Its first [`GRID_ROWS`] rows are `CoverGrid::fine_texels`',
//!   the rest from [`SLANT_ROW`] the wind-aligned layer's (`SlantLayer::texels`, [`SLANT_SIDE`] +
//!   1 wide), then from [`DEEP_ROW`] the second surfaces' (`Depths::texels_into`, a square of
//!   [`FINE_SIDE`] at the grid's texel places). Made in `RenderStartup` with nothing known (every
//!   drop draws, no splash lands), written in `PrepareResources` only in a frame the grid, the
//!   layer or the second surfaces changed (each its own generation, each its own rectangle): the
//!   queue's writes go ahead of the frame's command buffers. No readback.
//! - **The functions** (rain_cover.wesl): `nvf_rain_open` (1 open, 0 sheltered, soft across an
//!   edge, tested along the drop's slanted path: a layer line where it holds, else upwind over the
//!   grid), `nvf_rain_shelter` (with its confidence), `nvf_rain_known`, `nvf_rain_top` and
//!   `nvf_rain_surface`; the level-aware `nvf_rain_open_level`, `nvf_rain_shelter_level`,
//!   `nvf_rain_shelter_level_coarse` (each place's slab from its measured underside) and
//!   `nvf_rain_receiver` (the lower floor under a measured slab). Their CPU twins here
//!   ([`rain_open`], [`rain_shelter`], [`rain_shelter_level`], [`rain_receiver`], [`rain_known`],
//!   [`rain_top`], [`rain_surface`]) run the same arithmetic on the texels for the tests.
//! - Without `RainCoverPlugin` (no game running) the texture stays empty: nothing is known.
//!
//! Cost [design, not measured]: about 150 KB written in a frame the grid changed (a few times a
//! second while it fills, nothing on a still scene), 17 KB in one the layer changed (while it
//! fills after a change of wind), 147 KB in one the second surfaces' answers changed (while
//! columns are measured, at most two a frame); 346 KB of texture. The `_level` functions read one
//! more texel (the second surface) at each grid place they read. `nvf_rain_open` reads the layer's head and
//! one to four lines; where a line holds that is all; else one texel straight down (four near a
//! sub-square's side) and at most 23 more along a slanted path, stopping above the highest known
//! top.

use crate::rain_cover::{DEEP_ROW, FINE_SIDE, GRID_ROWS, SLANT_ROW, SLANT_SIDE, TEXTURE_HEIGHT, TEXTURE_WIDTH};
use bevy::asset::{load_internal_asset, uuid_handle};
use bevy::prelude::*;
use bevy::render::render_resource::{
    Extent3d, Origin3d, TexelCopyBufferLayout, TexelCopyTextureInfo, Texture, TextureDataOrder, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages, TextureView, TextureViewDescriptor,
};
use bevy::render::renderer::{RenderDevice, RenderQueue};
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderStartup, RenderSystems};

const SHADER: Handle<Shader> = uuid_handle!("8c4f2a61-3e7b-4d9a-b5c2-91f0d6e3a7b4");

/// The cover texture in the render world (module notes).
#[derive(Resource)]
pub struct CoverGpu {
    pub texture: Texture,
    pub view: TextureView,
}

/// The texels to write, in the render world, and the generations they are of: the grid's rows
/// and the layer's. The staging vectors and the bytes are kept from write to write, so a
/// change of the grid or the layer allocates nothing once they have grown.
#[derive(Resource, Default)]
struct CoverUpload {
    generation: Option<u64>,
    pending: bool,
    texels: Vec<[f32; 4]>,
    layer_generation: Option<u64>,
    layer_pending: bool,
    layer_texels: Vec<[f32; 4]>,
    deep_generation: Option<u64>,
    deep_pending: bool,
    deep_texels: Vec<[f32; 4]>,
    bytes: Vec<u8>,
}

pub struct RainCoverGpuPlugin;

impl Plugin for RainCoverGpuPlugin {
    fn build(&self, app: &mut App) {
        load_internal_asset!(app, SHADER, "rain_cover.wesl", |s, _| Shader::from_wesl(s, "embedded://nvforever/rain_cover.wesl"));
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else { return };
        render_app
            .init_resource::<CoverUpload>()
            .add_systems(RenderStartup, init_cover)
            .add_systems(ExtractSchedule, extract_cover)
            .add_systems(Render, write_cover.in_set(RenderSystems::PrepareResources));
    }
}

fn init_cover(mut commands: Commands, device: Res<RenderDevice>, queue: Res<RenderQueue>) {
    let texture = device.create_texture_with_data(
        &queue,
        &TextureDescriptor {
            label: Some("rain_cover"),
            size: Extent3d { width: TEXTURE_WIDTH, height: TEXTURE_HEIGHT, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba32Float,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        },
        TextureDataOrder::LayerMajor,
        // Nothing known: every drop draws, no splash lands.
        &vec![0u8; (TEXTURE_WIDTH * TEXTURE_HEIGHT * 16) as usize],
    );
    let view = texture.create_view(&TextureViewDescriptor::default());
    commands.insert_resource(CoverGpu { texture, view });
}

/// The grid's fine texels and the layer's when each changed since the last write.
fn extract_cover(mut upload: ResMut<CoverUpload>, cover: Extract<Option<Res<crate::rain_cover::RainCover>>>) {
    let Some(cover) = cover.as_deref() else { return };
    let upload = &mut *upload;
    let generation = cover.grid.generation();
    if upload.generation != Some(generation) {
        upload.generation = Some(generation);
        cover.grid.fine_texels_into(&mut upload.texels);
        upload.pending = true;
    }
    let generation = cover.layer.generation();
    if upload.layer_generation != Some(generation) {
        upload.layer_generation = Some(generation);
        cover.layer.texels_into(&mut upload.layer_texels);
        upload.layer_pending = true;
    }
    let generation = cover.deep.generation();
    if upload.deep_generation != Some(generation) {
        upload.deep_generation = Some(generation);
        cover.deep.texels_into(&mut upload.deep_texels);
        upload.deep_pending = true;
    }
}

/// A rectangle of texels (`wide` x `high`, row by row) into the texture at row `row`, through
/// `bytes` (kept by the caller).
fn write_rows(gpu: &CoverGpu, queue: &RenderQueue, texels: &[[f32; 4]], bytes: &mut Vec<u8>, row: u32, (wide, high): (u32, u32)) {
    if texels.len() != (wide * high) as usize {
        return;
    }
    bytes.clear();
    bytes.extend(texels.iter().flatten().flat_map(|v| v.to_le_bytes()));
    queue.write_texture(
        TexelCopyTextureInfo { origin: Origin3d { x: 0, y: row, z: 0 }, ..gpu.texture.as_image_copy() },
        bytes.as_slice(),
        TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(wide * 16), rows_per_image: Some(high) },
        Extent3d { width: wide, height: high, depth_or_array_layers: 1 },
    );
}

/// The texels into the texture, before the frame is drawn.
fn write_cover(mut upload: ResMut<CoverUpload>, gpu: Option<Res<CoverGpu>>, queue: Res<RenderQueue>) {
    let Some(gpu) = gpu else { return };
    let upload = &mut *upload;
    if std::mem::take(&mut upload.pending) {
        write_rows(&gpu, &queue, &upload.texels, &mut upload.bytes, 0, (TEXTURE_WIDTH, GRID_ROWS));
    }
    if std::mem::take(&mut upload.layer_pending) {
        write_rows(&gpu, &queue, &upload.layer_texels, &mut upload.bytes, SLANT_ROW, (SLANT_SIDE as u32 + 1, SLANT_SIDE as u32));
    }
    if std::mem::take(&mut upload.deep_pending) {
        write_rows(&gpu, &queue, &upload.deep_texels, &mut upload.bytes, DEEP_ROW, (FINE_SIDE as u32, FINE_SIDE as u32));
    }
}

// rain_cover.wesl's functions, line for line, on `CoverGrid::fine_texels` (for the tests). -------

#[cfg(test)]
mod twin {
    use crate::rain_cover::deep::THIN;
    use crate::rain_cover::slant::{SLANT_CELL, SLANT_MIN, SLANT_TOL};
    use crate::rain_cover::{CONFIDENCE_DOWN, CONFIDENCE_SLANT, CONFIDENCE_STALE, DEEP_ROW, FAR, FINE, FINE_SIDE, MARGIN, NO_TOP, SLAB, SLANT_ROW, SLANT_SIDE, SUB};
    use bevy::prelude::*;

    pub const SOFT: f32 = 6.0;
    pub const SOFT_EDGE: f32 = 4.0;
    pub const STEPS: i32 = 35;
    pub const STEP: f32 = 16.0;
    pub const EVEN: i32 = 24;
    pub const GROW: f32 = 1.3;
    pub const COARSE_STEPS: i32 = 9;
    pub const COARSE_STEP: f32 = 32.0;
    pub const COARSE_GROW: f32 = 1.5;

    /// A texel; 0 past the rows given (the grid's alone: no layer).
    fn load(texels: &[[f32; 4]], x: i32, y: i32) -> Vec4 {
        texels.get((y * FINE_SIDE + x) as usize).map_or(Vec4::ZERO, |t| Vec4::from_array(*t))
    }

    fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
        let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    fn mix(a: f32, b: f32, t: f32) -> f32 {
        a * (1.0 - t) + b * t
    }

    pub fn measure(texels: &[[f32; 4]], world: Vec3, slant: Vec2, coarse: bool) -> Vec2 {
        measure_level(texels, world, slant, coarse, false)
    }

    pub fn measure_level(texels: &[[f32; 4]], world: Vec3, slant: Vec2, coarse: bool, level: bool) -> Vec2 {
        let line = slanted(texels, world, slant);
        if line.y >= 1.0 {
            return Vec2::new(line.x, CONFIDENCE_SLANT);
        }
        let open = if coarse { path(texels, world, slant, COARSE_STEPS, COARSE_STEP, 1, COARSE_GROW, level) } else { path(texels, world, slant, STEPS, STEP, EVEN, GROW, level) };
        let sure = grid_sure(texels, world, slant);
        Vec2::new(mix(open, line.x, line.y), mix(sure, CONFIDENCE_SLANT, line.y))
    }

    pub fn mark(t: Vec4) -> Vec3 {
        if t.w < 0.5 {
            return Vec3::ZERO;
        }
        let code = (t.w.round() as i32 - 1).max(0);
        Vec3::new(1.0, if code >= 4 { 1.0 } else { 0.0 }, (code % 4) as f32)
    }

    fn grid_sure(texels: &[[f32; 4]], world: Vec3, slant: Vec2) -> f32 {
        let m = mark(texel(texels, Vec2::new(world.x, -world.z)));
        if m.x < 0.5 {
            return 0.0;
        }
        if m.y > 0.5 {
            return CONFIDENCE_STALE;
        }
        mix(CONFIDENCE_SLANT, CONFIDENCE_DOWN, smoothstep(0.0, SLANT_MIN, slant.length()))
    }

    fn line(texels: &[[f32; 4]], u: Vec2) -> Vec4 {
        let cell = (u / SLANT_CELL).floor();
        if !(cell.x.abs() < FAR && cell.y.abs() < FAR) {
            return Vec4::ZERO;
        }
        let (cx, cy) = (cell.x as i32, cell.y as i32);
        let t = load(texels, cx.rem_euclid(SLANT_SIDE), cy.rem_euclid(SLANT_SIDE) + SLANT_ROW as i32);
        if t.w > 0.5 && t.y as i32 == cx && t.z as i32 == cy {
            t
        } else {
            Vec4::ZERO
        }
    }

    fn line_answer(t: Vec4, y: f32, drift: f32, highest: f32) -> Vec2 {
        if t.w < 0.5 {
            return Vec2::new(1.0, 0.0);
        }
        let open = 1.0 - smoothstep(0.0, SOFT, (t.x - MARGIN) - y);
        let reach = (mix(highest, t.x, 1.0 - open) - y).max(0.0);
        Vec2::new(open, 1.0 - smoothstep(0.5 * SLANT_TOL, SLANT_TOL, drift * reach))
    }

    pub fn slanted(texels: &[[f32; 4]], world: Vec3, slant: Vec2) -> Vec2 {
        let head = load(texels, SLANT_SIDE, SLANT_ROW as i32);
        if head.w < 0.5 {
            return Vec2::new(1.0, 0.0);
        }
        let summary = load(texels, 0, FINE_SIDE);
        let highest = if summary.w > 0.5 { summary.x } else { FAR };
        let drift = (slant - Vec2::new(head.x, head.y)).length();
        let u = Vec2::new(world.x, -world.z) + Vec2::new(head.x, -head.y) * (world.y - head.z);
        let q = u / SLANT_CELL;
        let f = q - q.floor();
        let toward = Vec2::new(if f.x >= 0.5 { 1.0 } else { -1.0 }, if f.y >= 0.5 { 1.0 } else { -1.0 });
        let edge = f.min(Vec2::ONE - f) * SLANT_CELL;
        let w = 0.5 * (Vec2::ONE - (edge / SOFT_EDGE).clamp(Vec2::ZERO, Vec2::ONE));
        let a = line_answer(line(texels, u), world.y, drift, highest);
        if w.x.max(w.y) <= 0.0 {
            return a;
        }
        let next = toward * SLANT_CELL;
        let bx = line_answer(line(texels, u + Vec2::new(next.x, 0.0)), world.y, drift, highest);
        let by = line_answer(line(texels, u + Vec2::new(0.0, next.y)), world.y, drift, highest);
        let bxy = line_answer(line(texels, u + next), world.y, drift, highest);
        // rain_cover.wesl: each line's openness counts by how far it holds.
        let held = mix(mix(a.y, bx.y, w.x), mix(by.y, bxy.y, w.x), w.y);
        let open = mix(mix(a.x * a.y, bx.x * bx.y, w.x), mix(by.x * by.y, bxy.x * bxy.y, w.x), w.y);
        Vec2::new(if held > 1.0e-4 { open / held } else { 1.0 }, held)
    }

    pub fn texel(texels: &[[f32; 4]], g: Vec2) -> Vec4 {
        let fine = (g / FINE).floor();
        if !(fine.x.abs() < FAR && fine.y.abs() < FAR) {
            return Vec4::ZERO;
        }
        let (fx, fy) = (fine.x as i32, fine.y as i32);
        let t = load(texels, fx.rem_euclid(FINE_SIDE), fy.rem_euclid(FINE_SIDE));
        let square = (fine / SUB as f32).floor();
        if t.w > 0.5 && t.y as i32 == square.x as i32 && t.z as i32 == square.y as i32 {
            t
        } else {
            Vec4::ZERO
        }
    }

    pub fn block_soft(texels: &[[f32; 4]], g: Vec2, lo: f32, hi: f32, level: bool) -> f32 {
        let q = g / FINE;
        let f = q - q.floor();
        let toward = Vec2::new(if f.x >= 0.5 { 1.0 } else { -1.0 }, if f.y >= 0.5 { 1.0 } else { -1.0 });
        let edge = f.min(Vec2::ONE - f) * FINE;
        let w = 0.5 * (Vec2::ONE - (edge / SOFT_EDGE).clamp(Vec2::ZERO, Vec2::ONE));
        let b = block_at(texels, g, lo, hi, level);
        if w.x.max(w.y) <= 0.0 {
            return b;
        }
        let next = toward * FINE;
        let bx = block_at(texels, g + Vec2::new(next.x, 0.0), lo, hi, level);
        let by = block_at(texels, g + Vec2::new(0.0, next.y), lo, hi, level);
        let bxy = block_at(texels, g + next, lo, hi, level);
        mix(mix(b, bx, w.x), mix(by, bxy, w.x), w.y)
    }

    /// rain_cover.wesl `nvf_rain_deep`.
    pub fn deep(texels: &[[f32; 4]], g: Vec2, t: Vec4) -> Vec4 {
        if t.w < 0.5 {
            return Vec4::ZERO;
        }
        let f = (g / FINE).floor();
        let (fx, fy) = (f.x as i32, f.y as i32);
        let d = load(texels, fx.rem_euclid(FINE_SIDE), fy.rem_euclid(FINE_SIDE) + DEEP_ROW as i32);
        if d.w > 0.5 && (d.z - t.x).abs() <= MARGIN {
            d
        } else {
            Vec4::ZERO
        }
    }

    /// rain_cover.wesl `nvf_rain_bottom`.
    fn bottom(texels: &[[f32; 4]], g: Vec2, t: Vec4, level: bool) -> f32 {
        if level {
            let d = deep(texels, g, t);
            if d.w > 0.5 {
                return d.x.min(t.x - THIN);
            }
        }
        t.x - SLAB
    }

    /// rain_cover.wesl `nvf_rain_block_at`.
    fn block_at(texels: &[[f32; 4]], g: Vec2, lo: f32, hi: f32, level: bool) -> f32 {
        let t = texel(texels, g);
        if t.w < 0.5 {
            return 0.0;
        }
        let overlap = hi.min(t.x - MARGIN) - lo.max(bottom(texels, g, t, level));
        smoothstep(0.0, SOFT, overlap)
    }

    /// rain_cover.wesl `nvf_rain_receiver`.
    pub fn receiver(texels: &[[f32; 4]], world: Vec3) -> Vec3 {
        let g = Vec2::new(world.x, -world.z);
        let t = texel(texels, g);
        if t.w < 0.5 {
            return Vec3::new(NO_TOP, 0.0, 0.0);
        }
        let d = deep(texels, g, t);
        if d.w > 0.5 && world.y < d.x - MARGIN {
            return Vec3::new(d.y, (d.w.round() as i32 - 1).max(0) as f32, 1.0);
        }
        Vec3::new(t.x, mark(t).z, 1.0)
    }

    pub fn open(texels: &[[f32; 4]], world: Vec3, slant: Vec2) -> f32 {
        measure(texels, world, slant, false).x
    }

    pub fn open_coarse(texels: &[[f32; 4]], world: Vec3, slant: Vec2) -> f32 {
        measure(texels, world, slant, true).x
    }

    pub fn surface(texels: &[[f32; 4]], world: Vec3) -> f32 {
        mark(texel(texels, Vec2::new(world.x, -world.z))).z
    }

    #[allow(clippy::too_many_arguments)]
    fn path(texels: &[[f32; 4]], world: Vec3, slant: Vec2, steps: i32, first: f32, even: i32, grow: f32, level: bool) -> f32 {
        let summary = load(texels, 0, FINE_SIDE);
        if summary.w < 0.5 {
            return 1.0;
        }
        let highest = summary.x - MARGIN;
        let g = Vec2::new(world.x, -world.z);
        let s = slant.length();
        let leans = s > 1.0e-4;
        let way = if leans { Vec2::new(-slant.x, slant.y) / s.max(1.0e-4) } else { Vec2::ZERO };
        let rise = 1.0 / s.max(1.0e-4);
        let mut gone = 0.5 * first;
        let mut stride = first;
        let mut hi = world.y + if leans { gone * rise } else { FAR };
        let mut blocked = block_soft(texels, g, world.y, hi, level);
        for k in 1..steps {
            let lo = hi;
            if lo > highest || blocked >= 1.0 {
                break;
            }
            hi = world.y + (gone + stride) * rise;
            blocked = blocked.max(block_at(texels, g + way * (gone + 0.5 * stride), lo, hi, level));
            gone += stride;
            if k >= even {
                stride *= grow;
            }
        }
        1.0 - blocked
    }

    pub fn known(texels: &[[f32; 4]], world: Vec3) -> f32 {
        if texel(texels, Vec2::new(world.x, -world.z)).w > 0.5 {
            1.0
        } else {
            0.0
        }
    }

    pub fn top(texels: &[[f32; 4]], world: Vec3) -> f32 {
        let t = texel(texels, Vec2::new(world.x, -world.z));
        if t.w > 0.5 {
            t.x
        } else {
            NO_TOP
        }
    }
}

/// rain_cover.wesl `nvf_rain_open` on the CPU.
#[cfg(test)]
pub fn rain_open(texels: &[[f32; 4]], world: Vec3, slant: Vec2) -> f32 {
    twin::open(texels, world, slant)
}

/// rain_cover.wesl `nvf_rain_shelter` (and with `coarse`, `nvf_rain_shelter_coarse`) on the CPU.
#[cfg(test)]
pub fn rain_shelter(texels: &[[f32; 4]], world: Vec3, slant: Vec2, coarse: bool) -> Vec2 {
    twin::measure(texels, world, slant, coarse)
}

/// rain_cover.wesl `nvf_rain_surface` on the CPU.
#[cfg(test)]
pub fn rain_surface(texels: &[[f32; 4]], world: Vec3) -> f32 {
    twin::surface(texels, world)
}

/// rain_cover.wesl `nvf_rain_known` on the CPU.
#[cfg(test)]
pub fn rain_known(texels: &[[f32; 4]], world: Vec3) -> f32 {
    twin::known(texels, world)
}

/// rain_cover.wesl `nvf_rain_top` on the CPU.
#[cfg(test)]
pub fn rain_top(texels: &[[f32; 4]], world: Vec3) -> f32 {
    twin::top(texels, world)
}

/// rain_cover.wesl `nvf_rain_shelter_level` (and with `coarse`, `nvf_rain_shelter_level_coarse`)
/// on the CPU.
#[cfg(test)]
pub fn rain_shelter_level(texels: &[[f32; 4]], world: Vec3, slant: Vec2, coarse: bool) -> Vec2 {
    twin::measure_level(texels, world, slant, coarse, true)
}

/// rain_cover.wesl `nvf_rain_receiver` on the CPU.
#[cfg(test)]
pub fn rain_receiver(texels: &[[f32; 4]], world: Vec3) -> Vec3 {
    twin::receiver(texels, world)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rain_cover::slant::scene::Scene;
    use crate::rain_cover::slant::{SLANT_CELL, SLANT_MIN, SLANT_TOL};
    use crate::rain_cover::{CoverGrid, RainCover, Surface, CONFIDENCE_DOWN, CONFIDENCE_SLANT, CONFIDENCE_STALE, FINE, FINE_SIDE, MARGIN, NO_TOP, RAYS_PER_FRAME, SLAB, SQUARE, SQUARES, SUB};

    /// A grid about game `eye` filled by `height` (game x, y to the surface's height).
    fn grid(eye: Vec2, height: impl Fn(Vec2) -> f32) -> CoverGrid {
        let mut g = CoverGrid::default();
        for _ in 0..SQUARES * 3 {
            if g.sample(eye, RAYS_PER_FRAME, |at| Some(height(at))) == 0 {
                break;
            }
        }
        g
    }

    /// Bevy world from game (x, y) and a height.
    fn bevy(x: f32, y: f32, z: f32) -> Vec3 {
        Vec3::new(x, z, -y)
    }

    /// The slant of a drop the wind blows towards game +x (Bevy +x): `s` across per unit fall.
    fn towards_east(s: f32) -> Vec2 {
        Vec2::new(s, 0.0)
    }

    #[test]
    fn nothing_known_is_open_and_has_no_top() {
        let texels = CoverGrid::default().fine_texels();
        assert_eq!(rain_open(&texels, bevy(10.0, 10.0, -500.0), Vec2::ZERO), 1.0);
        assert_eq!(rain_known(&texels, bevy(10.0, 10.0, 0.0)), 0.0);
        assert_eq!(rain_top(&texels, bevy(10.0, 10.0, 0.0)), NO_TOP);
    }

    /// The twins read the place's own square, at negative places too, and nothing in a slot a
    /// ring's wrap gave to another square.
    #[test]
    fn the_functions_read_the_places_own_square() {
        let eye = Vec2::new(-5000.0, -7000.0);
        let g = grid(eye, |p| if p.x < -5000.0 { 120.0 } else { -40.0 });
        let texels = g.fine_texels();
        for (x, y) in [(-5100.0, -7000.0), (-4900.0, -7100.0), (-6400.0, -8300.0), (-3700.0, -5600.0)] {
            let top = g.top(x, y).unwrap();
            assert_eq!(rain_top(&texels, bevy(x, y, 0.0)), top, "{x} {y}");
            assert_eq!(rain_known(&texels, bevy(x, y, 0.0)), 1.0);
        }
        // A place a whole ring away shares the slot, not the square.
        let wrapped = Vec2::new(-5100.0 + SQUARE * crate::rain_cover::SIDE as f32, -7000.0);
        assert_eq!(rain_known(&texels, bevy(wrapped.x, wrapped.y, 0.0)), 0.0);
        assert_eq!(rain_open(&texels, bevy(wrapped.x, wrapped.y, -10_000.0), Vec2::ZERO), 1.0);
        assert_eq!(rain_top(&texels, bevy(f32::NAN, 0.0, 0.0)), NO_TOP);
    }

    /// Straight down: anything known above blocks, the ground and above it is open; a drop just
    /// at the margin is open.
    #[test]
    fn straight_rain_is_blocked_by_anything_above() {
        let eye = Vec2::new(16.0, 16.0);
        // A flat roof at 300 over game x in [0, 256), y in [-256, 256); ground at 0.
        let roof = |p: Vec2| if (0.0..256.0).contains(&p.x) && (-256.0..256.0).contains(&p.y) { 300.0 } else { 0.0 };
        let texels = grid(eye, roof).fine_texels();
        assert_eq!(rain_open(&texels, bevy(100.0, 50.0, 10.0), Vec2::ZERO), 0.0, "under the roof");
        assert_eq!(rain_open(&texels, bevy(100.0, 50.0, 310.0), Vec2::ZERO), 1.0, "on the roof");
        assert_eq!(rain_open(&texels, bevy(100.0, 50.0, 300.0 - MARGIN + 0.5), Vec2::ZERO), 1.0, "at its surface");
        assert_eq!(rain_open(&texels, bevy(-100.0, 50.0, 0.0), Vec2::ZERO), 1.0, "beside it on the ground");
        assert_eq!(rain_open(&texels, bevy(-100.0, 50.0, -100.0), Vec2::ZERO), 0.0, "in the ground");
        // Soft across the rim (x = 256): half and half on the line, whole either side.
        let on = rain_open(&texels, bevy(256.0, 50.0, 10.0), Vec2::ZERO);
        assert!((on - 0.5).abs() < 0.01, "{on}");
        assert_eq!(rain_open(&texels, bevy(256.0 + 5.0, 50.0, 10.0), Vec2::ZERO), 1.0);
        assert_eq!(rain_open(&texels, bevy(256.0 - 5.0, 50.0, 10.0), Vec2::ZERO), 0.0);
        let mut last = 0.0;
        for k in 0..=16 {
            let x = 250.0 + k as f32 * 0.75;
            let o = rain_open(&texels, bevy(x, 50.0, 10.0), Vec2::ZERO);
            assert!(o >= last - 1e-6, "{x}: {o} < {last}");
            last = o;
        }
    }

    /// An eave: a drop under it near the rim is wetted when the wind blows in from outside, and
    /// stays dry when the wind blows from under the roof outwards.
    #[test]
    fn slanted_rain_wets_under_an_eave_from_the_side() {
        let eye = Vec2::new(16.0, 16.0);
        // The roof (game x in [-512, 256)) ends at x = 256; outside is open ground.
        let roof = |p: Vec2| if (-512.0..256.0).contains(&p.x) && (-512.0..512.0).contains(&p.y) { 300.0 } else { 0.0 };
        let texels = grid(eye, roof).fine_texels();
        let under_rim = bevy(240.0, 50.0, 40.0);
        // Wind blowing west (towards -x): the drop came from the east, from outside.
        assert_eq!(rain_open(&texels, under_rim, -towards_east(0.5)), 1.0, "wetted from the side");
        // Wind blowing east: the drop's path back runs west, under the roof until it passes it.
        assert_eq!(rain_open(&texels, under_rim, towards_east(0.5)), 0.0, "sheltered");
        // Straight down: sheltered.
        assert_eq!(rain_open(&texels, under_rim, Vec2::ZERO), 0.0);
        // Deep under the roof, even the wind from outside does not reach.
        assert_eq!(rain_open(&texels, bevy(0.0, 50.0, 40.0), -towards_east(0.5)), 0.0);
        // In the lee of the building (its wall at x = -512, wind blowing west), near the ground:
        // the path back runs into the building and up through its roof.
        assert_eq!(rain_open(&texels, bevy(-530.0, 50.0, 20.0), -towards_east(0.5)), 0.0, "the lee");
        // The windward side of it is wet.
        assert_eq!(rain_open(&texels, bevy(300.0, 50.0, 20.0), -towards_east(0.5)), 1.0);
    }

    /// A bridge: under the deck's middle it is dry in any wind; beside the deck and on it, wet;
    /// a drop passing beside it is not blocked; under the rim with the wind blowing in, wet.
    #[test]
    fn a_bridge_shelters_what_is_under_it() {
        let eye = Vec2::new(16.0, 16.0);
        // Deck at 400 over game x in [512, 1024), all along y; the river bank at 0.
        let deck = |p: Vec2| if (512.0..1024.0).contains(&p.x) { 400.0 } else { 0.0 };
        let texels = grid(eye, deck).fine_texels();
        // (A gale of 1.1 across per unit of fall would carry drops 360 units in under a deck 400
        // high: wet there, rightly; these leans stay short of the middle.)
        for s in [Vec2::ZERO, towards_east(0.3), -towards_east(0.3), Vec2::new(0.0, 0.6), Vec2::new(0.4, -0.4)] {
            assert_eq!(rain_open(&texels, bevy(768.0, 0.0, 5.0), s), 0.0, "under the middle, slant {s}");
            assert_eq!(rain_open(&texels, bevy(768.0, 0.0, 410.0), s), 1.0, "on the deck, slant {s}");
            assert_eq!(rain_open(&texels, bevy(300.0, 0.0, 5.0), s), 1.0, "beside it, slant {s}");
        }
        // Under the rim, the wind blowing in from the open side (towards -x, from +x): wet.
        assert_eq!(rain_open(&texels, bevy(1012.0, 0.0, 5.0), -towards_east(0.5)), 1.0);
        // The same place, the wind blowing out: its path runs under the deck: dry.
        assert_eq!(rain_open(&texels, bevy(1012.0, 0.0, 5.0), towards_east(0.5)), 0.0);
    }

    /// A broad deck far overhead shelters in a hard wind too, however far upwind the path meets it.
    #[test]
    fn a_high_roof_shelters_from_slanted_rain() {
        let eye = Vec2::new(16.0, 16.0);
        for high in [300.0, 500.0, 900.0] {
            let deck = |p: Vec2| if (-1300.0..1300.0).contains(&p.x) && (-1300.0..1300.0).contains(&p.y) { high } else { 0.0 };
            let texels = grid(eye, deck).fine_texels();
            for s in [towards_east(1.0), -towards_east(1.0), Vec2::new(0.0, 0.7), Vec2::new(0.8, -0.6)] {
                assert_eq!(rain_open(&texels, bevy(0.0, 0.0, 5.0), s), 0.0, "under {high}, slant {s}");
                assert_eq!(twin::open_coarse(&texels, bevy(0.0, 0.0, 5.0), s), 0.0, "coarse under {high}, slant {s}");
                assert_eq!(twin::open_coarse(&texels, bevy(0.0, 0.0, high + 10.0), s), 1.0, "coarse on {high}, slant {s}");
                assert_eq!(rain_open(&texels, bevy(0.0, 0.0, high + 10.0), s), 1.0, "on {high}, slant {s}");
            }
        }
    }

    /// A roof one sub-square wide is not stepped over where the path meets it within the even steps.
    #[test]
    fn a_narrow_high_roof_is_not_stepped_over() {
        let eye = Vec2::new(16.0, 16.0);
        for west in [128.0, 192.0, 256.0, 320.0] {
            let roof = |p: Vec2| if (west..west + 32.0).contains(&p.x) { west + 60.0 } else { 0.0 };
            let texels = grid(eye, roof).fine_texels();
            assert_eq!(rain_open(&texels, bevy(0.0, 16.0, 5.0), -towards_east(1.0)), 0.0, "{west}");
            assert_eq!(rain_open(&texels, bevy(0.0, 16.0, 5.0), towards_east(1.0)), 1.0, "{west}, the other wind");
        }
    }

    /// The constants and the functions the twins mirror are in the shader, with the bindings it
    /// must not have.
    #[test]
    fn the_shader_holds_what_the_cpu_side_has() {
        let source = include_str!("rain_cover.wesl").replace("\r\n", "\n");
        for (name, value) in [("NVF_RAIN_SUB", format!("{:.1}", SUB as f32)), ("NVF_RAIN_FINE", format!("{FINE:.1}")), ("NVF_RAIN_MARGIN", format!("{MARGIN:.1}")), ("NVF_RAIN_SLAB", format!("{SLAB:.1}")), ("NVF_RAIN_SOFT", format!("{:.1}", twin::SOFT)), ("NVF_RAIN_SOFT_EDGE", format!("{:.1}", twin::SOFT_EDGE)), ("NVF_RAIN_STEP", format!("{:.1}", twin::STEP)), ("NVF_RAIN_GROW", format!("{:.1}", twin::GROW)), ("NVF_RAIN_COARSE_STEP", format!("{:.1}", twin::COARSE_STEP)), ("NVF_RAIN_COARSE_GROW", format!("{:.1}", twin::COARSE_GROW))] {
            assert!(source.contains(&format!("const {name}: f32 = {value};")), "{name} = {value}");
        }
        assert!(source.contains(&format!("const NVF_RAIN_FINE_SIDE: i32 = {FINE_SIDE};")));
        assert!(source.contains(&format!("const NVF_RAIN_STEPS: i32 = {};", twin::STEPS)) && source.contains(&format!("const NVF_RAIN_EVEN: i32 = {};", twin::EVEN)) && source.contains(&format!("const NVF_RAIN_COARSE_STEPS: i32 = {};", twin::COARSE_STEPS)));
        assert!(source.contains("const NVF_RAIN_NO_TOP: f32 = -1.0e30;") && NO_TOP == -1.0e30);
        assert!(source.contains("const NVF_RAIN_FAR: f32 = 1.0e8;") && crate::rain_cover::FAR == 1.0e8);
        // The layer's place in the texture and its constants, the confidence levels.
        assert!(source.contains(&format!("const NVF_RAIN_SLANT_ROW: i32 = {SLANT_ROW};")) && source.contains(&format!("const NVF_RAIN_SLANT_SIDE: i32 = {SLANT_SIDE};")));
        for (name, value) in [("NVF_RAIN_SLANT_CELL", SLANT_CELL), ("NVF_RAIN_SLANT_TOL", SLANT_TOL), ("NVF_RAIN_SURE", CONFIDENCE_SLANT), ("NVF_RAIN_DOWN", CONFIDENCE_DOWN), ("NVF_RAIN_STALE", CONFIDENCE_STALE)] {
            assert!(source.contains(&format!("const {name}: f32 = {value:?};")), "{name} = {value}");
        }
        assert!(source.contains(&format!("const NVF_RAIN_SLANT_MIN: f32 = {SLANT_MIN:?};")));
        const { assert!(TEXTURE_WIDTH as i32 > SLANT_SIDE, "the layer's head fits beside its lines") };
        assert!(source.contains("fn nvf_rain_open(cover: texture_2d<f32>, world: vec3<f32>, slant: vec2<f32>) -> f32"));
        assert!(source.contains("fn nvf_rain_open_coarse(cover: texture_2d<f32>, world: vec3<f32>, slant: vec2<f32>) -> f32"));
        assert!(source.contains("fn nvf_rain_shelter(cover: texture_2d<f32>, world: vec3<f32>, slant: vec2<f32>) -> vec2<f32>"));
        assert!(source.contains("fn nvf_rain_shelter_coarse(cover: texture_2d<f32>, world: vec3<f32>, slant: vec2<f32>) -> vec2<f32>"));
        assert!(source.contains("fn nvf_rain_known(cover: texture_2d<f32>, world: vec3<f32>) -> f32"));
        assert!(source.contains("fn nvf_rain_top(cover: texture_2d<f32>, world: vec3<f32>) -> f32"));
        assert!(source.contains("fn nvf_rain_surface(cover: texture_2d<f32>, world: vec3<f32>) -> f32"));
        // The slot's own square and line, the path against the drift, the line's place down its
        // slant, the mark's code (rain_cover.rs `mark`).
        assert!(source.contains("i32(t.y) == square.x && i32(t.z) == square.y"));
        assert!(source.contains("i32(t.y) == c.x && i32(t.z) == c.y"));
        assert!(source.contains("vec2<f32>(-slant.x, slant.y)"));
        assert!(source.contains("let u = vec2<f32>(world.x, -world.z) + vec2<f32>(head.x, -head.y) * (world.y - head.z);"));
        assert!(source.contains("let code = max(i32(round(t.w)) - 1, 0);"));
        assert_eq!(crate::rain_cover::mark(Surface::Hard, true), 7.0);
        assert!(!source.contains("@group") && !source.contains("@binding") && !source.contains("var<storage"), "no bindings of its own");
        assert!(!source.contains("textureSample"), "textureLoad only: the texture is not filterable");
    }

    /// The second surfaces' place in the texture and their constants are the shader's, with the
    /// level functions other passes call; the rows fit the texture after the layer's.
    #[test]
    fn the_shader_holds_the_second_surfaces() {
        let source = include_str!("rain_cover.wesl").replace("\r\n", "\n");
        assert!(source.contains(&format!("const NVF_RAIN_DEEP_ROW: i32 = {DEEP_ROW};")));
        assert!(source.contains(&format!("const NVF_RAIN_THIN: f32 = {:.1};", crate::rain_cover::deep::THIN)));
        assert_eq!((crate::rain_cover::PATH_STEPS, crate::rain_cover::PATH_STEP, crate::rain_cover::PATH_EVEN, crate::rain_cover::PATH_GROW), (twin::STEPS, twin::STEP, twin::EVEN, twin::GROW), "the CPU's level path is the fine path");
        const { assert!(DEEP_ROW == SLANT_ROW + SLANT_SIDE as u32 && TEXTURE_HEIGHT == DEEP_ROW + FINE_SIDE as u32) };
        assert!(source.contains("fn nvf_rain_open_level(cover: texture_2d<f32>, world: vec3<f32>, slant: vec2<f32>) -> f32"));
        assert!(source.contains("fn nvf_rain_shelter_level(cover: texture_2d<f32>, world: vec3<f32>, slant: vec2<f32>) -> vec2<f32>"));
        assert!(source.contains("fn nvf_rain_shelter_level_coarse(cover: texture_2d<f32>, world: vec3<f32>, slant: vec2<f32>) -> vec2<f32>"));
        assert!(source.contains("fn nvf_rain_receiver(cover: texture_2d<f32>, world: vec3<f32>) -> vec3<f32>"));
        // Only measured under the grid texel's own top; the old functions read none of it.
        assert!(source.contains("if d.w > 0.5 && abs(d.z - t.x) <= NVF_RAIN_MARGIN {"));
        assert!(source.contains("return nvf_rain_measure_level(cover, world, slant, steps, first, even, grow, false);"));
        assert!(source.contains("return nvf_rain_path_level(cover, world, slant, steps, first, even, grow, false);"));
        assert!(source.contains("return nvf_rain_block_soft_level(cover, g, lo, hi, false);"));
    }

    /// Every public function composes and validates with naga, called from a small entry.
    #[test]
    fn the_module_composes_and_validates() {
        use crate::mesh_blend_shader_tests::{compose, vendored_modules};
        let probe = "import nvforever::rain_cover::{nvf_rain_open, nvf_rain_open_coarse, nvf_rain_shelter, nvf_rain_shelter_coarse, nvf_rain_known, nvf_rain_top, nvf_rain_surface, nvf_rain_open_level, nvf_rain_shelter_level, nvf_rain_shelter_level_coarse, nvf_rain_receiver};\n\
            @group(0) @binding(0) var cover: texture_2d<f32>;\n\
            @fragment fn probe(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {\n\
                let w = p.xyz;\n\
                let s = vec2<f32>(0.3, -0.2);\n\
                let level = nvf_rain_open_level(cover, w, s) + nvf_rain_shelter_level(cover, w, s).x + nvf_rain_shelter_level_coarse(cover, w, s).y + nvf_rain_receiver(cover, w).x;\n\
                return vec4<f32>(nvf_rain_open(cover, w, s) + nvf_rain_open_coarse(cover, w, s), nvf_rain_shelter(cover, w, s) + nvf_rain_shelter_coarse(cover, w, s), nvf_rain_known(cover, w) + nvf_rain_top(cover, w) + nvf_rain_surface(cover, w) + level);\n\
            }\n";
        let mut modules = vendored_modules();
        modules.push(("embedded://nvforever/rain_cover.wesl".into(), include_str!("rain_cover.wesl").into()));
        modules.push(("embedded://nvforever/rain_cover_probe.wesl".into(), probe.into()));
        let source = compose(&modules, "embedded://nvforever/rain_cover_probe.wesl", &[]);
        assert!(source.contains("probe"));
    }

    /// A cover about game `eye` with every square and line cast from `scene` for rain of `slant`.
    fn cover(scene: &Scene, eye: Vec3, slant: Vec2) -> RainCover {
        let mut c = RainCover::default();
        for _ in 0..3000 {
            if c.sample(eye, slant, |a, b| scene.cast(a, b).map(|h| (h, Surface::Hard))) == 0 {
                break;
            }
        }
        assert_eq!(c.layer.known(), crate::rain_cover::slant::SLANT_LINES);
        c
    }

    /// The shader's answer (fine and coarse, by the twins on the whole texture) and the CPU's
    /// (`RainCover::exposure`) at Bevy place `at` agree with `want` (open, confidence).
    fn agree(c: &RainCover, at: Vec3, slant: Vec2, want: (f32, f32), what: &str) {
        let texels = c.texels();
        for coarse in [false, true] {
            let got = rain_shelter(&texels, at, slant, coarse);
            assert!((got.x - want.0).abs() < 1e-4 && (got.y - want.1).abs() < 1e-4, "{what}, coarse {coarse}: {got} not {want:?}");
        }
        let e = c.exposure(at, slant);
        assert!((e.open - want.0).abs() < 1e-4 && (e.confidence - want.1).abs() < 1e-4, "{what}, CPU: {e:?} not {want:?}");
    }

    /// A bridge over a road, its concrete deck 200 thick: under it 150 in from the rim with the
    /// wind blowing in, the path runs into the deck's body. The grid's slab misses that; the
    /// layer measures it.
    #[test]
    fn a_bridge_over_a_road() {
        let scene = Scene::new(0.0).with(Vec3::new(512.0, -5000.0, 200.0), Vec3::new(1024.0, 5000.0, 400.0));
        let west = Vec2::new(-0.5, 0.0);
        let c = cover(&scene, Vec3::new(700.0, 0.0, 150.0), west);
        let under_rim = bevy(874.0, 20.0, 1.0);
        assert_eq!(rain_open(&c.grid.fine_texels(), under_rim, west), 1.0, "the grid alone: open through the deck");
        agree(&c, under_rim, west, (0.0, 1.0), "under the deck, 150 in");
        agree(&c, bevy(768.0, 20.0, 1.0), west, (0.0, 1.0), "under the middle");
        agree(&c, bevy(1000.0, 20.0, 1.0), west, (1.0, 1.0), "24 in: blown in under the rim");
        agree(&c, bevy(1200.0, 20.0, 1.0), west, (1.0, 1.0), "beside it");
        agree(&c, bevy(700.0, 20.0, 401.0), west, (1.0, 1.0), "on the deck");
    }

    /// A roof with a hole: slanted rain through it wets the floor downwind of the hole, not under
    /// it; the rest of the floor stays dry.
    #[test]
    fn a_broken_roof() {
        let (lo, hi) = (300.0, 320.0);
        let scene = Scene::new(0.0)
            .with(Vec3::new(0.0, -600.0, lo), Vec3::new(256.0, 600.0, hi))
            .with(Vec3::new(320.0, -600.0, lo), Vec3::new(600.0, 600.0, hi))
            .with(Vec3::new(256.0, -600.0, lo), Vec3::new(320.0, -64.0, hi))
            .with(Vec3::new(256.0, 64.0, lo), Vec3::new(320.0, 600.0, hi));
        let east = Vec2::new(0.5, 0.0);
        let c = cover(&scene, Vec3::new(300.0, 0.0, 150.0), east);
        agree(&c, bevy(443.0, 20.0, 1.0), east, (1.0, 1.0), "the floor the hole lets the rain onto");
        agree(&c, bevy(200.0, 20.0, 1.0), east, (0.0, 1.0), "under the roof");
        agree(&c, bevy(290.0, 20.0, 1.0), east, (0.0, 1.0), "straight under the hole: the rain comes in slanted");
        agree(&c, bevy(-200.0, 20.0, 1.0), east, (1.0, 1.0), "outside, upwind");
        // Straight rain: under the hole wet, measured straight down (the layer idles).
        let straight = cover_straight(&scene, Vec3::new(300.0, 0.0, 150.0));
        agree(&straight, bevy(290.0, 20.0, 1.0), Vec2::ZERO, (1.0, 1.0), "straight under the hole");
        agree(&straight, bevy(443.0, 20.0, 1.0), Vec2::ZERO, (0.0, 1.0), "straight under the roof");
    }

    fn cover_straight(scene: &Scene, eye: Vec3) -> RainCover {
        let mut c = RainCover::default();
        for _ in 0..3000 {
            if c.sample(eye, Vec2::ZERO, |a, b| scene.cast(a, b).map(|h| (h, Surface::Absorbent))) == 0 {
                break;
            }
        }
        c
    }

    /// A balcony over a door: the wind blowing at the wall wets the step under the balcony's
    /// outer part, not the door; blowing away from the wall, the door is in the building's lee.
    #[test]
    fn a_balcony() {
        let scene = Scene::new(0.0).with(Vec3::new(-400.0, -600.0, 0.0), Vec3::new(0.0, 600.0, 800.0)).with(Vec3::new(0.0, -200.0, 300.0), Vec3::new(200.0, 200.0, 320.0));
        let (at_wall, away) = (Vec2::new(-0.5, 0.0), Vec2::new(0.5, 0.0));
        let eye = Vec3::new(150.0, 0.0, 150.0);
        let c = cover(&scene, eye, at_wall);
        agree(&c, bevy(10.0, 20.0, 1.0), at_wall, (0.0, 1.0), "the door");
        agree(&c, bevy(150.0, 20.0, 1.0), at_wall, (1.0, 1.0), "the step under the balcony's edge");
        let c = cover(&scene, eye, away);
        agree(&c, bevy(10.0, 20.0, 1.0), away, (0.0, 1.0), "the door in the lee");
        agree(&c, bevy(250.0, 20.0, 1.0), away, (0.0, 1.0), "the street in the balcony's lee");
        agree(&c, bevy(450.0, 20.0, 1.0), away, (1.0, 1.0), "the street past it, over the wall's top");
    }

    /// An open doorway in the windward wall: the rain blown in wets the floor just inside, and
    /// the lintel shelters what lies farther in, where the grid's slab sees the path pass over
    /// the lintel's slab and calls it open.
    #[test]
    fn an_open_doorway() {
        let scene = Scene::new(0.0)
            .with(Vec3::new(0.0, -300.0, 380.0), Vec3::new(600.0, 300.0, 400.0))
            .with(Vec3::new(0.0, -300.0, 0.0), Vec3::new(20.0, 300.0, 400.0))
            .with(Vec3::new(0.0, -300.0, 0.0), Vec3::new(600.0, -280.0, 400.0))
            .with(Vec3::new(0.0, 280.0, 0.0), Vec3::new(600.0, 300.0, 400.0))
            .with(Vec3::new(580.0, -300.0, 0.0), Vec3::new(600.0, -60.0, 400.0))
            .with(Vec3::new(580.0, 60.0, 0.0), Vec3::new(600.0, 300.0, 400.0))
            .with(Vec3::new(580.0, -60.0, 220.0), Vec3::new(600.0, 60.0, 400.0));
        let west = Vec2::new(-0.6, 0.0);
        let c = cover(&scene, Vec3::new(300.0, 0.0, 150.0), west);
        let inside = bevy(400.0, 20.0, 1.0);
        assert_eq!(rain_open(&c.grid.fine_texels(), inside, west), 1.0, "the grid alone: over the lintel's slab");
        agree(&c, inside, west, (0.0, 1.0), "behind the lintel");
        agree(&c, bevy(500.0, 20.0, 1.0), west, (1.0, 1.0), "the floor inside the doorway");
        agree(&c, bevy(500.0, 210.0, 1.0), west, (0.0, 1.0), "beside the doorway, inside");
        agree(&c, bevy(650.0, 20.0, 1.0), west, (1.0, 1.0), "the step outside");
    }

    /// A gust reverses under an eave: the lines cast for the old slant no longer hold, the grid
    /// answers at once (inferred), and the lines cast again for the new one measure it.
    #[test]
    fn a_gust_reverses_under_an_eave() {
        let scene = Scene::new(0.0).with(Vec3::new(-512.0, -512.0, 280.0), Vec3::new(256.0, 512.0, 300.0));
        let (west, east) = (Vec2::new(-0.5, 0.0), Vec2::new(0.5, 0.0));
        let eye = Vec3::new(0.0, 0.0, 150.0);
        let mut c = cover(&scene, eye, west);
        let under_rim = bevy(240.0, 20.0, 40.0);
        agree(&c, under_rim, west, (1.0, 1.0), "blown in under the eave");
        agree(&c, bevy(410.0, 20.0, 150.0), west, (1.0, 1.0), "a drop beside the eave, seen from under it");
        agree(&c, bevy(0.0, 20.0, 350.0), west, (1.0, 1.0), "a drop over the roof");
        // The gust turns: the old lines do not hold; the grid's inferred answer stands.
        agree(&c, under_rim, east, (0.0, CONFIDENCE_DOWN), "sheltered at once, inferred");
        // Cast again for the new slant: measured.
        let mut frames = 0;
        while c.sample(eye, east, |a, b| scene.cast(a, b).map(|h| (h, Surface::Hard))) > 0 && frames < 3000 {
            frames += 1;
        }
        assert_eq!(c.layer.known(), crate::rain_cover::slant::SLANT_LINES);
        agree(&c, under_rim, east, (0.0, 1.0), "sheltered, measured");
        // While the new lines fill, no old line answers for the new slant: under the eave and in
        // its lee every answer is sheltered, measured or inferred.
        let mut c2 = cover(&scene, eye, west);
        assert_eq!(c2.sample(eye, east, |a, b| scene.cast(a, b).map(|h| (h, Surface::Hard))), RAYS_PER_FRAME);
        assert_eq!(c2.layer.known(), RAYS_PER_FRAME, "the grid had nothing due: every ray went to the new lines");
        let texels = c2.texels();
        for x in [-300.0, 0.0, 200.0, 240.0, 300.0] {
            let got = rain_shelter(&texels, bevy(x, 20.0, 40.0), east, false);
            assert_eq!(got.x, 0.0, "{x}: {got}");
            assert!(got.y >= CONFIDENCE_DOWN, "{x}: {got}");
        }
    }

    /// The layer's ring wraps as the grid's: after the camera moved on, a place the old lines
    /// covered reads nothing from the slots new lines took.
    #[test]
    fn stale_ring_slots_are_not_read() {
        let scene = Scene::new(0.0).with(Vec3::new(-100.0, -100.0, 0.0), Vec3::new(100.0, 100.0, 300.0));
        let east = Vec2::new(0.4, 0.0);
        let eye = Vec3::new(0.0, 0.0, 0.0);
        let mut c = cover(&scene, eye, east);
        agree(&c, bevy(150.0, 20.0, 1.0), east, (0.0, 1.0), "beside the block, in its lee");
        // A ring of lines away: a slot this place shares, not its line.
        let span = SLANT_CELL * SLANT_SIDE as f32;
        assert_eq!(twin::slanted(&c.texels(), bevy(span + 150.0, 20.0, 1.0), east).y, 0.0);
        // Far off: nothing of the old place is read, grid or layer.
        let far = Vec3::new(9000.0, 0.0, 0.0);
        c.sample(far, east, |a, b| scene.cast(a, b).map(|h| (h, Surface::Hard)));
        agree(&c, bevy(150.0, 20.0, 1.0), east, (1.0, 0.0), "the old place: nothing known");
    }

    /// The surface's kind reaches the shader through the mark.
    #[test]
    fn the_surface_kind_is_read_back() {
        let scene = Scene::new(0.0).with(Vec3::new(0.0, -100.0, 0.0), Vec3::new(200.0, 100.0, 50.0));
        let mut c = RainCover::default();
        for _ in 0..3000 {
            if c.sample(Vec3::new(0.0, 0.0, 100.0), Vec2::ZERO, |a, b| scene.cast(a, b).map(|h| (h, if h > 1.0 { Surface::Hard } else { Surface::Absorbent }))) == 0 {
                break;
            }
        }
        let texels = c.texels();
        assert_eq!(rain_surface(&texels, bevy(100.0, 20.0, 50.0)), Surface::Hard.code() as f32);
        assert_eq!(rain_surface(&texels, bevy(-300.0, 20.0, 0.0)), Surface::Absorbent.code() as f32);
        assert_eq!(rain_surface(&texels, bevy(9000.0, 20.0, 0.0)), 0.0);
        assert_eq!(twin::mark(Vec4::new(0.0, 0.0, 0.0, crate::rain_cover::mark(Surface::Absorbent, true))), Vec3::new(1.0, 1.0, 1.0));
    }

    // Multi-level shelter (rain_cover/deep.rs): the grid's level-aware path where the layer does
    // not hold (past its reach, a wind that turned), each answer the CPU's and the shader's alike.

    /// `cover` for `slant` with the second surfaces measured, then the layer dropped: the grid and
    /// its second surfaces answer alone.
    fn without_layer(scene: &Scene, eye: Vec3, slant: Vec2) -> RainCover {
        let mut c = cover(scene, eye, slant);
        assert!(c.deep.answered() > 0 && c.deep.answered() == c.deep.live(), "every column measured");
        c.layer.forget();
        c
    }

    /// The level shader (fine path, by its twin) and `RainCover::exposure_at_level` agree with
    /// `want` (open, confidence) at Bevy place `at`.
    fn agree_level(c: &RainCover, at: Vec3, slant: Vec2, want: (f32, f32), what: &str) {
        let got = rain_shelter_level(&c.texels(), at, slant, false);
        assert!((got.x - want.0).abs() < 1e-4 && (got.y - want.1).abs() < 1e-4, "{what}, shader: {got} not {want:?}");
        let e = c.exposure_at_level(at, slant);
        assert!((e.open - want.0).abs() < 1e-4 && (e.confidence - want.1).abs() < 1e-4, "{what}, CPU: {e:?} not {want:?}");
    }

    /// The receiver at Bevy place `at`, the CPU's and the shader's.
    fn receives(c: &RainCover, at: Vec3, want: (f32, Surface), what: &str) {
        assert_eq!(c.receiver_at(at), Some(want), "{what}, CPU");
        assert_eq!(rain_receiver(&c.texels(), at), Vec3::new(want.0, want.1.code() as f32, 1.0), "{what}, shader");
    }

    fn deck() -> Scene {
        Scene::new(0.0).with(Vec3::new(512.0, -5000.0, 200.0), Vec3::new(1024.0, 5000.0, 400.0))
    }

    /// Upper and lower receivers at once under a deck 200 thick: the deck's top open, the road under
    /// it sheltered (150 in from the rim the path runs into the deck's body, which the grid's slab
    /// alone misses), the road blown in under the rim and beside it open; the road's own surface
    /// receives under the deck, the deck's on it.
    #[test]
    fn a_bridge_at_both_levels() {
        let west = Vec2::new(-0.5, 0.0);
        let eye = Vec3::new(700.0, 0.0, 150.0);
        let c = cover(&deck(), eye, west);
        let under_rim = bevy(874.0, 20.0, 1.0);
        agree_level(&c, under_rim, west, (0.0, 1.0), "the layer holds: measured");
        let c = without_layer(&deck(), eye, west);
        assert_eq!(rain_shelter(&c.texels(), under_rim, west, false).x, 1.0, "the grid's slab alone: open through the deck");
        agree_level(&c, under_rim, west, (0.0, CONFIDENCE_DOWN), "under the deck, 150 in");
        agree_level(&c, bevy(768.0, 20.0, 1.0), west, (0.0, CONFIDENCE_DOWN), "under the middle");
        agree_level(&c, bevy(1000.0, 20.0, 1.0), west, (1.0, CONFIDENCE_DOWN), "24 in: blown in under the rim");
        agree_level(&c, bevy(1200.0, 20.0, 1.0), west, (1.0, CONFIDENCE_DOWN), "beside it");
        agree_level(&c, bevy(700.0, 20.0, 401.0), west, (1.0, CONFIDENCE_DOWN), "on the deck");
        receives(&c, bevy(768.0, 20.0, 1.0), (0.0, Surface::Hard), "the road under the deck");
        receives(&c, bevy(768.0, 20.0, 401.0), (400.0, Surface::Hard), "the deck");
        receives(&c, bevy(1200.0, 20.0, 1.0), (0.0, Surface::Hard), "the road beside it");
        // Straight rain: under the deck dry, on it wet, whatever the levels.
        agree_level(&c, bevy(768.0, 20.0, 1.0), Vec2::ZERO, (0.0, CONFIDENCE_SLANT), "straight, under");
        agree_level(&c, bevy(768.0, 20.0, 401.0), Vec2::ZERO, (1.0, CONFIDENCE_SLANT), "straight, on");
    }

    /// The wind reversed over the same deck, and the boundary crossed: in from the east rim the road
    /// is wet only within the slant's reach of the rim with the wind blowing in (west) and dry all
    /// along with it blowing out (east), where the west rim is the wet one; the answer turns once.
    #[test]
    fn a_bridge_with_the_wind_reversed() {
        let (west, east) = (Vec2::new(-0.5, 0.0), Vec2::new(0.5, 0.0));
        let c = without_layer(&deck(), Vec3::new(700.0, 0.0, 150.0), west);
        agree_level(&c, bevy(1000.0, 20.0, 1.0), east, (0.0, CONFIDENCE_DOWN), "the east rim, the wind out");
        agree_level(&c, bevy(536.0, 20.0, 1.0), east, (1.0, CONFIDENCE_DOWN), "the west rim, the wind in");
        agree_level(&c, bevy(536.0, 20.0, 1.0), west, (0.0, CONFIDENCE_DOWN), "the west rim, the wind out");
        // Walking in from the open road past the east rim (x 1100 down to 520) in each wind.
        let walk = |slant: Vec2| (0..=58).map(|k| c.exposure_at_level(bevy(1100.0 - 10.0 * k as f32, 20.0, 1.0), slant).open).collect::<Vec<f32>>();
        let (w, e) = (walk(west), walk(east));
        assert!(w.windows(2).all(|p| p[1] <= p[0]) && w[0] == 1.0 && *w.last().unwrap() == 0.0, "{w:?}");
        assert_eq!(w.windows(2).filter(|p| p[1] != p[0]).count(), 1, "one boundary: {w:?}");
        let turn = w.iter().position(|&o| o == 0.0).unwrap();
        assert!((7..=20).contains(&turn), "about 100 in from the rim at 0.5 across a unit fall: {turn}");
        // Blowing out, the road in the deck's lee is dry too (and wet again once the path clears
        // it); the rain blows in under the west rim instead (x 550 and less, about 100 in).
        assert!(e[..=45].iter().all(|&o| o == 0.0) && e[55..].iter().all(|&o| o == 1.0), "{e:?}");
        assert_eq!(e.windows(2).filter(|p| p[1] != p[0]).count(), 1, "one boundary: {e:?}");
        agree_level(&c, bevy(1300.0, 20.0, 1.0), east, (1.0, CONFIDENCE_DOWN), "past the lee");
    }

    /// A balcony over a door: with the wind at the wall the rain reaches under the balcony's outer
    /// edge (windward), not the door; reversed, nothing under it is wet (its lee and the wall's).
    #[test]
    fn a_balcony_at_both_levels() {
        let scene = Scene::new(0.0).with(Vec3::new(-400.0, -600.0, 0.0), Vec3::new(0.0, 600.0, 800.0)).with(Vec3::new(0.0, -200.0, 300.0), Vec3::new(200.0, 200.0, 320.0));
        let (at_wall, away) = (Vec2::new(-0.5, 0.0), Vec2::new(0.5, 0.0));
        let c = without_layer(&scene, Vec3::new(150.0, 0.0, 150.0), at_wall);
        agree_level(&c, bevy(150.0, 20.0, 1.0), at_wall, (1.0, CONFIDENCE_DOWN), "under the edge, windward");
        agree_level(&c, bevy(10.0, 20.0, 1.0), at_wall, (0.0, CONFIDENCE_DOWN), "the door");
        agree_level(&c, bevy(150.0, 20.0, 330.0), at_wall, (1.0, CONFIDENCE_DOWN), "on the balcony");
        agree_level(&c, bevy(150.0, 20.0, 1.0), away, (0.0, CONFIDENCE_DOWN), "under the edge, leeward");
        agree_level(&c, bevy(250.0, 20.0, 1.0), away, (0.0, CONFIDENCE_DOWN), "the street in the balcony's lee");
        agree_level(&c, bevy(450.0, 20.0, 1.0), away, (1.0, CONFIDENCE_DOWN), "the street past it");
        let under = |slant: Vec2| (1..=19).map(|k| c.exposure_at_level(bevy(10.0 * k as f32, 20.0, 1.0), slant).open).collect::<Vec<f32>>();
        let (wind_in, wind_out) = (under(at_wall), under(away));
        assert!(wind_in.windows(2).all(|p| p[1] >= p[0]) && wind_in[0] == 0.0 && wind_in[18] == 1.0, "{wind_in:?}");
        assert!(wind_out.iter().all(|&o| o == 0.0), "{wind_out:?}");
        receives(&c, bevy(150.0, 20.0, 1.0), (0.0, Surface::Hard), "the step under the balcony");
        receives(&c, bevy(150.0, 20.0, 330.0), (320.0, Surface::Hard), "the balcony");
        assert_eq!(c.under(-64.0, 300.0), Some(crate::rain_cover::Under::Solid), "the wall");
    }

    /// A doorway in the windward wall, the layer not holding: the rain blown in wets the floor just
    /// inside, the lintel shelters what lies farther in (the grid's slab alone had it open), the wall
    /// beside the door shelters the floor behind it.
    #[test]
    fn a_doorway_at_both_levels() {
        let scene = Scene::new(0.0)
            .with(Vec3::new(0.0, -300.0, 380.0), Vec3::new(600.0, 300.0, 400.0))
            .with(Vec3::new(0.0, -300.0, 0.0), Vec3::new(20.0, 300.0, 400.0))
            .with(Vec3::new(0.0, -300.0, 0.0), Vec3::new(600.0, -280.0, 400.0))
            .with(Vec3::new(0.0, 280.0, 0.0), Vec3::new(600.0, 300.0, 400.0))
            .with(Vec3::new(580.0, -300.0, 0.0), Vec3::new(600.0, -60.0, 400.0))
            .with(Vec3::new(580.0, 60.0, 0.0), Vec3::new(600.0, 300.0, 400.0))
            .with(Vec3::new(580.0, -60.0, 220.0), Vec3::new(600.0, 60.0, 400.0));
        let west = Vec2::new(-0.6, 0.0);
        let c = without_layer(&scene, Vec3::new(300.0, 0.0, 150.0), west);
        let inside = bevy(400.0, 20.0, 1.0);
        assert_eq!(rain_shelter(&c.texels(), inside, west, false).x, 1.0, "the grid's slab alone: over the lintel's slab");
        agree_level(&c, inside, west, (0.0, CONFIDENCE_DOWN), "behind the lintel");
        agree_level(&c, bevy(500.0, 20.0, 1.0), west, (1.0, CONFIDENCE_DOWN), "the floor inside the doorway");
        agree_level(&c, bevy(500.0, 210.0, 1.0), west, (0.0, CONFIDENCE_DOWN), "beside the doorway, inside");
        agree_level(&c, bevy(650.0, 20.0, 1.0), west, (1.0, CONFIDENCE_DOWN), "the step outside");
        receives(&c, bevy(592.0, 20.0, 1.0), (0.0, Surface::Hard), "the threshold under the lintel");
        assert_eq!(c.under(592.0, 20.0), Some(crate::rain_cover::Under::Gap { under: 220.0, floor: 0.0, surface: Surface::Hard }));
    }

    /// A roof with a hole, the layer not holding: slanted rain through the hole wets the floor
    /// downwind of it, not under it; the rest of the floor stays dry; the roof's top is open.
    #[test]
    fn a_broken_roof_at_both_levels() {
        let (lo, hi) = (300.0, 320.0);
        let scene = Scene::new(0.0)
            .with(Vec3::new(0.0, -600.0, lo), Vec3::new(256.0, 600.0, hi))
            .with(Vec3::new(320.0, -600.0, lo), Vec3::new(600.0, 600.0, hi))
            .with(Vec3::new(256.0, -600.0, lo), Vec3::new(320.0, -64.0, hi))
            .with(Vec3::new(256.0, 64.0, lo), Vec3::new(320.0, 600.0, hi));
        let east = Vec2::new(0.5, 0.0);
        let c = without_layer(&scene, Vec3::new(300.0, 0.0, 150.0), east);
        agree_level(&c, bevy(443.0, 20.0, 1.0), east, (1.0, CONFIDENCE_DOWN), "the floor the hole lets the rain onto");
        agree_level(&c, bevy(200.0, 20.0, 1.0), east, (0.0, CONFIDENCE_DOWN), "under the roof");
        agree_level(&c, bevy(290.0, 20.0, 1.0), east, (0.0, CONFIDENCE_DOWN), "straight under the hole: the rain comes in slanted");
        agree_level(&c, bevy(-200.0, 20.0, 1.0), east, (1.0, CONFIDENCE_DOWN), "outside, upwind");
        agree_level(&c, bevy(443.0, 20.0, 330.0), east, (1.0, CONFIDENCE_DOWN), "on the roof");
        agree_level(&c, bevy(290.0, 20.0, 1.0), Vec2::ZERO, (1.0, CONFIDENCE_SLANT), "straight rain through the hole");
        receives(&c, bevy(443.0, 20.0, 1.0), (0.0, Surface::Hard), "the floor");
        receives(&c, bevy(443.0, 20.0, 330.0), (320.0, Surface::Hard), "the roof");
    }

    /// From under a deck the rain beyond its rim stays visible: a drop in the open beside the deck,
    /// at the camera's height, is not hidden at either level, one under the deck is.
    #[test]
    fn exterior_rain_stays_visible_from_shelter() {
        let west = Vec2::new(-0.5, 0.0);
        let c = without_layer(&deck(), Vec3::new(768.0, 0.0, 150.0), west);
        for slant in [Vec2::ZERO, west] {
            assert_eq!(c.exposure_at_level(bevy(1300.0, 20.0, 150.0), slant).open, 1.0, "beside the deck, {slant}");
            assert_eq!(c.exposure_at_level(bevy(300.0, 20.0, 150.0), slant).open, 1.0, "the other side, {slant}");
            assert_eq!(c.exposure_at_level(bevy(768.0, 20.0, 150.0), slant).open, 0.0, "under it, {slant}");
        }
    }
}
