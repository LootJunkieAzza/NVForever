// SPDX-License-Identifier: MIT OR Apache-2.0
//! Live In-Game Foliage Studio & Asset Browser (`F8 -> Foliage Studio` tab).
//!
//! Provides a real-time interactive editor for `world.foliage` codemods and
//! Forge Studio workflows:
//! - Live Asset Browser (scans mounted codemods' `assets/{trees,grass,flora,rocks}` &
//!   auto-pairs LOD0/LOD1/LOD2 + impostor atlases)
//! - Live Terrain Raycast Foliage Painter & Spray Brush with 3D viewport ring gizmo
//! - Real-time Wind, LOD0/1/2, Impostor, Weather/Season & Foliage Shader presets
//! - Live Procedural Scatter Zone & Clearing authoring
//! - Save / Load layout + Forge Studio-compatible Project JSON export

use bevy::prelude::*;
use bevy_egui::egui;
use nvf_codemods::codemod_foliage::FoliageBridge;
use nvf_codemods::codemod_p2a::{fnv_codemod, Phase2aBridge};
use fnv_codemod::foliage::{
    FloraReplacementSpec, FoliageKind, FoliageTarget, FoliageTuningSpec, GrassReplacementSpec,
    PaintedInstanceSpec, ScatterZoneSpec, ShaderEffectSpec, ShaderPreset, SiteProfileSpec,
    TreeReplacementSpec, VariationProfileSpec, WindProfileSpec, ZoneShapeSpec,
};
use std::path::{Path, PathBuf};

pub struct FoliageStudioPlugin;

