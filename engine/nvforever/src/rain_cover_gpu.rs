//! The weather's cover on the GPU (rain_cover.rs; docs/design/weather-wind.md §4 "Roofs"): the
//! cover grid's sub-squares as one texture every rain shader near the camera reads, and the
//! shader module that reads it (rain_cover.wesl, imported as `nvforever::rain_cover`).
//!
//! - **The texture** ([`CoverGpu`]): Rgba32Float, [`TEXTURE_WIDTH`] x [`TEXTURE_HEIGHT`],
//!   not filterable, read with `textureLoad` only (no sampler, no storage buffer: weak devices
//!   lack those in the vertex stage). Its layout is `CoverGrid::fine_texels`'. Made in
//!   `RenderStartup` with nothing known (every drop draws, no splash lands), written in
//!   `PrepareResources` only in a frame the grid changed (`CoverGrid::generation`): the queue's
//!   writes go ahead of the frame's command buffers. No readback.
//! - **The functions** (rain_cover.wesl): `nvf_rain_open` (1 open, 0 sheltered, soft across an
//!   edge, tested along the drop's slanted path upwind), `nvf_rain_known` and `nvf_rain_top`.
//!   Their CPU twins here ([`rain_open`], [`rain_known`], [`rain_top`]) run the same arithmetic
//!   on [`crate::rain_cover::CoverGrid::fine_texels`] for the tests.
//! - Without `RainCoverPlugin` (no game running) the texture stays empty: nothing is known.
//!
//! Cost [design, not measured]: about 150 KB written in a frame the grid changed (a few times a
//! second while it fills, nothing on a still scene); `nvf_rain_open` reads one texel straight
//! down (four near a sub-square's side) and at most 23 more along a slanted path, stopping
//! above the highest known top.

use crate::rain_cover::{TEXTURE_HEIGHT, TEXTURE_WIDTH};
use bevy::asset::{load_internal_asset, uuid_handle};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TexelCopyBufferLayout, Texture, TextureDataOrder, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages, TextureView, TextureViewDescriptor};
use bevy::render::renderer::{RenderDevice, RenderQueue};
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderStartup, RenderSystems};

const SHADER: Handle<Shader> = uuid_handle!("8c4f2a61-3e7b-4d9a-b5c2-91f0d6e3a7b4");

/// The cover texture in the render world (module notes).
#[derive(Resource)]
pub struct CoverGpu {
    pub texture: Texture,
    pub view: TextureView,
}

/// The fine texels to write, in the render world, and the grid's generation they are of.
#[derive(Resource, Default)]
struct CoverUpload {
    generation: Option<u64>,
    pending: Option<Vec<[f32; 4]>>,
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

/// The grid's fine texels when it changed since the last write.
fn extract_cover(mut upload: ResMut<CoverUpload>, cover: Extract<Option<Res<crate::rain_cover::RainCover>>>) {
    let Some(cover) = cover.as_deref() else { return };
    let generation = cover.grid.generation();
    if upload.generation != Some(generation) {
        upload.generation = Some(generation);
        upload.pending = Some(cover.grid.fine_texels());
    }
}

/// The texels into the texture, before the frame is drawn.
fn write_cover(mut upload: ResMut<CoverUpload>, gpu: Option<Res<CoverGpu>>, queue: Res<RenderQueue>) {
    let Some(gpu) = gpu else { return };
    let Some(texels) = upload.pending.take() else { return };
    if texels.len() != (TEXTURE_WIDTH * TEXTURE_HEIGHT) as usize {
        return;
    }
    let bytes: Vec<u8> = texels.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
    queue.write_texture(
        gpu.texture.as_image_copy(),
        &bytes,
        TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(TEXTURE_WIDTH * 16), rows_per_image: Some(TEXTURE_HEIGHT) },
        Extent3d { width: TEXTURE_WIDTH, height: TEXTURE_HEIGHT, depth_or_array_layers: 1 },
    );
}

