// SPDX-License-Identifier: MIT OR Apache-2.0
//! Generic cross-game foliage replacement, procedural scatter, live painting,
//! shader-graph FX, and climate-query host types for Code Mods API 0.4 (`world.foliage`).
//!
//! Zero game-specific identifiers live here: mods discover active `TREE`,
//! `GRAS`, and `FLOR`/`STAT` records from the loaded ESM/ESP order and register
//! priority-ordered replacement, scatter-zone, painted-instance, and live tuning
//! rules whose assets resolve inside each mod's sandboxed `assets/` directory.

use crate::modifiers::OwnerScope;
use crate::owned_handles::{HandleToken, OwnedResource};

/// Maximum replacement/scatter/painted handles one mod may hold simultaneously.
pub const MAX_FOLIAGE_OVERRIDES_PER_MOD: usize = 8192;
/// Maximum mesh variants in a single replacement or scatter rule.
pub const MAX_FOLIAGE_VARIANTS: usize = 16;
/// Maximum procedural scatter instances per exterior cell in one zone.
pub const MAX_SCATTER_DENSITY_PER_CELL: u32 = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FoliageKind {
    Tree,
    Grass,
    Flora,
    StaticFoliage,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ImpostorMode {
    #[default]
    Billboard,
    Ring,
    OctahedralHemi,
    OctahedralSphere,
}

impl ImpostorMode {
    pub fn as_shader_id(self) -> f32 {
        match self {
            Self::Billboard => 0.0,
            Self::Ring => 1.0,
            Self::OctahedralHemi => 2.0,
            Self::OctahedralSphere => 3.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ShaderPreset {
    #[default]
    Standard,
    Realism,
    Anime,
    Sakura,
    Woodcut,
    Aurora,
    Ember,
    Copper,
    Porcelain,
    Gale,
}

impl ShaderPreset {
    /// Canonical default shader-effect parameters for built-in foliage shader presets.
    pub fn defaults(self) -> ShaderEffectSpec {
        match self {
            Self::Standard => ShaderEffectSpec {
                preset: self,
                saturation: 1.0,
                contrast: 1.0,
                brightness: 1.0,
                subsurface_backlight: 0.25,
                rim_light: 0.0,
                canopy_ao: 0.15,
                bark_moss: 0.0,
                snow_cover: 0.0,
                frost_amount: 0.0,
                wetness: 0.0,
                roughness_bias: 0.0,
                cel_bands: 0.0,
                unlit: false,
                emissive: [0.0, 0.0, 0.0],
            },
            Self::Realism => ShaderEffectSpec {
                preset: self,
                saturation: 0.94,
                contrast: 1.05,
                brightness: 1.06,
                subsurface_backlight: 0.45,
                rim_light: 0.08,
                canopy_ao: 0.28,
                bark_moss: 0.18,
                snow_cover: 0.0,
                frost_amount: 0.0,
                wetness: 0.0,
                roughness_bias: 0.0,
                cel_bands: 0.0,
                unlit: false,
                emissive: [0.0, 0.0, 0.0],
            },
            Self::Anime => ShaderEffectSpec {
                preset: self,
                saturation: 1.28,
                contrast: 1.12,
                brightness: 1.18,
                subsurface_backlight: 0.6,
                rim_light: 0.55,
                canopy_ao: 0.2,
                bark_moss: 0.0,
                snow_cover: 0.0,
                frost_amount: 0.0,
                wetness: 0.0,
                roughness_bias: 0.1,
                cel_bands: 3.0,
                unlit: true,
                emissive: [0.0, 0.0, 0.0],
            },
            Self::Sakura => ShaderEffectSpec {
                preset: self,
                saturation: 1.18,
                contrast: 1.04,
                brightness: 1.24,
                subsurface_backlight: 0.75,
                rim_light: 0.45,
                canopy_ao: 0.12,
                bark_moss: 0.0,
                snow_cover: 0.0,
                frost_amount: 0.0,
                wetness: 0.0,
                roughness_bias: 0.05,
                cel_bands: 4.0,
                unlit: true,
                emissive: [0.06, 0.02, 0.04],
            },
            Self::Woodcut => ShaderEffectSpec {
                preset: self,
                saturation: 0.35,
                contrast: 1.45,
                brightness: 1.08,
                subsurface_backlight: 0.0,
                rim_light: 0.35,
                canopy_ao: 0.4,
                bark_moss: 0.0,
                snow_cover: 0.0,
                frost_amount: 0.0,
                wetness: 0.0,
                roughness_bias: 0.2,
                cel_bands: 2.0,
                unlit: false,
                emissive: [0.0, 0.0, 0.0],
            },
            Self::Aurora => ShaderEffectSpec {
                preset: self,
                saturation: 1.35,
                contrast: 1.15,
                brightness: 0.95,
                subsurface_backlight: 0.65,
                rim_light: 0.85,
                canopy_ao: 0.18,
                bark_moss: 0.0,
                snow_cover: 0.35,
                frost_amount: 0.55,
                wetness: 0.15,
                roughness_bias: -0.15,
                cel_bands: 0.0,
                unlit: false,
                emissive: [0.04, 0.16, 0.14],
            },
            Self::Ember => ShaderEffectSpec {
                preset: self,
                saturation: 1.4,
                contrast: 1.25,
                brightness: 1.1,
                subsurface_backlight: 0.8,
                rim_light: 0.9,
                canopy_ao: 0.35,
                bark_moss: 0.0,
                snow_cover: 0.0,
                frost_amount: 0.0,
                wetness: 0.0,
                roughness_bias: 0.0,
                cel_bands: 0.0,
                unlit: true,
                emissive: [0.22, 0.06, 0.01],
            },
            Self::Copper => ShaderEffectSpec {
                preset: self,
                saturation: 0.88,
                contrast: 1.18,
                brightness: 1.02,
                subsurface_backlight: 0.15,
                rim_light: 0.65,
                canopy_ao: 0.3,
                bark_moss: 0.45,
                snow_cover: 0.0,
                frost_amount: 0.0,
                wetness: 0.35,
                roughness_bias: -0.35,
                cel_bands: 0.0,
                unlit: false,
                emissive: [0.0, 0.02, 0.015],
            },
            Self::Porcelain => ShaderEffectSpec {
                preset: self,
                saturation: 0.85,
                contrast: 1.22,
                brightness: 1.2,
                subsurface_backlight: 0.25,
                rim_light: 0.75,
                canopy_ao: 0.2,
                bark_moss: 0.0,
                snow_cover: 0.25,
                frost_amount: 0.3,
                wetness: 0.55,
                roughness_bias: -0.45,
                cel_bands: 4.0,
                unlit: false,
                emissive: [0.01, 0.02, 0.05],
            },
            Self::Gale => ShaderEffectSpec {
                preset: self,
                saturation: 0.82,
                contrast: 1.2,
                brightness: 0.96,
                subsurface_backlight: 0.3,
                rim_light: 0.5,
                canopy_ao: 0.32,
                bark_moss: 0.22,
                snow_cover: 0.0,
                frost_amount: 0.12,
                wetness: 0.45,
                roughness_bias: -0.2,
                cel_bands: 0.0,
                unlit: false,
                emissive: [0.0, 0.0, 0.0],
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindProfileSpec {
    pub sway: f32,
    pub rock_speed: f32,
    pub rustle_speed: f32,
    pub gust_strength: f32,
    pub bend_stiffness: f32,
}

impl Default for WindProfileSpec {
    fn default() -> Self {
        Self {
            sway: 1.0,
            rock_speed: 1.0,
            rustle_speed: 1.0,
            gust_strength: 0.35,
            bend_stiffness: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VariationProfileSpec {
    pub scale_min: f32,
    pub scale_max: f32,
    pub tilt_max_deg: f32,
    pub random_yaw: bool,
    pub hue_jitter: f32,
    pub value_jitter: f32,
}

impl Default for VariationProfileSpec {
    fn default() -> Self {
        Self {
            scale_min: 1.0,
            scale_max: 1.0,
            tilt_max_deg: 0.0,
            random_yaw: false,
            hue_jitter: 0.0,
            value_jitter: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShaderEffectSpec {
    pub preset: ShaderPreset,
    pub saturation: f32,
    pub contrast: f32,
    pub brightness: f32,
    pub subsurface_backlight: f32,
    pub rim_light: f32,
    pub canopy_ao: f32,
    pub bark_moss: f32,
    pub snow_cover: f32,
    pub frost_amount: f32,
    pub wetness: f32,
    pub roughness_bias: f32,
    pub cel_bands: f32,
    pub unlit: bool,
    pub emissive: [f32; 3],
}

impl Default for ShaderEffectSpec {
    fn default() -> Self {
        ShaderPreset::Standard.defaults()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImpostorSettingsSpec {
    pub mode: ImpostorMode,
    pub grid: u32,
    pub parallax: f32,
    pub cutoff: f32,
    pub softness: f32,
    pub backlight: f32,
    pub brightness: f32,
    pub saturation: f32,
}

impl Default for ImpostorSettingsSpec {
    fn default() -> Self {
        Self {
            mode: ImpostorMode::Billboard,
            grid: 1,
            parallax: 0.0,
            cutoff: 0.39,
            softness: 0.22,
            backlight: 0.15,
            brightness: 1.0,
            saturation: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SiteProfileSpec {
    pub root_depth_sink: f32,
    pub slope_align: f32,
    pub collider_radius_scale: f32,
}

impl Default for SiteProfileSpec {
    fn default() -> Self {
        Self {
            root_depth_sink: 0.0,
            slope_align: 0.0,
            collider_radius_scale: 0.0,
        }
    }
}

/// Summary of a loaded ESM foliage record returned by `list_trees` / `list_grass` / `list_flora`.
#[derive(Clone, Debug, PartialEq)]
pub struct FoliageRecordInfo {
    pub form_id: u32,
    pub kind: FoliageKind,
    pub editor_id: String,
    pub model_path: String,
    pub is_speedtree: bool,
    pub billboard_width: f32,
    pub billboard_height: f32,
}

/// Generic matcher for choosing which loaded ESM foliage records a rule applies to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FoliageTarget {
    FormId(u32),
    EditorId(String),
    EditorIdPrefix(String),
    ModelPathContains(String),
    All,
}

impl FoliageTarget {
    pub fn specificity(&self) -> u8 {
        match self {
            Self::FormId(_) => 4,
            Self::EditorId(_) => 3,
            Self::EditorIdPrefix(_) => 2,
            Self::ModelPathContains(_) => 1,
            Self::All => 0,
        }
    }

    pub fn matches(&self, form_id: u32, editor_id: &str, model_path: &str) -> bool {
        match self {
            Self::FormId(fid) => *fid == form_id,
            Self::EditorId(edid) => !edid.is_empty() && editor_id.eq_ignore_ascii_case(edid),
            Self::EditorIdPrefix(prefix) => {
                !prefix.is_empty()
                    && editor_id.len() >= prefix.len()
                    && editor_id[..prefix.len()].eq_ignore_ascii_case(prefix)
            }
            Self::ModelPathContains(sub) => {
                if sub.is_empty() {
                    return false;
                }
                let norm_model = model_path.replace('\\', "/").to_ascii_lowercase();
                let norm_sub = sub.replace('\\', "/").to_ascii_lowercase();
                norm_model.contains(&norm_sub)
            }
            Self::All => true,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum AreaBoundsSpec {
    Circle { center_x: f32, center_y: f32, radius: f32 },
    Region { name: String },
}

impl AreaBoundsSpec {
    pub fn contains(&self, x: f32, y: f32, region_name: &str) -> bool {
        match self {
            Self::Circle { center_x, center_y, radius } => {
                let dx = x - *center_x;
                let dy = y - *center_y;
                dx * dx + dy * dy <= (*radius).max(0.0) * (*radius).max(0.0)
            }
            Self::Region { name } => !name.is_empty() && region_name.eq_ignore_ascii_case(name),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct InstanceOverrideSpec {
    pub worldspace_id: u32,
    pub ref_id: u32,
    pub hidden: bool,
    pub position_override: Option<[f32; 3]>,
    pub rotation_override: Option<[f32; 3]>, // [yaw_rad, pitch_rad, roll_rad]
    pub scale_override: Option<f32>,
    pub replacement: Option<TreeReplacementSpec>,
    pub replacement_mod_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TreeReplacementSpec {
    pub variants: Vec<String>,
    pub lod1_variants: Vec<String>,
    pub lod1_distance: f32,
    pub lod2_variants: Vec<String>,
    pub lod2_distance: f32,
    pub scale: f32,
    pub z_offset: f32,
    pub fit_to_vanilla_height: bool,
    pub wind_sway: f32,
    pub wind: Option<WindProfileSpec>,
    pub variation: Option<VariationProfileSpec>,
    pub shader: Option<ShaderEffectSpec>,
    pub site: Option<SiteProfileSpec>,
    pub alpha_cutoff: f32,
    pub billboard_texture: Option<String>,
    pub billboard_size: Option<(f32, f32)>,
    pub impostor: Option<ImpostorSettingsSpec>,
    pub area: Option<AreaBoundsSpec>,
    pub priority: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TreeLodReplacementSpec {
    pub billboard_texture: String,
    pub billboard_size: Option<(f32, f32)>,
    pub impostor: Option<ImpostorSettingsSpec>,
    pub shader: Option<ShaderEffectSpec>,
    pub alpha_cutoff: f32,
    pub priority: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GrassReplacementSpec {
    pub mesh_asset: String,
    pub scale: f32,
    pub z_offset: f32,
    pub fit_to_vanilla_height: bool,
    pub sway_scale: f32,
    pub alpha_cutoff: f32,
    pub density_mult: f32,
    pub area: Option<AreaBoundsSpec>,
    pub priority: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FloraReplacementSpec {
    pub variants: Vec<String>,
    pub scale: f32,
    pub z_offset: f32,
    pub fit_to_vanilla_height: bool,
    pub wind_sway: f32,
    pub wind: Option<WindProfileSpec>,
    pub variation: Option<VariationProfileSpec>,
    pub shader: Option<ShaderEffectSpec>,
    pub site: Option<SiteProfileSpec>,
    pub alpha_cutoff: f32,
    pub area: Option<AreaBoundsSpec>,
    pub priority: i32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ZoneShapeSpec {
    WorldWide,
    Circle { cx: f32, cy: f32, radius: f32 },
    Rect { min_x: f32, min_y: f32, max_x: f32, max_y: f32 },
}

impl ZoneShapeSpec {
    pub fn contains_xy(self, x: f32, y: f32) -> bool {
        match self {
            Self::WorldWide => true,
            Self::Circle { cx, cy, radius } => {
                let r = radius.max(0.0);
                let dx = x - cx;
                let dy = y - cy;
                dx * dx + dy * dy <= r * r
            }
            Self::Rect { min_x, min_y, max_x, max_y } => {
                x >= min_x && x <= max_x && y >= min_y && y <= max_y
            }
        }
    }

    pub fn intersects_cell(self, cell_x: i32, cell_y: i32, cell_size: f32) -> bool {
        let min_x = cell_x as f32 * cell_size;
        let max_x = min_x + cell_size;
        let min_y = cell_y as f32 * cell_size;
        let max_y = min_y + cell_size;
        match self {
            Self::WorldWide => true,
            Self::Circle { cx, cy, radius } => {
                let r = radius.max(0.0);
                let nx = cx.clamp(min_x, max_x);
                let ny = cy.clamp(min_y, max_y);
                let dx = cx - nx;
                let dy = cy - ny;
                dx * dx + dy * dy <= r * r
            }
            Self::Rect {
                min_x: rmin_x,
                min_y: rmin_y,
                max_x: rmax_x,
                max_y: rmax_y,
            } => !(rmax_x < min_x || rmin_x > max_x || rmax_y < min_y || rmin_y > max_y),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScatterZoneSpec {
    pub name: String,
    pub kind: FoliageKind,
    pub worldspace: Option<String>,
    pub shape: ZoneShapeSpec,
    pub exclude: bool,
    pub elevation_min: f32,
    pub elevation_max: f32,
    pub slope_min_deg: f32,
    pub slope_max_deg: f32,
    pub density_per_cell: u32,
    pub min_spacing: f32,
    pub seed: u32,
    pub variants: Vec<String>,
    pub lod1_variants: Vec<String>,
    pub lod1_distance: f32,
    pub lod2_variants: Vec<String>,
    pub lod2_distance: f32,
    pub base_height: f32,
    pub scale: f32,
    pub z_offset: f32,
    pub wind: Option<WindProfileSpec>,
    pub variation: Option<VariationProfileSpec>,
    pub shader: Option<ShaderEffectSpec>,
    pub site: Option<SiteProfileSpec>,
    pub alpha_cutoff: f32,
    pub priority: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PaintedInstanceSpec {
    pub asset_path: String,
    pub lod1_asset: Option<String>,
    pub lod2_asset: Option<String>,
    pub kind: FoliageKind,
    pub worldspace: Option<String>,
    pub position: [f32; 3],
    pub yaw_rad: f32,
    pub pitch_rad: f32,
    pub roll_rad: f32,
    pub scale: f32,
    pub base_height: f32,
    pub wind: Option<WindProfileSpec>,
    pub shader: Option<ShaderEffectSpec>,
    pub alpha_cutoff: f32,
    pub visible: bool,
    pub group_id: Option<String>,
    pub label: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WindZoneKind {
    #[default]
    Directional,
    Spherical,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WindZoneSpec {
    pub name: String,
    pub kind: WindZoneKind,
    pub position: [f32; 3],
    pub radius: f32,
    pub direction_deg: f32,
    pub strength: f32,
    pub turbulence: f32,
    pub enabled: bool,
}

impl Default for WindZoneSpec {
    fn default() -> Self {
        Self {
            name: "Wind Zone".to_string(),
            kind: WindZoneKind::Directional,
            position: [0.0, 0.0, 0.0],
            radius: 2048.0,
            direction_deg: 0.0,
            strength: 1.0,
            turbulence: 0.35,
            enabled: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FoliageTuningSpec {
    pub wind_strength_mult: f32,
    pub wind_speed_mult: f32,
    pub gust_mult: f32,
    pub lod_distance_mult: f32,
    pub grass_height_mult: f32,
    pub snow_override: f32,
    pub frost_override: f32,
    pub wetness_override: f32,
    pub autumn_shift: f32,
    pub shader_override: Option<ShaderEffectSpec>,
}

impl Default for FoliageTuningSpec {
    fn default() -> Self {
        Self {
            wind_strength_mult: 1.0,
            wind_speed_mult: 1.0,
            gust_mult: 1.0,
            lod_distance_mult: 1.0,
            grass_height_mult: 1.0,
            snow_override: 0.0,
            frost_override: 0.0,
            wetness_override: 0.0,
            autumn_shift: 0.0,
            shader_override: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FoliageClimateState {
    pub worldspace_id: u32,
    pub worldspace_name: String,
    pub region_id: Option<u32>,
    pub region_name: String,
    pub weather_id: Option<u32>,
    pub weather_name: String,
    pub wind_direction: [f32; 2],
    pub wind_speed: f32,
    pub precipitation: f32,
    pub is_snowing: bool,
    pub is_raining: bool,
    pub player_pos: [f32; 3],
    pub game_hour: f32,
    pub game_day: u32,
    pub game_month: u32,
    pub game_year: u32,
    pub day_of_year: f32,
}

/// Commands dispatched from `fnv-codemod` to the engine's `FoliageHost`.
#[derive(Clone, Debug, PartialEq)]
pub enum FoliageCommand {
    ReplaceTree {
        owner: OwnerScope,
        token: HandleToken,
        target: FoliageTarget,
        spec: TreeReplacementSpec,
    },
    ReplaceTreeLod {
        owner: OwnerScope,
        token: HandleToken,
        target: FoliageTarget,
        spec: TreeLodReplacementSpec,
    },
    ReplaceGrass {
        owner: OwnerScope,
        token: HandleToken,
        target: FoliageTarget,
        spec: GrassReplacementSpec,
    },
    ReplaceFlora {
        owner: OwnerScope,
        token: HandleToken,
        target: FoliageTarget,
        spec: FloraReplacementSpec,
    },
    AddScatterZone {
        owner: OwnerScope,
        token: HandleToken,
        spec: ScatterZoneSpec,
    },
    PaintInstance {
        owner: OwnerScope,
        token: HandleToken,
        spec: PaintedInstanceSpec,
    },
    ErasePaintedInRadius {
        owner: OwnerScope,
        center: [f32; 3],
        radius: f32,
    },
    SetGlobalTuning {
        owner: OwnerScope,
        tuning: FoliageTuningSpec,
    },
    Release {
        owner: OwnerScope,
        token: HandleToken,
    },
    ReleaseHandles {
        owner: OwnerScope,
        released: Vec<(HandleToken, OwnedResource)>,
    },
    ClearOwner {
        owner: OwnerScope,
    },
    RetireOwner {
        owner: OwnerScope,
    },
}

/// Engine-side bridge backing `nvforever:api/world-foliage@0.4.0`.
pub trait FoliageHost: Send + Sync {
    fn list_trees(&self) -> Vec<FoliageRecordInfo>;
    fn list_grass(&self) -> Vec<FoliageRecordInfo>;
    fn list_flora(&self) -> Vec<FoliageRecordInfo>;
    fn get_climate_state(&self) -> FoliageClimateState {
        FoliageClimateState::default()
    }
    fn erase_painted_in_radius(&self, _owner: &OwnerScope, _center: [f32; 3], _radius: f32) -> u32 {
        0
    }
    fn execute(&self, command: FoliageCommand) -> Result<(), String>;
}

/// Default no-op implementation used when no renderer bridge is attached (e.g. unit tests).
pub struct NullFoliageHost;

impl FoliageHost for NullFoliageHost {
    fn list_trees(&self) -> Vec<FoliageRecordInfo> {
        Vec::new()
    }

    fn list_grass(&self) -> Vec<FoliageRecordInfo> {
        Vec::new()
    }

    fn list_flora(&self) -> Vec<FoliageRecordInfo> {
        Vec::new()
    }

    fn execute(&self, _command: FoliageCommand) -> Result<(), String> {
        Ok(())
    }
}

/// Validate a sandboxed mod-relative asset path (no traversal, drive letter, or bad extension).
pub fn validate_asset_path(path: &str, allowed_exts: &[&str]) -> Result<String, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("asset path must not be empty".into());
    }
    if trimmed.len() > 260 {
        return Err("asset path exceeds 260 characters".into());
    }
    let norm = trimmed.replace('\\', "/");
    if norm.starts_with('/') || norm.contains(':') || norm.contains('\0') {
        return Err(format!("asset path `{trimmed}` must be relative to the mod's assets directory"));
    }
    for seg in norm.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(format!("asset path `{trimmed}` contains invalid segment `{seg}`"));
        }
    }
    let lower = norm.to_ascii_lowercase();
    if !allowed_exts.iter().any(|ext| lower.ends_with(ext)) {
        return Err(format!(
            "asset path `{trimmed}` must use one of {:?}",
            allowed_exts
        ));
    }
    Ok(norm)
}

pub fn validate_target(target: &FoliageTarget) -> Result<(), String> {
    match target {
        FoliageTarget::FormId(0) => Err("form-id target must be non-zero".into()),
        FoliageTarget::EditorId(s)
        | FoliageTarget::EditorIdPrefix(s)
        | FoliageTarget::ModelPathContains(s)
            if s.trim().is_empty() =>
        {
            Err("string foliage target must not be empty".into())
        }
        _ => Ok(()),
    }
}

pub fn validate_finite_range(name: &str, value: f32, min: f32, max: f32) -> Result<f32, String> {
    if !value.is_finite() || value < min || value > max {
        return Err(format!("{name} must be finite within [{min}, {max}], got {value}"));
    }
    Ok(value)
}

pub fn validate_wind(w: WindProfileSpec) -> Result<WindProfileSpec, String> {
    Ok(WindProfileSpec {
        sway: validate_finite_range("wind.sway", w.sway, 0.0, 5.0)?,
        rock_speed: validate_finite_range("wind.rock_speed", w.rock_speed, 0.0, 6.0)?,
        rustle_speed: validate_finite_range("wind.rustle_speed", w.rustle_speed, 0.0, 6.0)?,
        gust_strength: validate_finite_range("wind.gust_strength", w.gust_strength, 0.0, 4.0)?,
        bend_stiffness: validate_finite_range("wind.bend_stiffness", w.bend_stiffness, 0.1, 4.0)?,
    })
}

pub fn validate_variation(v: VariationProfileSpec) -> Result<VariationProfileSpec, String> {
    let scale_min = validate_finite_range("variation.scale_min", v.scale_min, 0.1, 5.0)?;
    let scale_max = validate_finite_range("variation.scale_max", v.scale_max, scale_min, 5.0)?;
    Ok(VariationProfileSpec {
        scale_min,
        scale_max,
        tilt_max_deg: validate_finite_range("variation.tilt_max_deg", v.tilt_max_deg, 0.0, 30.0)?,
        random_yaw: v.random_yaw,
        hue_jitter: validate_finite_range("variation.hue_jitter", v.hue_jitter, 0.0, 0.5)?,
        value_jitter: validate_finite_range("variation.value_jitter", v.value_jitter, 0.0, 0.5)?,
    })
}

pub fn validate_shader(s: ShaderEffectSpec) -> Result<ShaderEffectSpec, String> {
    Ok(ShaderEffectSpec {
        preset: s.preset,
        saturation: validate_finite_range("shader.saturation", s.saturation, 0.0, 3.0)?,
        contrast: validate_finite_range("shader.contrast", s.contrast, 0.2, 3.0)?,
        brightness: validate_finite_range("shader.brightness", s.brightness, 0.1, 3.0)?,
        subsurface_backlight: validate_finite_range("shader.subsurface_backlight", s.subsurface_backlight, 0.0, 3.0)?,
        rim_light: validate_finite_range("shader.rim_light", s.rim_light, 0.0, 3.0)?,
        canopy_ao: validate_finite_range("shader.canopy_ao", s.canopy_ao, 0.0, 1.0)?,
        bark_moss: validate_finite_range("shader.bark_moss", s.bark_moss, 0.0, 1.0)?,
        snow_cover: validate_finite_range("shader.snow_cover", s.snow_cover, 0.0, 1.0)?,
        frost_amount: validate_finite_range("shader.frost_amount", s.frost_amount, 0.0, 1.0)?,
        wetness: validate_finite_range("shader.wetness", s.wetness, 0.0, 1.0)?,
        roughness_bias: validate_finite_range("shader.roughness_bias", s.roughness_bias, -0.9, 0.9)?,
        cel_bands: validate_finite_range("shader.cel_bands", s.cel_bands, 0.0, 12.0)?,
        unlit: s.unlit,
        emissive: [
            validate_finite_range("shader.emissive.r", s.emissive[0], 0.0, 4.0)?,
            validate_finite_range("shader.emissive.g", s.emissive[1], 0.0, 4.0)?,
            validate_finite_range("shader.emissive.b", s.emissive[2], 0.0, 4.0)?,
        ],
    })
}

pub fn validate_impostor(i: ImpostorSettingsSpec) -> Result<ImpostorSettingsSpec, String> {
    if i.grid == 0 || i.grid > 16 {
        return Err(format!("impostor.grid must be in [1, 16], got {}", i.grid));
    }
    Ok(ImpostorSettingsSpec {
        mode: i.mode,
        grid: i.grid,
        parallax: validate_finite_range("impostor.parallax", i.parallax, 0.0, 3.0)?,
        cutoff: validate_finite_range("impostor.cutoff", i.cutoff, 0.01, 0.99)?,
        softness: validate_finite_range("impostor.softness", i.softness, 0.0, 1.0)?,
        backlight: validate_finite_range("impostor.backlight", i.backlight, 0.0, 2.0)?,
        brightness: validate_finite_range("impostor.brightness", i.brightness, 0.1, 3.0)?,
        saturation: validate_finite_range("impostor.saturation", i.saturation, 0.0, 3.0)?,
    })
}

pub fn validate_site(s: SiteProfileSpec) -> Result<SiteProfileSpec, String> {
    Ok(SiteProfileSpec {
        root_depth_sink: validate_finite_range("site.root_depth_sink", s.root_depth_sink, -256.0, 256.0)?,
        slope_align: validate_finite_range("site.slope_align", s.slope_align, 0.0, 1.0)?,
        collider_radius_scale: validate_finite_range("site.collider_radius_scale", s.collider_radius_scale, 0.0, 4.0)?,
    })
}

pub fn validate_mesh_variants(label: &str, list: &[String], required: bool) -> Result<Vec<String>, String> {
    if required && list.is_empty() {
        return Err(format!("{label} must contain at least one mesh variant"));
    }
    if list.len() > MAX_FOLIAGE_VARIANTS {
        return Err(format!("{label} exceeds {MAX_FOLIAGE_VARIANTS} variants"));
    }
    list.iter()
        .map(|p| validate_asset_path(p, &[".glb", ".gltf"]))
        .collect()
}

pub fn validate_billboard_size(size: Option<(f32, f32)>) -> Result<Option<(f32, f32)>, String> {
    match size {
        None => Ok(None),
        Some((w, h)) => Ok(Some((
            validate_finite_range("billboard_width", w, 1.0, 16384.0)?,
            validate_finite_range("billboard_height", h, 1.0, 16384.0)?,
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_matching_is_case_insensitive_and_slash_agnostic() {
        let by_id = FoliageTarget::FormId(0x00AA_0001);
        assert!(by_id.matches(0x00AA_0001, "SampleTreeA", "trees/sample.spt"));
        assert!(!by_id.matches(0x00AA_0002, "SampleTreeA", "trees/sample.spt"));

        let by_edid = FoliageTarget::EditorId("sampletreea".into());
        assert!(by_edid.matches(1, "SampleTreeA", ""));
        assert!(!by_edid.matches(1, "SampleTreeB", ""));

        let by_prefix = FoliageTarget::EditorIdPrefix("sampletree".into());
        assert!(by_prefix.matches(1, "SampleTree01", ""));
        assert!(!by_prefix.matches(1, "OtherTree01", ""));

        let by_path = FoliageTarget::ModelPathContains("trees/pine".into());
        assert!(by_path.matches(1, "", r"Trees\PineForest01.spt"));
        assert!(!by_path.matches(1, "", r"Trees\Oak01.spt"));
    }

    #[test]
    fn asset_path_rejects_traversal_and_invalid_extensions() {
        assert!(validate_asset_path("assets/trees/oak_01.glb", &[".glb", ".gltf"]).is_ok());
        assert!(validate_asset_path("../outside.glb", &[".glb"]).is_err());
        assert!(validate_asset_path("C:/abs.glb", &[".glb"]).is_err());
        assert!(validate_asset_path("/root.glb", &[".glb"]).is_err());
        assert!(validate_asset_path("assets/trees/oak.exe", &[".glb", ".gltf"]).is_err());
    }

    #[test]
    fn specificity_orders_exact_above_prefix_substring_and_all() {
        assert!(FoliageTarget::FormId(1).specificity() > FoliageTarget::EditorId("a".into()).specificity());
        assert!(FoliageTarget::EditorId("a".into()).specificity() > FoliageTarget::EditorIdPrefix("a".into()).specificity());
        assert!(FoliageTarget::EditorIdPrefix("a".into()).specificity() > FoliageTarget::ModelPathContains("a".into()).specificity());
        assert!(FoliageTarget::ModelPathContains("a".into()).specificity() > FoliageTarget::All.specificity());
    }

    #[test]
    fn zone_shape_cell_intersection_works() {
        let z = ZoneShapeSpec::Circle { cx: 2048.0, cy: 2048.0, radius: 500.0 };
        assert!(z.intersects_cell(0, 0, 4096.0));
        assert!(!z.intersects_cell(2, 2, 4096.0));
    }

    #[test]
    fn area_bounds_circle_and_region_matching() {
        let circle = AreaBoundsSpec::Circle {
            center_x: 100.0,
            center_y: -200.0,
            radius: 50.0,
        };
        assert!(circle.contains(100.0, -200.0, ""));
        assert!(circle.contains(150.0, -200.0, ""));
        assert!(!circle.contains(151.0, -200.0, ""));

        let region = AreaBoundsSpec::Region {
            name: "SampleRegionA".into(),
        };
        assert!(region.contains(0.0, 0.0, "sampleregiona"));
        assert!(!region.contains(0.0, 0.0, "SampleRegionB"));
        assert!(!region.contains(0.0, 0.0, ""));
    }
}