impl Plugin for FoliageStudioPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FoliageStudioState>()
            .add_systems(Update, (update_brush_raycast, draw_brush_gizmo));
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StudioSubTab {
    #[default]
    BrowserAndBrush,
    PresetsAndSwap,
    WindLodShader,
    ScatterZones,
    SaveAndExport,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RuleKindFilter {
    #[default]
    All,
    Tree,
    Grass,
    Flora,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BrushMode {
    #[default]
    Off,
    PaintSingle,
    SprayCluster,
    Erase,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AssetCategoryFilter {
    #[default]
    All,
    Trees,
    Shrubs,
    Grass,
    Flora,
    Rocks,
}

#[derive(Clone, Debug)]
pub struct DiscoveredAsset {
    pub mod_id: String,
    pub label: String,
    pub category: AssetCategoryFilter,
    pub kind: FoliageKind,
    pub asset_path: String,
    pub lod1_path: Option<String>,
    pub lod2_path: Option<String>,
    pub default_height: f32,
}

#[derive(Resource)]
pub struct FoliageStudioState {
    pub sub_tab: StudioSubTab,
    pub brush_mode: BrushMode,
    pub category: AssetCategoryFilter,
    pub search: String,
    pub assets: Vec<DiscoveredAsset>,
    pub assets_scanned: bool,
    pub selected_idx: Option<usize>,

    // Live brush parameters
    pub brush_radius: f32,
    pub spray_count: u32,
    pub min_spacing: f32,
    pub base_height: f32,
    pub scale_min: f32,
    pub scale_max: f32,
    pub random_yaw: bool,
    pub slope_align: f32,
    pub root_sink: f32,

    // Terrain raycast state (game space)
    pub ray_hit: Option<(Vec3, Vec3)>,
    pub undo_strokes: Vec<Vec<u64>>,
    pub stroke_seq: u64,

    // Live tuning & shader graph editor state
    pub tuning: FoliageTuningSpec,
    pub active_preset: ShaderPreset,
    pub use_shader_override: bool,
    pub shader_editor: ShaderEffectSpec,

    // New scatter zone builder state
    pub zone_name: String,
    pub zone_radius: f32,
    pub zone_density: u32,
    pub zone_min_spacing: f32,
    pub zone_elev_min: f32,
    pub zone_elev_max: f32,
    pub zone_slope_max: f32,
    pub zone_exclude: bool,
    pub zone_seed: u32,

    // Live Species Swapper state
    pub rule_filter: RuleKindFilter,
    pub rule_search: String,
    pub selected_rule_handle: Option<u64>,
    pub swap_scale: f32,
    pub swap_wind: f32,
    pub swap_alpha: f32,

    pub status_banner: Option<String>,
}

impl Default for FoliageStudioState {
    fn default() -> Self {
        Self {
            sub_tab: StudioSubTab::BrowserAndBrush,
            brush_mode: BrushMode::Off,
            category: AssetCategoryFilter::All,
            search: String::new(),
            assets: Vec::new(),
            assets_scanned: false,
            selected_idx: None,
            brush_radius: 480.0,
            spray_count: 6,
            min_spacing: 140.0,
            base_height: 620.0,
            scale_min: 0.85,
            scale_max: 1.2,
            random_yaw: true,
            slope_align: 0.15,
            root_sink: 6.0,
            ray_hit: None,
            undo_strokes: Vec::new(),
            stroke_seq: 1,
            tuning: FoliageTuningSpec::default(),
            active_preset: ShaderPreset::Realism,
            use_shader_override: false,
            shader_editor: ShaderPreset::Realism.defaults(),
            zone_name: "Custom Forest Grove".into(),
            zone_radius: 3200.0,
            zone_density: 18,
            zone_min_spacing: 280.0,
            zone_elev_min: -4000.0,
            zone_elev_max: 24000.0,
            zone_slope_max: 38.0,
            zone_exclude: false,
            zone_seed: 1337,
            rule_filter: RuleKindFilter::All,
            rule_search: String::new(),
            selected_rule_handle: None,
            swap_scale: 1.0,
            swap_wind: 0.7,
            swap_alpha: 0.38,
            status_banner: None,
        }
    }
}

impl FoliageStudioState {
    pub fn ensure_scanned(&mut self, bridge2a: Option<&Phase2aBridge>) {
        if self.assets_scanned {
            return;
        }
        let Some(bridge2a) = bridge2a else {
            return;
        };
        self.rescan_assets(bridge2a);
    }

    pub fn rescan_assets(&mut self, bridge2a: &Phase2aBridge) {
        self.assets.clear();
        for (mod_id, root) in bridge2a.package_roots() {
            let assets_dir = root.join("assets");
            for (sub, cat, kind, def_h) in [
                ("trees", AssetCategoryFilter::Trees, FoliageKind::Tree, 680.0),
                ("grass", AssetCategoryFilter::Grass, FoliageKind::Grass, 42.0),
                ("flora", AssetCategoryFilter::Flora, FoliageKind::Flora, 82.0),
                ("rocks", AssetCategoryFilter::Rocks, FoliageKind::StaticFoliage, 180.0),
            ] {
                let dir = assets_dir.join(sub);
                let Ok(rd) = std::fs::read_dir(&dir) else {
                    continue;
                };
                let mut entries: Vec<String> = rd
                    .flatten()
                    .filter_map(|e| e.file_name().into_string().ok())
                    .filter(|n| n.to_ascii_lowercase().ends_with(".glb"))
                    .collect();
                entries.sort();
                for fname in &entries {
                    let lower = fname.to_ascii_lowercase();
                    if lower.ends_with("_lod1.glb") || lower.ends_with("_lod2.glb") {
                        continue;
                    }
                    let stem = fname.trim_end_matches(".glb");
                    let lod1_name = format!("{stem}_lod1.glb");
                    let lod2_name = format!("{stem}_lod2.glb");
                    let lod1_path = entries
                        .iter()
                        .any(|e| e == &lod1_name)
                        .then(|| format!("assets/{sub}/{lod1_name}"));
                    let lod2_path = entries
                        .iter()
                        .any(|e| e == &lod2_name)
                        .then(|| format!("assets/{sub}/{lod2_name}"));

                    let is_shrub = sub == "trees" && lower.starts_with("shrub_");
                    let actual_cat = if is_shrub {
                        AssetCategoryFilter::Shrubs
                    } else {
                        cat
                    };
                    let default_height = if is_shrub { 145.0 } else { def_h };
                    let label = stem.replace('_', " ");
                    self.assets.push(DiscoveredAsset {
                        mod_id: mod_id.clone(),
                        label,
                        category: actual_cat,
                        kind,
                        asset_path: format!("assets/{sub}/{fname}"),
                        lod1_path,
                        lod2_path,
                        default_height,
                    });
                }
            }
        }
        self.assets_scanned = true;
        if self.selected_idx.is_none() && !self.assets.is_empty() {
            self.selected_idx = Some(0);
            self.base_height = self.assets[0].default_height;
        }
    }

    pub fn selected_asset(&self) -> Option<&DiscoveredAsset> {
        self.selected_idx.and_then(|i| self.assets.get(i))
    }
}

/// Raycast from the camera forward onto loaded exterior terrain (`world.land_surface`)
/// whenever a BrushMode is active, plus handle quick `B` stamp shortcut.
fn update_brush_raycast(
    mut studio: ResMut<FoliageStudioState>,
    cam: Query<&GlobalTransform, crate::fly::WorldCamera>,
    world: Option<Res<crate::world::WorldData>>,
    foliage: Option<Res<FoliageBridge>>,
    keys: Res<ButtonInput<KeyCode>>,
) {
    if studio.brush_mode == BrushMode::Off {
        studio.ray_hit = None;
        return;
    }
    let (Some(cam_tf), Some(world)) = (cam.iter().next(), world) else {
        studio.ray_hit = None;
        return;
    };
    let origin_b = cam_tf.translation();
    let dir_b = *cam_tf.forward();
    // Convert Bevy (x, y_up, -z) -> game (x, y, z_up)
    let origin = Vec3::new(origin_b.x, -origin_b.z, origin_b.y);
    let dir = Vec3::new(dir_b.x, -dir_b.z, dir_b.y).normalize_or_zero();

    // Raymarch against smoothed exterior landscape up to 6,000 game units (~85m).
    let mut hit = None;
    let mut prev_t = 80.0f32;
    let mut prev_above = true;
    for step in 1..=120 {
        let t = 80.0 + step as f32 * 50.0;
        let p = origin + dir * t;
        let cell_size = fnv_world::CELL_SIZE;
        let gx = (p.x / cell_size).floor() as i32;
        let gy = (p.y / cell_size).floor() as i32;
        let lx = p.x - gx as f32 * cell_size;
        let ly = p.y - gy as f32 * cell_size;
        if let Some(surface) = world.land_surface((gx, gy)) {
            if let Some(h) = surface.height_at(lx, ly) {
                let above = p.z >= h;
                if !above && prev_above {
                    // Refine hit point midway along crossing segment.
                    let mid_t = 0.5 * (prev_t + t);
                    let mp = origin + dir * mid_t;
                    let mgx = (mp.x / cell_size).floor() as i32;
                    let mgy = (mp.y / cell_size).floor() as i32;
                    let mlx = mp.x - mgx as f32 * cell_size;
                    let mly = mp.y - mgy as f32 * cell_size;
                    let (hz, nrm) = world
                        .land_surface((mgx, mgy))
                        .map(|s| {
                            (
                                s.height_at(mlx, mly).unwrap_or(h),
                                s.normal_at(mlx, mly)
                                    .map(Vec3::from_array)
                                    .unwrap_or(Vec3::Z),
                            )
                        })
                        .unwrap_or((h, Vec3::Z));
                    hit = Some((Vec3::new(mp.x, mp.y, hz), nrm.normalize_or_zero()));
                    break;
                }
                prev_above = above;
                prev_t = t;
            }
        }
    }
    studio.ray_hit = hit;

    // Hotkey `B` stamps the active brush directly in the live viewport!
    if keys.just_pressed(KeyCode::KeyB) {
        if let (Some(foliage), Some((pos, nrm))) = (foliage.as_deref(), studio.ray_hit) {
            apply_brush_stroke(&mut studio, foliage, &world, pos, nrm);
        }
    }
}

/// Draw a live 3D viewport brush ring & crosshair marker on the terrain hit point.
fn draw_brush_gizmo(studio: Res<FoliageStudioState>, mut gizmos: Gizmos) {
    if studio.brush_mode == BrushMode::Off {
        return;
    }
    let Some((pos_g, _nrm)) = studio.ray_hit else {
        return;
    };
    let pos_b = Vec3::new(pos_g.x, pos_g.z + 10.0, -pos_g.y);
    let color = match studio.brush_mode {
        BrushMode::Erase => Color::srgb(1.0, 0.25, 0.2),
        BrushMode::SprayCluster => Color::srgb(0.2, 0.95, 0.45),
        _ => Color::srgb(0.3, 0.85, 1.0),
    };
    let radius = match studio.brush_mode {
        BrushMode::PaintSingle => 65.0,
        _ => studio.brush_radius,
    };
    gizmos.circle(
        Isometry3d::new(pos_b, Quat::from_rotation_x(std::f32::consts::FRAC_PI_2)),
        radius,
        color,
    );
    gizmos.line(pos_b, pos_b + Vec3::Y * 140.0, color);
}

fn apply_brush_stroke(
    studio: &mut FoliageStudioState,
    foliage: &FoliageBridge,
    world: &crate::world::WorldData,
    hit_pos: Vec3,
    hit_normal: Vec3,
) {
    match studio.brush_mode {
        BrushMode::Off => {}
        BrushMode::Erase => {
            let removed = foliage.studio_erase_painted_in_radius(hit_pos.to_array(), studio.brush_radius);
            studio.status_banner = Some(format!(
                "Erased {removed} painted instance(s) within {:.0} units",
                studio.brush_radius
            ));
        }
        BrushMode::PaintSingle => {
            let Some(asset) = studio.selected_asset().cloned() else {
                studio.status_banner = Some("Select an asset in the browser first.".into());
                return;
            };
            studio.stroke_seq = studio.stroke_seq.wrapping_add(1);
            let h = crate::codemod_foliage::pos_hash(hit_pos + Vec3::splat(studio.stroke_seq as f32));
            let u0 = ((h & 0xFFFF) as f32) / 65535.0;
            let u1 = (((h >> 16) & 0xFFFF) as f32) / 65535.0;
            let scale = studio.scale_min + (studio.scale_max - studio.scale_min) * u0;
            let yaw = if studio.random_yaw {
                u1 * std::f32::consts::TAU
            } else {
                0.0
            };
            let (pitch, roll) = slope_pitch_roll(hit_normal, studio.slope_align);
            let handle = foliage.studio_paint_instance(
                asset.mod_id.clone(),
                PaintedInstanceSpec {
                    asset_path: asset.asset_path,
                    lod1_asset: asset.lod1_path,
                    lod2_asset: asset.lod2_path,
                    kind: asset.kind,
                    worldspace: None,
                    position: [hit_pos.x, hit_pos.y, hit_pos.z - studio.root_sink],
                    yaw_rad: yaw,
                    pitch_rad: pitch,
                    roll_rad: roll,
                    scale,
                    base_height: studio.base_height,
                    wind: Some(WindProfileSpec::default()),
                    shader: studio.use_shader_override.then_some(studio.shader_editor),
                    alpha_cutoff: 0.42,
                    visible: true,
                    group_id: None,
                    label: None,
                },
            );
            studio.undo_strokes.push(vec![handle]);
            studio.status_banner = Some(format!("Planted `{}` at ({:.0}, {:.0}, {:.0})", asset.label, hit_pos.x, hit_pos.y, hit_pos.z));
        }
        BrushMode::SprayCluster => {
            let Some(asset) = studio.selected_asset().cloned() else {
                studio.status_banner = Some("Select an asset in the browser first.".into());
                return;
            };
            studio.stroke_seq = studio.stroke_seq.wrapping_add(1);
            let mut placed_handles = Vec::new();
            let mut placed_xy: Vec<(f32, f32)> = Vec::new();
            let min_sp2 = studio.min_spacing * studio.min_spacing;
            let cell_size = fnv_world::CELL_SIZE;
            for i in 0..(studio.spray_count * 4) {
                if placed_handles.len() >= studio.spray_count as usize {
                    break;
                }
                let h = crate::codemod_foliage::pos_hash(
                    hit_pos + Vec3::new((i as f32) * 19.3, (studio.stroke_seq as f32) * 37.1, 0.0),
                );
                let r = (((h & 0xFFFF) as f32) / 65535.0).sqrt() * studio.brush_radius;
                let ang = ((((h >> 16) & 0xFFFF) as f32) / 65535.0) * std::f32::consts::TAU;
                let wx = hit_pos.x + r * ang.cos();
                let wy = hit_pos.y + r * ang.sin();
                if placed_xy
                    .iter()
                    .any(|&(px, py)| (px - wx).powi(2) + (py - wy).powi(2) < min_sp2)
                {
                    continue;
                }
                let gx = (wx / cell_size).floor() as i32;
                let gy = (wy / cell_size).floor() as i32;
                let lx = wx - gx as f32 * cell_size;
                let ly = wy - gy as f32 * cell_size;
                let (wz, nrm) = world
                    .land_surface((gx, gy))
                    .map(|s| {
                        (
                            s.height_at(lx, ly).unwrap_or(hit_pos.z),
                            s.normal_at(lx, ly).map(Vec3::from_array).unwrap_or(Vec3::Z),
                        )
                    })
                    .unwrap_or((hit_pos.z, hit_normal));
                let u_scale = (((h >> 32) & 0xFFFF) as f32) / 65535.0;
                let u_yaw = (((h >> 48) & 0xFFFF) as f32) / 65535.0;
                let scale = studio.scale_min + (studio.scale_max - studio.scale_min) * u_scale;
                let yaw = if studio.random_yaw {
                    u_yaw * std::f32::consts::TAU
                } else {
                    0.0
                };
                let (pitch, roll) = slope_pitch_roll(nrm, studio.slope_align);
                let handle = foliage.studio_paint_instance(
                    asset.mod_id.clone(),
                    PaintedInstanceSpec {
                        asset_path: asset.asset_path.clone(),
                        lod1_asset: asset.lod1_path.clone(),
                        lod2_asset: asset.lod2_path.clone(),
                        kind: asset.kind,
                        worldspace: None,
                        position: [wx, wy, wz - studio.root_sink],
                        yaw_rad: yaw,
                        pitch_rad: pitch,
                        roll_rad: roll,
                        scale,
                        base_height: studio.base_height,
                        wind: Some(WindProfileSpec::default()),
                        shader: studio.use_shader_override.then_some(studio.shader_editor),
                        alpha_cutoff: 0.42,
                        visible: true,
                        group_id: None,
                        label: None,
                    },
                );
                placed_xy.push((wx, wy));
                placed_handles.push(handle);
            }
            let n = placed_handles.len();
            if !placed_handles.is_empty() {
                studio.undo_strokes.push(placed_handles);
            }
            studio.status_banner = Some(format!(
                "Sprayed {n} `{}` instance(s) across radius {:.0}",
                asset.label, studio.brush_radius
            ));
        }
    }
}

fn slope_pitch_roll(normal: Vec3, slope_align: f32) -> (f32, f32) {
    if slope_align <= 0.01 {
        return (0.0, 0.0);
    }
    let n = normal.normalize_or_zero();
    let pitch = (-n.y).asin().clamp(-0.6, 0.6) * slope_align;
    let roll = n.x.asin().clamp(-0.6, 0.6) * slope_align;
    (pitch, roll)
}

/// Draw the full Foliage Studio tab inside `F8` Code Mod DevTools.
pub fn draw_foliage_studio_tab(
    ui: &mut egui::Ui,
    studio: &mut FoliageStudioState,
    foliage: Option<&FoliageBridge>,
    bridge2a: Option<&Phase2aBridge>,
    world: Option<&crate::world::WorldData>,
) {
    studio.ensure_scanned(bridge2a);

    let Some(foliage) = foliage else {
        ui.label("FoliageBridge not active (start in --play mode with code mods enabled).");
        return;
    };

    let (n_tree, n_lod, n_grass, n_flora, n_zones, n_painted) = foliage.stats();
    ui.horizontal_wrapped(|ui| {
        ui.strong("Foliage Studio");
        ui.separator();
        ui.label(format!(
            "Rules: {n_tree} TREE · {n_lod} LOD · {n_grass} GRAS · {n_flora} FLOR | {n_zones} Zones | {n_painted} Painted"
        ));
    });
    if let Some(msg) = &studio.status_banner {
        ui.colored_label(egui::Color32::from_rgb(130, 225, 160), msg);
    }

    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(
            &mut studio.sub_tab,
            StudioSubTab::BrowserAndBrush,
            "Asset Browser & Brush",
        );
        ui.selectable_value(
            &mut studio.sub_tab,
            StudioSubTab::PresetsAndSwap,
            "Presets & Species Swap",
        );
        ui.selectable_value(
            &mut studio.sub_tab,
            StudioSubTab::WindLodShader,
            "Wind / LOD / Shader Graph",
        );
        ui.selectable_value(
            &mut studio.sub_tab,
            StudioSubTab::ScatterZones,
            "Scatter Zones",
        );
        ui.selectable_value(
            &mut studio.sub_tab,
            StudioSubTab::SaveAndExport,
            "Save & Forge Export",
        );
    });
    ui.separator();

    match studio.sub_tab {
        StudioSubTab::BrowserAndBrush => {
            draw_browser_and_brush(ui, studio, foliage, bridge2a, world)
        }
        StudioSubTab::PresetsAndSwap => draw_presets_and_swap(ui, studio, foliage),
        StudioSubTab::WindLodShader => draw_wind_lod_shader(ui, studio, foliage),
        StudioSubTab::ScatterZones => draw_scatter_zones(ui, studio, foliage),
        StudioSubTab::SaveAndExport => draw_save_and_export(ui, studio, foliage),
    }
}

fn parse_target_desc(desc: &str) -> FoliageTarget {
    if desc == "all" {
        FoliageTarget::All
    } else if let Some(hex) = desc.strip_prefix("form_id:0x") {
        FoliageTarget::FormId(u32::from_str_radix(hex, 16).unwrap_or(0))
    } else if let Some(edid) = desc.strip_prefix("editor_id:") {
        FoliageTarget::EditorId(edid.to_string())
    } else if let Some(prefix) = desc.strip_prefix("prefix:") {
        FoliageTarget::EditorIdPrefix(prefix.to_string())
    } else if let Some(sub) = desc.strip_prefix("path:") {
        FoliageTarget::ModelPathContains(sub.to_string())
    } else {
        FoliageTarget::EditorId(desc.to_string())
    }
}

fn draw_presets_and_swap(
    ui: &mut egui::Ui,
    studio: &mut FoliageStudioState,
    foliage: &FoliageBridge,
) {
    let mut tuning_changed = false;

    ui.strong("Quality & LOD Distance Presets (Live)");
    ui.horizontal_wrapped(|ui| {
        for (label, mult, msg) in [
            ("Ultra Hero LOD (2.2x)", 2.2_f32, "Applied Ultra Hero LOD (2.2x LOD0/1/2 reach)."),
            ("High Detail (1.45x)", 1.45_f32, "Applied High Detail LOD (1.45x reach)."),
            ("Balanced (1.0x)", 1.0_f32, "Applied Balanced LOD (1.0x reach)."),
            ("Performance (0.65x)", 0.65_f32, "Applied Performance LOD (0.65x reach)."),
        ] {
            if ui.button(label).clicked() {
                studio.tuning.lod_distance_mult = mult;
                tuning_changed = true;
                studio.status_banner = Some(msg.into());
            }
        }
    });

    ui.add_space(4.0);
    ui.strong("Atmosphere & Foliage Mood Presets (Live GPU)");
    ui.horizontal_wrapped(|ui| {
        if ui.button("Natural Default").clicked() {
            studio.tuning.wind_strength_mult = 1.0;
            studio.tuning.wind_speed_mult = 1.0;
            studio.tuning.gust_mult = 1.0;
            studio.tuning.grass_height_mult = 1.0;
            studio.tuning.autumn_shift = 0.0;
            studio.tuning.snow_override = 0.0;
            studio.tuning.frost_override = 0.0;
            studio.tuning.wetness_override = 0.0;
            studio.use_shader_override = false;
            studio.tuning.shader_override = None;
            tuning_changed = true;
            studio.status_banner = Some("Restored Natural Default foliage preset.".into());
        }
        if ui.button("Lush Vibrant Forest").clicked() {
            studio.tuning.grass_height_mult = 1.18;
            studio.tuning.autumn_shift = 0.0;
            studio.tuning.snow_override = 0.0;
            studio.tuning.frost_override = 0.0;
            studio.tuning.wetness_override = 0.08;
            let mut s = ShaderPreset::Realism.defaults();
            s.saturation = 1.14;
            s.brightness = 1.08;
            s.subsurface_backlight = 0.56;
            s.canopy_ao = 0.22;
            s.bark_moss = 0.26;
            studio.shader_editor = s;
            studio.use_shader_override = true;
            tuning_changed = true;
            studio.status_banner = Some("Applied Lush Vibrant Forest preset.".into());
        }
        if ui.button("Crisp Autumn").clicked() {
            studio.tuning.autumn_shift = 0.85;
            studio.tuning.snow_override = 0.0;
            studio.tuning.frost_override = 0.0;
            studio.tuning.wetness_override = 0.05;
            let mut s = ShaderPreset::Realism.defaults();
            s.saturation = 1.12;
            s.brightness = 1.06;
            s.subsurface_backlight = 0.52;
            s.canopy_ao = 0.24;
            studio.shader_editor = s;
            studio.use_shader_override = true;
            tuning_changed = true;
            studio.status_banner = Some("Applied Crisp Autumn preset.".into());
        }
        if ui.button("Alpine Winter Snow").clicked() {
            studio.tuning.autumn_shift = 0.0;
            studio.tuning.snow_override = 0.72;
            studio.tuning.frost_override = 0.55;
            studio.tuning.wetness_override = 0.0;
            studio.tuning.wind_strength_mult = 1.25;
            studio.use_shader_override = false;
            studio.tuning.shader_override = None;
            tuning_changed = true;
            studio.status_banner = Some("Applied Alpine Winter Snow preset.".into());
        }
        if ui.button("Storm & Wet Bark").clicked() {
            studio.tuning.wind_strength_mult = 2.1;
            studio.tuning.wind_speed_mult = 1.5;
            studio.tuning.gust_mult = 2.2;
            studio.tuning.wetness_override = 0.78;
            studio.tuning.snow_override = 0.0;
            studio.use_shader_override = false;
            studio.tuning.shader_override = None;
            tuning_changed = true;
            studio.status_banner = Some("Applied Storm & Wet Bark preset.".into());
        }
        if ui.button("Sun-Bleached Arid").clicked() {
            studio.tuning.grass_height_mult = 0.82;
            studio.tuning.autumn_shift = 0.35;
            studio.tuning.snow_override = 0.0;
            studio.tuning.wetness_override = 0.0;
            let mut s = ShaderPreset::Realism.defaults();
            s.saturation = 0.80;
            s.brightness = 1.04;
            s.contrast = 1.08;
            s.subsurface_backlight = 0.34;
            s.canopy_ao = 0.26;
            s.bark_moss = 0.0;
            studio.shader_editor = s;
            studio.use_shader_override = true;
            tuning_changed = true;
            studio.status_banner = Some("Applied Sun-Bleached Arid preset.".into());
        }
    });

    if tuning_changed {
        studio.tuning.shader_override = studio.use_shader_override.then_some(studio.shader_editor);
        foliage.set_tuning(studio.tuning.clone());
    }

    ui.separator();
    ui.strong("Live Species Swapper (Replace Any Active Rule On-The-Fly)");
    let sel_asset_label = studio
        .selected_asset()
        .map(|a| format!("{} ({})", a.label, a.asset_path))
        .unwrap_or_else(|| "None — pick an asset in 'Asset Browser & Brush' tab".into());
    ui.label(format!("Replacement Asset: {sel_asset_label}"));

    ui.horizontal_wrapped(|ui| {
        ui.add(egui::Slider::new(&mut studio.swap_scale, 0.35..=2.2).text("Swap Scale"));
        ui.add(egui::Slider::new(&mut studio.swap_wind, 0.0..=2.0).text("Swap Wind"));
        ui.add(egui::Slider::new(&mut studio.swap_alpha, 0.2..=0.65).text("Alpha Cutoff"));
    });

    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(&mut studio.rule_filter, RuleKindFilter::All, "All");
        ui.selectable_value(&mut studio.rule_filter, RuleKindFilter::Tree, "Trees");
        ui.selectable_value(&mut studio.rule_filter, RuleKindFilter::Grass, "Grass");
        ui.selectable_value(
            &mut studio.rule_filter,
            RuleKindFilter::Flora,
            "Static & Flora",
        );
        ui.label("Search:");
        ui.text_edit_singleline(&mut studio.rule_search);
    });

    let rules = foliage.studio_rules_snapshot();
    let q = studio.rule_search.trim().to_ascii_lowercase();
    let mut selected_rule = None;
    egui::ScrollArea::vertical().max_height(155.0).show(ui, |ui| {
        for r in &rules {
            let kind_ok = match studio.rule_filter {
                RuleKindFilter::All => true,
                RuleKindFilter::Tree => r.kind == FoliageKind::Tree,
                RuleKindFilter::Grass => r.kind == FoliageKind::Grass,
                RuleKindFilter::Flora => {
                    matches!(r.kind, FoliageKind::Flora | FoliageKind::StaticFoliage)
                }
            };
            if !kind_ok {
                continue;
            }
            if !q.is_empty()
                && !r.target_desc.to_ascii_lowercase().contains(&q)
                && !r.asset_path.to_ascii_lowercase().contains(&q)
            {
                continue;
            }
            let is_sel = studio.selected_rule_handle == Some(r.handle);
            if is_sel {
                selected_rule = Some(r.clone());
            }
            let tag = match r.kind {
                FoliageKind::Tree => "TREE",
                FoliageKind::Grass => "GRAS",
                FoliageKind::Flora | FoliageKind::StaticFoliage => "FLOR/STAT",
            };
            let short_asset = r.asset_path.rsplit('/').next().unwrap_or(&r.asset_path);
            let line = format!("[{tag}] {}  ->  {} (p={})", r.target_desc, short_asset, r.priority);
            if ui.selectable_label(is_sel, line).clicked() {
                studio.selected_rule_handle = Some(r.handle);
                selected_rule = Some(r.clone());
            }
        }
    });

    ui.horizontal_wrapped(|ui| {
        let can_swap = selected_rule.is_some() && studio.selected_asset().is_some();
        if ui
            .add_enabled(can_swap, egui::Button::new("Swap Selected Rule Live"))
            .clicked()
        {
            if let (Some(rule), Some(asset)) = (selected_rule.clone(), studio.selected_asset().cloned()) {
                let target = parse_target_desc(&rule.target_desc);
                let new_priority = rule.priority.saturating_add(10).max(50);
                let new_h = match rule.kind {
                    FoliageKind::Grass => foliage.studio_replace_grass(
                        asset.mod_id.clone(),
                        target,
                        GrassReplacementSpec {
                            mesh_asset: asset.asset_path.clone(),
                            scale: studio.swap_scale,
                            z_offset: -1.5,
                            fit_to_vanilla_height: true,
                            sway_scale: studio.swap_wind,
                            alpha_cutoff: studio.swap_alpha,
                            density_mult: 1.25,
                            area: rule.area.clone(),
                            priority: new_priority,
                        },
                    ),
                    FoliageKind::Tree => foliage.studio_replace_tree(
                        asset.mod_id.clone(),
                        target,
                        TreeReplacementSpec {
                            variants: vec![asset.asset_path.clone()],
                            lod1_variants: asset.lod1_path.clone().into_iter().collect(),
                            lod1_distance: 4800.0,
                            lod2_variants: asset.lod2_path.clone().into_iter().collect(),
                            lod2_distance: 10500.0,
                            scale: studio.swap_scale,
                            z_offset: -5.0,
                            fit_to_vanilla_height: true,
                            wind_sway: studio.swap_wind,
                            wind: Some(WindProfileSpec {
                                sway: studio.swap_wind,
                                ..Default::default()
                            }),
                            variation: Some(VariationProfileSpec {
                                scale_min: 0.86,
                                scale_max: 1.16,
                                tilt_max_deg: 2.8,
                                random_yaw: false,
                                hue_jitter: 0.0,
                                value_jitter: 0.0,
                            }),
                            shader: studio.use_shader_override.then_some(studio.shader_editor),
                            site: Some(SiteProfileSpec {
                                root_depth_sink: 6.0,
                                slope_align: 0.12,
                                collider_radius_scale: 0.0,
                            }),
                            alpha_cutoff: studio.swap_alpha,
                            billboard_texture: None,
                            billboard_size: None,
                            impostor: None,
                            area: rule.area.clone(),
                            priority: new_priority,
                        },
                    ),
                    _ => foliage.studio_replace_flora(
                        asset.mod_id.clone(),
                        target,
                        FloraReplacementSpec {
                            variants: vec![asset.asset_path.clone()],
                            scale: studio.swap_scale,
                            z_offset: -4.0,
                            fit_to_vanilla_height: true,
                            wind_sway: studio.swap_wind,
                            wind: Some(WindProfileSpec {
                                sway: studio.swap_wind,
                                ..Default::default()
                            }),
                            variation: Some(VariationProfileSpec {
                                scale_min: 0.86,
                                scale_max: 1.16,
                                tilt_max_deg: 3.0,
                                random_yaw: false,
                                hue_jitter: 0.0,
                                value_jitter: 0.0,
                            }),
                            shader: studio.use_shader_override.then_some(studio.shader_editor),
                            site: Some(SiteProfileSpec {
                                root_depth_sink: 5.0,
                                slope_align: 0.15,
                                collider_radius_scale: 0.0,
                            }),
                            alpha_cutoff: studio.swap_alpha,
                            area: rule.area.clone(),
                            priority: new_priority,
                        },
                    ),
                };
                studio.selected_rule_handle = Some(new_h);
                studio.status_banner = Some(format!(
                    "Swapped `{}` -> `{}` live!",
                    rule.target_desc, asset.label
                ));
            }
        }
        if ui
            .add_enabled(selected_rule.is_some(), egui::Button::new("Remove Selected Rule"))
            .clicked()
        {
            if let Some(rule) = selected_rule {
                foliage.studio_remove_rule(rule.handle);
                studio.selected_rule_handle = None;
                studio.status_banner = Some(format!("Removed rule `{}`.", rule.target_desc));
            }
        }
    });
}