// rain_cover.wesl's functions, line for line, on `CoverGrid::fine_texels` (for the tests). -------

#[cfg(test)]
mod twin {
    use crate::rain_cover::{FINE, FINE_SIDE, MARGIN, NO_TOP, SLAB, SUB};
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
    pub const FAR: f32 = 1.0e8;

    fn load(texels: &[[f32; 4]], x: i32, y: i32) -> Vec4 {
        Vec4::from_array(texels[(y * FINE_SIDE + x) as usize])
    }

    fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
        let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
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

    pub fn block(t: Vec4, lo: f32, hi: f32) -> f32 {
        if t.w < 0.5 {
            return 0.0;
        }
        let overlap = hi.min(t.x - MARGIN) - lo.max(t.x - SLAB);
        smoothstep(0.0, SOFT, overlap)
    }

    pub fn block_soft(texels: &[[f32; 4]], g: Vec2, lo: f32, hi: f32) -> f32 {
        let q = g / FINE;
        let f = q - q.floor();
        let toward = Vec2::new(if f.x >= 0.5 { 1.0 } else { -1.0 }, if f.y >= 0.5 { 1.0 } else { -1.0 });
        let edge = f.min(Vec2::ONE - f) * FINE;
        let w = 0.5 * (Vec2::ONE - (edge / SOFT_EDGE).clamp(Vec2::ZERO, Vec2::ONE));
        let b = block(texel(texels, g), lo, hi);
        if w.x.max(w.y) <= 0.0 {
            return b;
        }
        let next = toward * FINE;
        let bx = block(texel(texels, g + Vec2::new(next.x, 0.0)), lo, hi);
        let by = block(texel(texels, g + Vec2::new(0.0, next.y)), lo, hi);
        let bxy = block(texel(texels, g + next), lo, hi);
        let mix = |a: f32, b: f32, t: f32| a * (1.0 - t) + b * t;
        mix(mix(b, bx, w.x), mix(by, bxy, w.x), w.y)
    }

    pub fn open(texels: &[[f32; 4]], world: Vec3, slant: Vec2) -> f32 {
        path(texels, world, slant, STEPS, STEP, EVEN, GROW)
    }

    pub fn open_coarse(texels: &[[f32; 4]], world: Vec3, slant: Vec2) -> f32 {
        path(texels, world, slant, COARSE_STEPS, COARSE_STEP, 1, COARSE_GROW)
    }

    fn path(texels: &[[f32; 4]], world: Vec3, slant: Vec2, steps: i32, first: f32, even: i32, grow: f32) -> f32 {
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
        let mut blocked = block_soft(texels, g, world.y, hi);
        for k in 1..steps {
            let lo = hi;
            if lo > highest || blocked >= 1.0 {
                break;
            }
            hi = world.y + (gone + stride) * rise;
            blocked = blocked.max(block(texel(texels, g + way * (gone + 0.5 * stride)), lo, hi));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rain_cover::{CoverGrid, FINE, FINE_SIDE, MARGIN, NO_TOP, RAYS_PER_FRAME, SLAB, SQUARE, SQUARES, SUB};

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
        assert!(source.contains("fn nvf_rain_open(cover: texture_2d<f32>, world: vec3<f32>, slant: vec2<f32>) -> f32"));
        assert!(source.contains("fn nvf_rain_known(cover: texture_2d<f32>, world: vec3<f32>) -> f32"));
        assert!(source.contains("fn nvf_rain_top(cover: texture_2d<f32>, world: vec3<f32>) -> f32"));
        // The slot's own square, and the path against the drift.
        assert!(source.contains("i32(t.y) == square.x && i32(t.z) == square.y"));
        assert!(source.contains("vec2<f32>(-slant.x, slant.y)"));
        assert!(!source.contains("@group") && !source.contains("@binding") && !source.contains("var<storage"), "no bindings of its own");
        assert!(!source.contains("textureSample"), "textureLoad only: the texture is not filterable");
    }
}