fn draw_browser_and_brush(
    ui: &mut egui::Ui,
    studio: &mut FoliageStudioState,
    foliage: &FoliageBridge,
    bridge2a: Option<&Phase2aBridge>,
    world: Option<&crate::world::WorldData>,
) {
    // Brush bar
    ui.horizontal_wrapped(|ui| {
        ui.label("Brush:");
        ui.selectable_value(&mut studio.brush_mode, BrushMode::Off, "Off");
        ui.selectable_value(&mut studio.brush_mode, BrushMode::PaintSingle, "Paint Single");
        ui.selectable_value(&mut studio.brush_mode, BrushMode::SprayCluster, "Scatter Spray");
        ui.selectable_value(&mut studio.brush_mode, BrushMode::Erase, "Erase");
        if ui.button("Stamp Now [B]").clicked() {
            if let (Some(world), Some((pos, nrm))) = (world, studio.ray_hit) {
                apply_brush_stroke(studio, foliage, world, pos, nrm);
            } else {
                let p = foliage.climate_state().player_pos;
                if let Some(world) = world {
                    apply_brush_stroke(studio, foliage, world, Vec3::from_array(p), Vec3::Z);
                }
            }
        }
        if ui.button("Undo").clicked() {
            if let Some(handles) = studio.undo_strokes.pop() {
                for h in handles {
                    foliage.studio_remove_painted(h);
                }
                studio.status_banner = Some("Undid last foliage brush stroke.".into());
            }
        }
        if ui.button("Clear Painted").clicked() {
            foliage.studio_clear_all();
            studio.undo_strokes.clear();
            studio.status_banner = Some("Cleared all Foliage Studio painted instances & zones.".into());
        }
    });

    ui.horizontal_wrapped(|ui| {
        ui.add(egui::Slider::new(&mut studio.brush_radius, 64.0..=2400.0).text("Radius"));
        ui.add(egui::Slider::new(&mut studio.spray_count, 1..=24).text("Spray Count"));
        ui.add(egui::Slider::new(&mut studio.base_height, 24.0..=1600.0).text("Height"));
    });
    ui.horizontal_wrapped(|ui| {
        ui.add(egui::Slider::new(&mut studio.scale_min, 0.3..=2.0).text("Scale Min"));
        ui.add(egui::Slider::new(&mut studio.scale_max, studio.scale_min..=3.0).text("Scale Max"));
        ui.add(egui::Slider::new(&mut studio.slope_align, 0.0..=1.0).text("Slope Align"));
        ui.add(egui::Slider::new(&mut studio.root_sink, -16.0..=48.0).text("Root Sink"));
        ui.checkbox(&mut studio.random_yaw, "Random Yaw");
    });

    ui.separator();

    // Asset Browser filters
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(&mut studio.category, AssetCategoryFilter::All, "All");
        ui.selectable_value(&mut studio.category, AssetCategoryFilter::Trees, "Trees");
        ui.selectable_value(&mut studio.category, AssetCategoryFilter::Shrubs, "Shrubs");
        ui.selectable_value(&mut studio.category, AssetCategoryFilter::Grass, "Grass");
        ui.selectable_value(&mut studio.category, AssetCategoryFilter::Flora, "Flora");
        ui.selectable_value(&mut studio.category, AssetCategoryFilter::Rocks, "Rocks");
        ui.label("Search:");
        ui.text_edit_singleline(&mut studio.search);
        if ui.button("Rescan").clicked() {
            if let Some(b2a) = bridge2a {
                studio.rescan_assets(b2a);
            }
        }
    });

    let q = studio.search.trim().to_ascii_lowercase();
    egui::ScrollArea::vertical().max_height(210.0).show(ui, |ui| {
        for i in 0..studio.assets.len() {
            let a = &studio.assets[i];
            if studio.category != AssetCategoryFilter::All && a.category != studio.category {
                continue;
            }
            if !q.is_empty() && !a.label.to_ascii_lowercase().contains(&q) {
                continue;
            }
            let selected = studio.selected_idx == Some(i);
            let lod_tag = match (&a.lod1_path, &a.lod2_path) {
                (Some(_), Some(_)) => " [LOD0/1/2]",
                (Some(_), None) => " [LOD0/1]",
                _ => "",
            };
            let text = format!("{}  ({}){lod_tag}", a.label, a.mod_id);
            if ui.selectable_label(selected, text).clicked() {
                studio.selected_idx = Some(i);
                studio.base_height = a.default_height;
            }
        }
    });
}

fn draw_wind_lod_shader(
    ui: &mut egui::Ui,
    studio: &mut FoliageStudioState,
    foliage: &FoliageBridge,
) {
    let climate = foliage.climate_state();
    ui.label(format!(
        "Live Climate: {} | Weather: {} | Wind: {:.2} | Rain: {} | Snow: {} | Date: M{} D{} (DoY {:.0}) | Alt: {:.0}",
        if climate.worldspace_name.is_empty() { "Exterior" } else { &climate.worldspace_name },
        if climate.weather_name.is_empty() { "Default" } else { &climate.weather_name },
        climate.wind_speed,
        climate.is_raining,
        climate.is_snowing,
        climate.game_month,
        climate.game_day,
        climate.day_of_year,
        climate.player_pos[2],
    ));
    ui.separator();

    let mut changed = false;
    egui::ScrollArea::vertical().max_height(290.0).show(ui, |ui| {
        ui.strong("Wind & LOD Tuning (Live GPU Update)");
        changed |= ui
            .add(egui::Slider::new(&mut studio.tuning.wind_strength_mult, 0.0..=3.5).text("Wind Strength Mult"))
            .changed();
        changed |= ui
            .add(egui::Slider::new(&mut studio.tuning.wind_speed_mult, 0.1..=3.0).text("Wind Speed Mult"))
            .changed();
        changed |= ui
            .add(egui::Slider::new(&mut studio.tuning.gust_mult, 0.0..=3.5).text("Gust Wave Mult"))
            .changed();
        changed |= ui
            .add(egui::Slider::new(&mut studio.tuning.lod_distance_mult, 0.25..=4.5).text("LOD0/1/2 Distance Mult"))
            .changed();
        changed |= ui
            .add(egui::Slider::new(&mut studio.tuning.grass_height_mult, 0.3..=2.5).text("Grass Height Mult"))
            .changed();

        ui.separator();
        ui.strong("Season & Weather Accumulation");
        changed |= ui
            .add(egui::Slider::new(&mut studio.tuning.autumn_shift, 0.0..=1.0).text("Autumn Shift"))
            .changed();
        changed |= ui
            .add(egui::Slider::new(&mut studio.tuning.snow_override, 0.0..=1.0).text("Snow Cover"))
            .changed();
        changed |= ui
            .add(egui::Slider::new(&mut studio.tuning.frost_override, 0.0..=1.0).text("Frost Rime"))
            .changed();
        changed |= ui
            .add(egui::Slider::new(&mut studio.tuning.wetness_override, 0.0..=1.0).text("Rain Wetness"))
            .changed();

        ui.separator();
        ui.strong("Foliage Shader Preset");
        changed |= ui
            .checkbox(
                &mut studio.use_shader_override,
                "Override all foliage with live Shader Graph below",
            )
            .changed();
        ui.horizontal_wrapped(|ui| {
            for (preset, name) in [
                (ShaderPreset::Standard, "Standard"),
                (ShaderPreset::Realism, "Realism"),
                (ShaderPreset::Anime, "Anime"),
                (ShaderPreset::Sakura, "Sakura"),
                (ShaderPreset::Woodcut, "Woodcut"),
                (ShaderPreset::Aurora, "Aurora"),
                (ShaderPreset::Ember, "Ember"),
                (ShaderPreset::Copper, "Copper"),
                (ShaderPreset::Porcelain, "Porcelain"),
                (ShaderPreset::Gale, "Gale"),
            ] {
                if ui
                    .selectable_label(studio.active_preset == preset, name)
                    .clicked()
                {
                    studio.active_preset = preset;
                    studio.shader_editor = preset.defaults();
                    studio.use_shader_override = true;
                    changed = true;
                }
            }
        });

        let s = &mut studio.shader_editor;
        changed |= ui
            .add(egui::Slider::new(&mut s.saturation, 0.0..=2.5).text("Saturation"))
            .changed();
        changed |= ui
            .add(egui::Slider::new(&mut s.contrast, 0.4..=2.2).text("Contrast"))
            .changed();
        changed |= ui
            .add(egui::Slider::new(&mut s.brightness, 0.3..=2.0).text("Brightness"))
            .changed();
        changed |= ui
            .add(egui::Slider::new(&mut s.subsurface_backlight, 0.0..=2.0).text("Subsurface Backlight"))
            .changed();
        changed |= ui
            .add(egui::Slider::new(&mut s.rim_light, 0.0..=2.0).text("Rim Light"))
            .changed();
        changed |= ui
            .add(egui::Slider::new(&mut s.canopy_ao, 0.0..=1.0).text("Canopy AO"))
            .changed();
        changed |= ui
            .add(egui::Slider::new(&mut s.bark_moss, 0.0..=1.0).text("Bark Moss"))
            .changed();
        changed |= ui
            .add(egui::Slider::new(&mut s.cel_bands, 0.0..=8.0).text("Cel Bands (0=PBR)"))
            .changed();
        changed |= ui.checkbox(&mut s.unlit, "Unlit Stylized Pass").changed();
    });

    if changed {
        studio.tuning.shader_override = studio.use_shader_override.then_some(studio.shader_editor);
        foliage.set_tuning(studio.tuning.clone());
    }
}

fn draw_scatter_zones(
    ui: &mut egui::Ui,
    studio: &mut FoliageStudioState,
    foliage: &FoliageBridge,
) {
    ui.horizontal(|ui| {
        ui.label("Zone Name:");
        ui.text_edit_singleline(&mut studio.zone_name);
        ui.checkbox(&mut studio.zone_exclude, "Exclusion Clearing");
    });
    ui.horizontal_wrapped(|ui| {
        ui.add(egui::Slider::new(&mut studio.zone_radius, 400.0..=24000.0).text("Radius"));
        ui.add(egui::Slider::new(&mut studio.zone_density, 1..=96).text("Density / Cell"));
        ui.add(egui::Slider::new(&mut studio.zone_min_spacing, 64.0..=1200.0).text("Min Spacing"));
    });
    ui.horizontal_wrapped(|ui| {
        ui.add(egui::Slider::new(&mut studio.zone_elev_min, -8000.0..=24000.0).text("Elev Min"));
        ui.add(egui::Slider::new(&mut studio.zone_elev_max, studio.zone_elev_min..=32000.0).text("Elev Max"));
        ui.add(egui::Slider::new(&mut studio.zone_slope_max, 5.0..=85.0).text("Slope Max°"));
    });

    if ui.button("Add Scatter Zone at Player Position").clicked() {
        let p = foliage.climate_state().player_pos;
        let asset = studio.selected_asset().cloned();
        if !studio.zone_exclude && asset.is_none() {
            studio.status_banner = Some("Select an asset in Asset Browser first.".into());
        } else {
            let (mod_id, kind, variants, lod1, lod2) = match asset {
                Some(a) => (
                    a.mod_id,
                    a.kind,
                    vec![a.asset_path],
                    a.lod1_path.into_iter().collect(),
                    a.lod2_path.into_iter().collect(),
                ),
                None => ("foliage-studio".into(), FoliageKind::Tree, vec![], vec![], vec![]),
            };
            studio.zone_seed = studio.zone_seed.wrapping_add(17);
            let h = foliage.studio_add_scatter_zone(
                mod_id,
                ScatterZoneSpec {
                    name: studio.zone_name.clone(),
                    kind,
                    worldspace: None,
                    shape: ZoneShapeSpec::Circle {
                        cx: p[0],
                        cy: p[1],
                        radius: studio.zone_radius,
                    },
                    exclude: studio.zone_exclude,
                    elevation_min: studio.zone_elev_min,
                    elevation_max: studio.zone_elev_max,
                    slope_min_deg: 0.0,
                    slope_max_deg: studio.zone_slope_max,
                    density_per_cell: studio.zone_density,
                    min_spacing: studio.zone_min_spacing,
                    seed: studio.zone_seed,
                    variants,
                    lod1_variants: lod1,
                    lod1_distance: 3400.0,
                    lod2_variants: lod2,
                    lod2_distance: 6800.0,
                    base_height: studio.base_height,
                    scale: 1.0,
                    z_offset: -4.0,
                    wind: Some(WindProfileSpec::default()),
                    variation: Some(VariationProfileSpec {
                        scale_min: studio.scale_min,
                        scale_max: studio.scale_max,
                        tilt_max_deg: 3.5,
                        random_yaw: true,
                        hue_jitter: 0.0,
                        value_jitter: 0.0,
                    }),
                    shader: studio.use_shader_override.then_some(studio.shader_editor),
                    site: Some(SiteProfileSpec {
                        root_depth_sink: studio.root_sink,
                        slope_align: studio.slope_align,
                        collider_radius_scale: 0.0,
                    }),
                    alpha_cutoff: 0.42,
                    priority: 10,
                },
            );
            studio.status_banner = Some(format!(
                "Added scatter zone `{}` (handle {h:#x}) at ({:.0}, {:.0})",
                studio.zone_name, p[0], p[1]
            ));
        }
    }

    ui.separator();
    let zones = foliage.scatter_zones();
    egui::ScrollArea::vertical().max_height(160.0).show(ui, |ui| {
        for z in zones {
            ui.horizontal(|ui| {
                let kind_lbl = if z.spec.exclude { "CLEARING" } else { "SCATTER" };
                ui.label(format!(
                    "[{kind_lbl}] {} ({} / cell, seed {})",
                    z.spec.name, z.spec.density_per_cell, z.spec.seed
                ));
                if ui.button("Remove").clicked() {
                    foliage.studio_remove_scatter_zone(z.handle);
                }
            });
        }
    });
}

fn draw_save_and_export(
    ui: &mut egui::Ui,
    studio: &mut FoliageStudioState,
    foliage: &FoliageBridge,
) {
    let dir = fnv_install::EngineHome::user()
        .map(|h| h.root)
        .unwrap_or_else(|| PathBuf::from("."));
    let layout_path = dir.join("foliage-studio-layout.json");
    let forge_path = dir.join("foliage-forge-project.json");

    ui.label(format!("Layout file: {}", layout_path.display()));
    ui.label(format!("Forge Studio export: {}", forge_path.display()));
    ui.add_space(6.0);

    ui.horizontal(|ui| {
        if ui.button("Save Foliage Layout").clicked() {
            match save_layout_json(&layout_path, studio, foliage) {
                Ok(n) => {
                    studio.status_banner = Some(format!("Saved {n} item(s) to {}", layout_path.display()));
                }
                Err(e) => studio.status_banner = Some(format!("Save failed: {e}")),
            }
        }
        if ui.button("Export Forge Studio Project JSON").clicked() {
            match export_forge_project_json(&forge_path, studio, foliage) {
                Ok(n) => {
                    studio.status_banner =
                        Some(format!("Exported {n} Forge Studio object(s) to {}", forge_path.display()));
                }
                Err(e) => studio.status_banner = Some(format!("Forge export failed: {e}")),
            }
        }
    });
}

fn save_layout_json(
    path: &Path,
    studio: &FoliageStudioState,
    foliage: &FoliageBridge,
) -> Result<usize, String> {
    let painted = foliage.painted_instances();
    let zones = foliage.scatter_zones();
    let payload = serde_json::json!({
        "format": "nvforever-foliage-studio-v1",
        "tuning": {
            "wind_strength_mult": studio.tuning.wind_strength_mult,
            "wind_speed_mult": studio.tuning.wind_speed_mult,
            "gust_mult": studio.tuning.gust_mult,
            "lod_distance_mult": studio.tuning.lod_distance_mult,
            "grass_height_mult": studio.tuning.grass_height_mult,
            "snow_override": studio.tuning.snow_override,
            "frost_override": studio.tuning.frost_override,
            "wetness_override": studio.tuning.wetness_override,
            "autumn_shift": studio.tuning.autumn_shift,
            "shader_preset": format!("{:?}", studio.active_preset),
        },
        "painted_instances": painted.iter().map(|p| serde_json::json!({
            "mod_id": p.mod_id,
            "asset_path": p.spec.asset_path,
            "lod1_asset": p.spec.lod1_asset,
            "lod2_asset": p.spec.lod2_asset,
            "position": p.spec.position,
            "yaw_rad": p.spec.yaw_rad,
            "pitch_rad": p.spec.pitch_rad,
            "roll_rad": p.spec.roll_rad,
            "scale": p.spec.scale,
            "base_height": p.spec.base_height,
        })).collect::<Vec<_>>(),
        "scatter_zones": zones.iter().map(|z| serde_json::json!({
            "mod_id": z.mod_id,
            "name": z.spec.name,
            "exclude": z.spec.exclude,
            "density_per_cell": z.spec.density_per_cell,
            "min_spacing": z.spec.min_spacing,
            "seed": z.spec.seed,
            "variants": z.spec.variants,
        })).collect::<Vec<_>>(),
    });
    let text = serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?;
    std::fs::write(path, text).map_err(|e| e.to_string())?;
    Ok(painted.len() + zones.len())
}

fn export_forge_project_json(
    path: &Path,
    studio: &FoliageStudioState,
    foliage: &FoliageBridge,
) -> Result<usize, String> {
    let climate = foliage.climate_state();
    let painted = foliage.painted_instances();
    let objects: Vec<serde_json::Value> = painted
        .iter()
        .enumerate()
        .map(|(i, p)| {
            serde_json::json!({
                "id": i + 1,
                "kind": "foliage_mesh",
                "mod_id": p.mod_id,
                "asset": p.spec.asset_path,
                "lod1": p.spec.lod1_asset,
                "lod2": p.spec.lod2_asset,
                "position": p.spec.position,
                "rotation_rad": [p.spec.pitch_rad, p.spec.roll_rad, p.spec.yaw_rad],
                "scale": p.spec.scale,
                "base_height": p.spec.base_height,
            })
        })
        .collect();
    let project = serde_json::json!({
        "forge_studio_version": 1,
        "name": "FoliageStudioExport",
        "area": climate.worldspace_name,
        "foliage_preset": format!("{:?}", studio.active_preset),
        "objects": objects,
    });
    let text = serde_json::to_string_pretty(&project).map_err(|e| e.to_string())?;
    std::fs::write(path, text).map_err(|e| e.to_string())?;
    Ok(painted.len())
}
