// SPDX-License-Identifier: MIT OR Apache-2.0
//! Bevy resource & `FoliageHost` bridge for Code Mods API 0.4 (`world.foliage`).
//!
//! Stores ESM foliage catalog records, prioritized replacement rules, procedural
//! scatter zones, live painted instances, real-time shader/wind/season tuning,
//! and live climate/weather state. Atomic fast-path flags keep vanilla overhead
//! at zero when no foliage mod or studio edits are active.

use bevy::prelude::Resource;
pub use fnv_codemod::foliage::{AreaBoundsSpec, InstanceOverrideSpec, WindZoneKind, WindZoneSpec};
use fnv_codemod::foliage::{
    FloraReplacementSpec, FoliageClimateState, FoliageCommand, FoliageHost, FoliageKind,
    FoliageRecordInfo, FoliageTarget, FoliageTuningSpec, GrassReplacementSpec,
    ImpostorSettingsSpec, PaintedInstanceSpec, ScatterZoneSpec, ShaderEffectSpec,
    TreeLodReplacementSpec, TreeReplacementSpec,
};
use fnv_codemod::modifiers::{InstanceGeneration, OwnerScope, SessionEpoch, TierKind};
use fnv_codemod::owned_handles::HandleToken;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

#[derive(Clone, Debug)]
struct RuleEntry<T> {
    owner: OwnerScope,
    target: FoliageTarget,
    spec: T,
    write_order: u64,
}

#[derive(Clone, Debug)]
pub struct ScatterZoneEntry {
    pub handle: u64,
    pub mod_id: String,
    pub spec: ScatterZoneSpec,
}

#[derive(Clone, Debug)]
pub struct PaintedInstanceEntry {
    pub handle: u64,
    pub mod_id: String,
    pub spec: PaintedInstanceSpec,
}

#[derive(Clone, Debug)]
pub struct WindZoneEntry {
    pub handle: u64,
    pub spec: WindZoneSpec,
}

#[inline]
fn is_grass_exclusion_zone(spec: &ScatterZoneSpec) -> bool {
    spec.exclude && matches!(spec.kind, FoliageKind::Grass)
}

#[derive(Clone, Debug)]
pub struct ResolvedTreeOverride {
    pub mod_id: String,
    pub spec: TreeReplacementSpec,
}

#[derive(Clone, Debug)]
pub struct ResolvedTreeLodOverride {
    pub mod_id: String,
    pub billboard_texture: String,
    pub billboard_size: Option<(f32, f32)>,
    pub impostor: Option<ImpostorSettingsSpec>,
    pub shader: Option<ShaderEffectSpec>,
    pub alpha_cutoff: f32,
}

#[derive(Clone, Debug)]
pub struct ResolvedGrassOverride {
    pub mod_id: String,
    pub spec: GrassReplacementSpec,
}

#[derive(Clone, Debug)]
pub struct ResolvedFloraOverride {
    pub mod_id: String,
    pub spec: FloraReplacementSpec,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StudioRuleSummary {
    pub handle: u64,
    pub kind: FoliageKind,
    pub target_desc: String,
    pub asset_path: String,
    pub area: Option<AreaBoundsSpec>,
    pub priority: i32,
}

#[derive(Default)]
struct FoliageBridgeState {
    trees_catalog: Vec<FoliageRecordInfo>,
    grass_catalog: Vec<FoliageRecordInfo>,
    flora_catalog: Vec<FoliageRecordInfo>,
    tree_rules: BTreeMap<HandleToken, RuleEntry<TreeReplacementSpec>>,
    tree_lod_rules: BTreeMap<HandleToken, RuleEntry<TreeLodReplacementSpec>>,
    grass_rules: BTreeMap<HandleToken, RuleEntry<GrassReplacementSpec>>,
    flora_rules: BTreeMap<HandleToken, RuleEntry<FloraReplacementSpec>>,
    scatter_zones: BTreeMap<u64, ScatterZoneEntry>,
    painted_instances: BTreeMap<u64, PaintedInstanceEntry>,
    wind_zones: BTreeMap<u64, WindZoneEntry>,
    instance_overrides: BTreeMap<(u32, u32), InstanceOverrideSpec>,
    tuning: FoliageTuningSpec,
    climate: FoliageClimateState,
    next_write_order: u64,
    next_studio_handle: u64,
}

impl FoliageBridgeState {
    fn alloc_studio_handle(&mut self) -> u64 {
        // High-bit range keeps Foliage Studio handles disjoint from Wasm HandleTokens.
        self.next_studio_handle = self.next_studio_handle.wrapping_add(1).max(1);
        0x8000_0000_0000_0000 | self.next_studio_handle
    }
}

/// Thread-safe bridge shared between the Wasm host runtime, Foliage Studio UI,
/// and the Bevy renderer.
#[derive(Resource, Clone)]
pub struct FoliageBridge {
    state: Arc<RwLock<FoliageBridgeState>>,
    has_trees: Arc<AtomicBool>,
    has_tree_lod: Arc<AtomicBool>,
    has_grass: Arc<AtomicBool>,
    has_flora: Arc<AtomicBool>,
    has_area_rules: Arc<AtomicBool>,
    has_scatter: Arc<AtomicBool>,
    has_grass_exclusions: Arc<AtomicBool>,
    has_painted: Arc<AtomicBool>,
    has_wind_zones: Arc<AtomicBool>,
    has_instance_overrides: Arc<AtomicBool>,
    /// Increments on replacement-rule mutations (triggers cache invalidation & cell reload).
    epoch: Arc<AtomicU64>,
    /// Increments on live shader/wind/season tuning changes (live uniform update, zero reload).
    tuning_epoch: Arc<AtomicU64>,
    /// Increments on scatter-zone additions/removals.
    scatter_epoch: Arc<AtomicU64>,
    /// Increments on painted-instance additions/removals.
    paint_epoch: Arc<AtomicU64>,
    /// Increments on local wind-zone additions/updates/removals.
    wind_epoch: Arc<AtomicU64>,
    /// Increments on single-instance override mutations (live in-place transform/hide/swap).
    instance_epoch: Arc<AtomicU64>,
}

impl Default for FoliageBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl FoliageBridge {
    pub fn new() -> Self {
        Self {
            state: Arc::new(RwLock::new(FoliageBridgeState::default())),
            has_trees: Arc::new(AtomicBool::new(false)),
            has_tree_lod: Arc::new(AtomicBool::new(false)),
            has_grass: Arc::new(AtomicBool::new(false)),
            has_flora: Arc::new(AtomicBool::new(false)),
            has_area_rules: Arc::new(AtomicBool::new(false)),
            has_scatter: Arc::new(AtomicBool::new(false)),
            has_grass_exclusions: Arc::new(AtomicBool::new(false)),
            has_painted: Arc::new(AtomicBool::new(false)),
            has_wind_zones: Arc::new(AtomicBool::new(false)),
            has_instance_overrides: Arc::new(AtomicBool::new(false)),
            epoch: Arc::new(AtomicU64::new(0)),
            tuning_epoch: Arc::new(AtomicU64::new(0)),
            scatter_epoch: Arc::new(AtomicU64::new(0)),
            paint_epoch: Arc::new(AtomicU64::new(0)),
            wind_epoch: Arc::new(AtomicU64::new(0)),
            instance_epoch: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn set_catalog(
        &self,
        trees: Vec<FoliageRecordInfo>,
        grass: Vec<FoliageRecordInfo>,
        flora: Vec<FoliageRecordInfo>,
    ) {
        let mut g = self.state.write().unwrap_or_else(|e| e.into_inner());
        g.trees_catalog = trees;
        g.grass_catalog = grass;
        g.flora_catalog = flora;
    }

    #[inline]
    pub fn has_tree_rules(&self) -> bool {
        self.has_trees.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn has_tree_lod_rules(&self) -> bool {
        self.has_tree_lod.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn has_grass_rules(&self) -> bool {
        self.has_grass.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn has_flora_rules(&self) -> bool {
        self.has_flora.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn has_scatter_zones(&self) -> bool {
        self.has_scatter.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn has_grass_exclusions(&self) -> bool {
        self.has_grass_exclusions.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn has_painted_instances(&self) -> bool {
        self.has_painted.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn has_wind_zones(&self) -> bool {
        self.has_wind_zones.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn has_area_rules(&self) -> bool {
        self.has_area_rules.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn has_instance_overrides(&self) -> bool {
        self.has_instance_overrides.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::Relaxed)
    }

    /// Force a cell/foliage epoch reload (e.g. when upgrading an untouched
    /// vanilla static/activator prop to a live `WorldFoliageRef`).
    #[inline]
    pub fn bump_epoch(&self) {
        self.epoch.fetch_add(1, Ordering::Relaxed);
    }

    #[inline]
    pub fn tuning_epoch(&self) -> u64 {
        self.tuning_epoch.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn scatter_epoch(&self) -> u64 {
        self.scatter_epoch.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn paint_epoch(&self) -> u64 {
        self.paint_epoch.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn wind_epoch(&self) -> u64 {
        self.wind_epoch.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn instance_epoch(&self) -> u64 {
        self.instance_epoch.load(Ordering::Relaxed)
    }

    fn refresh_flags(&self, g: &FoliageBridgeState) {
        self.has_trees.store(!g.tree_rules.is_empty(), Ordering::Relaxed);
        let any_lod = !g.tree_lod_rules.is_empty()
            || g.tree_rules
                .values()
                .any(|r| r.spec.area.is_none() && r.spec.billboard_texture.is_some());
        self.has_tree_lod.store(any_lod, Ordering::Relaxed);
        self.has_grass.store(!g.grass_rules.is_empty(), Ordering::Relaxed);
        self.has_flora.store(!g.flora_rules.is_empty(), Ordering::Relaxed);
        let any_area = g.tree_rules.values().any(|r| r.spec.area.is_some())
            || g.grass_rules.values().any(|r| r.spec.area.is_some())
            || g.flora_rules.values().any(|r| r.spec.area.is_some());
        self.has_area_rules.store(any_area, Ordering::Relaxed);
        self.has_scatter.store(!g.scatter_zones.is_empty(), Ordering::Relaxed);
        let any_grass_excl = g
            .scatter_zones
            .values()
            .any(|z| is_grass_exclusion_zone(&z.spec));
        self.has_grass_exclusions
            .store(any_grass_excl, Ordering::Relaxed);
        self.has_painted.store(!g.painted_instances.is_empty(), Ordering::Relaxed);
        self.has_wind_zones
            .store(!g.wind_zones.is_empty(), Ordering::Relaxed);
        self.has_instance_overrides
            .store(!g.instance_overrides.is_empty(), Ordering::Relaxed);
    }

    pub fn resolve_tree(
        &self,
        form_id: u32,
        editor_id: &str,
        model_path: &str,
    ) -> Option<ResolvedTreeOverride> {
        if !self.has_tree_rules() {
            return None;
        }
        let g = self.state.read().unwrap_or_else(|e| e.into_inner());
        pick_best_filtered(
            &g.tree_rules,
            form_id,
            editor_id,
            model_path,
            true,
            |s| s.area.is_none(),
            |s| s.priority,
        )
        .map(|entry| ResolvedTreeOverride {
            mod_id: entry.owner.mod_id.to_string(),
            spec: entry.spec.clone(),
        })
    }

    pub fn resolve_tree_at_with_handle(
        &self,
        form_id: u32,
        editor_id: &str,
        model_path: &str,
        world_pos: [f32; 3],
        region_name: &str,
    ) -> Option<(u64, ResolvedTreeOverride)> {
        if !self.has_tree_rules() {
            return None;
        }
        let g = self.state.read().unwrap_or_else(|e| e.into_inner());
        pick_best_at(
            &g.tree_rules,
            form_id,
            editor_id,
            model_path,
            world_pos,
            region_name,
            true,
            |s| s.priority,
            |s| s.area.as_ref(),
        )
        .map(|(tok, entry)| {
            (
                tok.get(),
                ResolvedTreeOverride {
                    mod_id: entry.owner.mod_id.to_string(),
                    spec: entry.spec.clone(),
                },
            )
        })
    }

    pub fn resolve_tree_at(
        &self,
        form_id: u32,
        editor_id: &str,
        model_path: &str,
        world_pos: [f32; 3],
        region_name: &str,
    ) -> Option<ResolvedTreeOverride> {
        self.resolve_tree_at_with_handle(form_id, editor_id, model_path, world_pos, region_name)
            .map(|(_, ov)| ov)
    }

    pub fn resolve_tree_lod(
        &self,
        form_id: u32,
        editor_id: &str,
        model_path: &str,
    ) -> Option<ResolvedTreeLodOverride> {
        if !self.has_tree_lod_rules() {
            return None;
        }
        let g = self.state.read().unwrap_or_else(|e| e.into_inner());
        let lod_best = pick_best_filtered(
            &g.tree_lod_rules,
            form_id,
            editor_id,
            model_path,
            true,
            |_| true,
            |s| s.priority,
        );
        let tree_best = g
            .tree_rules
            .values()
            .filter(|e| {
                e.spec.area.is_none()
                    && e.spec.billboard_texture.is_some()
                    && e.target.matches(form_id, editor_id, model_path)
            })
            .max_by_key(|e| (e.target.specificity(), e.spec.priority, e.write_order));

        match (lod_best, tree_best) {
            (Some(l), Some(t)) => {
                let l_key = (l.target.specificity(), l.spec.priority, l.write_order);
                let t_key = (t.target.specificity(), t.spec.priority, t.write_order);
                if l_key >= t_key {
                    Some(ResolvedTreeLodOverride {
                        mod_id: l.owner.mod_id.to_string(),
                        billboard_texture: l.spec.billboard_texture.clone(),
                        billboard_size: l.spec.billboard_size,
                        impostor: l.spec.impostor,
                        shader: l.spec.shader,
                        alpha_cutoff: l.spec.alpha_cutoff,
                    })
                } else {
                    Some(ResolvedTreeLodOverride {
                        mod_id: t.owner.mod_id.to_string(),
                        billboard_texture: t.spec.billboard_texture.clone().unwrap_or_default(),
                        billboard_size: t.spec.billboard_size,
                        impostor: t.spec.impostor,
                        shader: t.spec.shader,
                        alpha_cutoff: t.spec.alpha_cutoff,
                    })
                }
            }
            (Some(l), None) => Some(ResolvedTreeLodOverride {
                mod_id: l.owner.mod_id.to_string(),
                billboard_texture: l.spec.billboard_texture.clone(),
                billboard_size: l.spec.billboard_size,
                impostor: l.spec.impostor,
                shader: l.spec.shader,
                alpha_cutoff: l.spec.alpha_cutoff,
            }),
            (None, Some(t)) => Some(ResolvedTreeLodOverride {
                mod_id: t.owner.mod_id.to_string(),
                billboard_texture: t.spec.billboard_texture.clone().unwrap_or_default(),
                billboard_size: t.spec.billboard_size,
                impostor: t.spec.impostor,
                shader: t.spec.shader,
                alpha_cutoff: t.spec.alpha_cutoff,
            }),
            (None, None) => None,
        }
    }

    pub fn resolve_grass(
        &self,
        form_id: u32,
        editor_id: &str,
        model_path: &str,
    ) -> Option<ResolvedGrassOverride> {
        if !self.has_grass_rules() {
            return None;
        }
        let g = self.state.read().unwrap_or_else(|e| e.into_inner());
        pick_best_filtered(
            &g.grass_rules,
            form_id,
            editor_id,
            model_path,
            true,
            |s| s.area.is_none(),
            |s| s.priority,
        )
        .map(|entry| ResolvedGrassOverride {
            mod_id: entry.owner.mod_id.to_string(),
            spec: entry.spec.clone(),
        })
    }

    pub fn resolve_grass_at(
        &self,
        form_id: u32,
        editor_id: &str,
        model_path: &str,
        world_pos: [f32; 3],
        region_name: &str,
    ) -> Option<ResolvedGrassOverride> {
        if !self.has_grass_rules() {
            return None;
        }
        let g = self.state.read().unwrap_or_else(|e| e.into_inner());
        pick_best_at(
            &g.grass_rules,
            form_id,
            editor_id,
            model_path,
            world_pos,
            region_name,
            true,
            |s| s.priority,
            |s| s.area.as_ref(),
        )
        .map(|(_, entry)| ResolvedGrassOverride {
            mod_id: entry.owner.mod_id.to_string(),
            spec: entry.spec.clone(),
        })
    }

    pub fn resolve_flora_with_wildcard(
        &self,
        form_id: u32,
        editor_id: &str,
        model_path: &str,
        allow_wildcard_all: bool,
    ) -> Option<ResolvedFloraOverride> {
        if !self.has_flora_rules() {
            return None;
        }
        let g = self.state.read().unwrap_or_else(|e| e.into_inner());
        pick_best_filtered(
            &g.flora_rules,
            form_id,
            editor_id,
            model_path,
            allow_wildcard_all,
            |s| s.area.is_none(),
            |s| s.priority,
        )
        .map(|entry| ResolvedFloraOverride {
            mod_id: entry.owner.mod_id.to_string(),
            spec: entry.spec.clone(),
        })
    }

    pub fn resolve_flora(
        &self,
        form_id: u32,
        editor_id: &str,
        model_path: &str,
    ) -> Option<ResolvedFloraOverride> {
        self.resolve_flora_with_wildcard(form_id, editor_id, model_path, true)
    }

    pub fn resolve_flora_at_with_handle(
        &self,
        form_id: u32,
        editor_id: &str,
        model_path: &str,
        world_pos: [f32; 3],
        region_name: &str,
        allow_wildcard_all: bool,
    ) -> Option<(u64, ResolvedFloraOverride)> {
        if !self.has_flora_rules() {
            return None;
        }
        let g = self.state.read().unwrap_or_else(|e| e.into_inner());
        pick_best_at(
            &g.flora_rules,
            form_id,
            editor_id,
            model_path,
            world_pos,
            region_name,
            allow_wildcard_all,
            |s| s.priority,
            |s| s.area.as_ref(),
        )
        .map(|(tok, entry)| {
            (
                tok.get(),
                ResolvedFloraOverride {
                    mod_id: entry.owner.mod_id.to_string(),
                    spec: entry.spec.clone(),
                },
            )
        })
    }

    pub fn resolve_flora_at(
        &self,
        form_id: u32,
        editor_id: &str,
        model_path: &str,
        world_pos: [f32; 3],
        region_name: &str,
    ) -> Option<ResolvedFloraOverride> {
        self.resolve_flora_at_with_handle(
            form_id,
            editor_id,
            model_path,
            world_pos,
            region_name,
            true,
        )
        .map(|(_, ov)| ov)
    }

    pub fn record_info(&self, kind: FoliageKind, form_id: u32) -> Option<FoliageRecordInfo> {
        let g = self.state.read().unwrap_or_else(|e| e.into_inner());
        let list = match kind {
            FoliageKind::Tree => &g.trees_catalog,
            FoliageKind::Grass => &g.grass_catalog,
            FoliageKind::Flora | FoliageKind::StaticFoliage => &g.flora_catalog,
        };
        list.iter().find(|r| r.form_id == form_id).cloned()
    }

    // --- Live tuning, climate, scatter zones & studio painter helpers ---

    pub fn tuning(&self) -> FoliageTuningSpec {
        self.state.read().unwrap_or_else(|e| e.into_inner()).tuning.clone()
    }

    pub fn set_tuning(&self, tuning: FoliageTuningSpec) {
        {
            let mut g = self.state.write().unwrap_or_else(|e| e.into_inner());
            g.tuning = tuning;
        }
        self.tuning_epoch.fetch_add(1, Ordering::Relaxed);
    }

    pub fn set_climate_state(&self, climate: FoliageClimateState) {
        let mut g = self.state.write().unwrap_or_else(|e| e.into_inner());
        g.climate = climate;
    }

    pub fn climate_state(&self) -> FoliageClimateState {
        self.state.read().unwrap_or_else(|e| e.into_inner()).climate.clone()
    }

    pub fn scatter_zones(&self) -> Vec<ScatterZoneEntry> {
        self.state
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .scatter_zones
            .values()
            .cloned()
            .collect()
    }

    pub fn painted_instances(&self) -> Vec<PaintedInstanceEntry> {
        self.state
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .painted_instances
            .values()
            .cloned()
            .collect()
    }

    pub fn wind_zones(&self) -> Vec<WindZoneEntry> {
        if !self.has_wind_zones() {
            return Vec::new();
        }
        self.state
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .wind_zones
            .values()
            .cloned()
            .collect()
    }

    /// Direct Foliage Studio / Live Editor API: add a local directional or spherical wind zone.
    pub fn studio_add_wind_zone(&self, spec: WindZoneSpec) -> u64 {
        let mut g = self.state.write().unwrap_or_else(|e| e.into_inner());
        let handle = g.alloc_studio_handle();
        g.wind_zones.insert(handle, WindZoneEntry { handle, spec });
        self.refresh_flags(&g);
        self.wind_epoch.fetch_add(1, Ordering::Relaxed);
        self.tuning_epoch.fetch_add(1, Ordering::Relaxed);
        handle
    }

    /// Mutate an existing local wind zone in place and notify live foliage FX systems.
    pub fn studio_update_wind_zone(
        &self,
        handle: u64,
        f: impl FnOnce(&mut WindZoneSpec),
    ) -> bool {
        let mut g = self.state.write().unwrap_or_else(|e| e.into_inner());
        let Some(entry) = g.wind_zones.get_mut(&handle) else {
            return false;
        };
        f(&mut entry.spec);
        self.wind_epoch.fetch_add(1, Ordering::Relaxed);
        self.tuning_epoch.fetch_add(1, Ordering::Relaxed);
        true
    }

    /// Remove a local wind zone by handle.
    pub fn studio_remove_wind_zone(&self, handle: u64) -> bool {
        let mut g = self.state.write().unwrap_or_else(|e| e.into_inner());
        let removed = g.wind_zones.remove(&handle).is_some();
        if removed {
            self.refresh_flags(&g);
            self.wind_epoch.fetch_add(1, Ordering::Relaxed);
            self.tuning_epoch.fetch_add(1, Ordering::Relaxed);
        }
        removed
    }

    /// Fast helper checking whether any active grass mow/exclusion scatter zone intersects a cell.
    pub fn has_grass_exclusions_in_cell(
        &self,
        cell_x: i32,
        cell_y: i32,
        cell_size: f32,
    ) -> bool {
        if !self.has_grass_exclusions() {
            return false;
        }
        let g = self.state.read().unwrap_or_else(|e| e.into_inner());
        g.scatter_zones.values().any(|z| {
            is_grass_exclusion_zone(&z.spec)
                && z.spec.shape.intersects_cell(cell_x, cell_y, cell_size)
        })
    }

    /// Fast helper checking whether game-space horizontal `world_pos = [wx, wy]` falls
    /// inside any active grass mow/exclusion clearing zone.
    pub fn is_grass_excluded_at(&self, world_pos: [f32; 2]) -> bool {
        if !self.has_grass_exclusions() {
            return false;
        }
        let g = self.state.read().unwrap_or_else(|e| e.into_inner());
        g.scatter_zones.values().any(|z| {
            is_grass_exclusion_zone(&z.spec)
                && z.spec.shape.contains_xy(world_pos[0], world_pos[1])
        })
    }

    /// Direct Foliage Studio API: add a procedural scatter zone live from the UI.
    pub fn studio_add_scatter_zone(&self, mod_id: String, spec: ScatterZoneSpec) -> u64 {
        let is_grass_excl = is_grass_exclusion_zone(&spec);
        let mut g = self.state.write().unwrap_or_else(|e| e.into_inner());
        let handle = g.alloc_studio_handle();
        g.scatter_zones.insert(handle, ScatterZoneEntry { handle, mod_id, spec });
        self.refresh_flags(&g);
        self.scatter_epoch.fetch_add(1, Ordering::Relaxed);
        if is_grass_excl {
            self.epoch.fetch_add(1, Ordering::Relaxed);
        }
        handle
    }

    pub fn studio_remove_scatter_zone(&self, handle: u64) -> bool {
        let mut g = self.state.write().unwrap_or_else(|e| e.into_inner());
        let Some(removed) = g.scatter_zones.remove(&handle) else {
            return false;
        };
        let is_grass_excl = is_grass_exclusion_zone(&removed.spec);
        self.refresh_flags(&g);
        self.scatter_epoch.fetch_add(1, Ordering::Relaxed);
        if is_grass_excl {
            self.epoch.fetch_add(1, Ordering::Relaxed);
        }
        true
    }

    /// Direct Foliage Studio API: paint a single foliage instance live in the viewport.
    pub fn studio_paint_instance(&self, mod_id: String, spec: PaintedInstanceSpec) -> u64 {
        let mut g = self.state.write().unwrap_or_else(|e| e.into_inner());
        let handle = g.alloc_studio_handle();
        g.painted_instances.insert(handle, PaintedInstanceEntry { handle, mod_id, spec });
        self.refresh_flags(&g);
        self.paint_epoch.fetch_add(1, Ordering::Relaxed);
        handle
    }

    pub fn studio_remove_painted(&self, handle: u64) -> bool {
        let mut g = self.state.write().unwrap_or_else(|e| e.into_inner());
        let removed = g.painted_instances.remove(&handle).is_some();
        if removed {
            self.refresh_flags(&g);
            self.paint_epoch.fetch_add(1, Ordering::Relaxed);
        }
        removed
    }

    /// Live-move, rotate, scale, toggle visibility, group, or swap the asset on an already-painted instance.
    pub fn studio_update_painted(
        &self,
        handle: u64,
        update: impl FnOnce(&mut PaintedInstanceSpec),
    ) -> Option<PaintedInstanceEntry> {
        let mut g = self.state.write().unwrap_or_else(|e| e.into_inner());
        let entry = g.painted_instances.get_mut(&handle)?;
        update(&mut entry.spec);
        let cloned = entry.clone();
        self.paint_epoch.fetch_add(1, Ordering::Relaxed);
        Some(cloned)
    }

    /// Clone an existing painted instance with `position += offset`, allocating a fresh studio handle.
    pub fn studio_duplicate_painted(
        &self,
        handle: u64,
        offset: [f32; 3],
    ) -> Option<PaintedInstanceEntry> {
        let mut g = self.state.write().unwrap_or_else(|e| e.into_inner());
        let mut cloned = g.painted_instances.get(&handle)?.clone();
        let new_handle = g.alloc_studio_handle();
        cloned.handle = new_handle;
        cloned.spec.position[0] += offset[0];
        cloned.spec.position[1] += offset[1];
        cloned.spec.position[2] += offset[2];
        g.painted_instances.insert(new_handle, cloned.clone());
        self.refresh_flags(&g);
        self.paint_epoch.fetch_add(1, Ordering::Relaxed);
        Some(cloned)
    }

    /// Direct Foliage Studio / Live Link API: replace a TREE target live.
    pub fn studio_replace_tree(
        &self,
        mod_id: String,
        target: FoliageTarget,
        spec: TreeReplacementSpec,
    ) -> u64 {
        let mut g = self.state.write().unwrap_or_else(|e| e.into_inner());
        let raw = g.alloc_studio_handle();
        let token = HandleToken::new(raw).expect("studio handle is non-zero");
        g.next_write_order += 1;
        let order = g.next_write_order;
        g.tree_rules.insert(
            token,
            RuleEntry {
                owner: OwnerScope::new(
                    SessionEpoch::FIRST,
                    mod_id,
                    InstanceGeneration(0),
                    TierKind::Gameplay,
                ),
                target,
                spec,
                write_order: order,
            },
        );
        self.refresh_flags(&g);
        self.epoch.fetch_add(1, Ordering::Relaxed);
        raw
    }

    /// Direct Foliage Studio / Live Link API: replace a GRAS target live.
    pub fn studio_replace_grass(
        &self,
        mod_id: String,
        target: FoliageTarget,
        spec: GrassReplacementSpec,
    ) -> u64 {
        let mut g = self.state.write().unwrap_or_else(|e| e.into_inner());
        let raw = g.alloc_studio_handle();
        let token = HandleToken::new(raw).expect("studio handle is non-zero");
        g.next_write_order += 1;
        let order = g.next_write_order;
        g.grass_rules.insert(
            token,
            RuleEntry {
                owner: OwnerScope::new(
                    SessionEpoch::FIRST,
                    mod_id,
                    InstanceGeneration(0),
                    TierKind::Gameplay,
                ),
                target,
                spec,
                write_order: order,
            },
        );
        self.refresh_flags(&g);
        self.epoch.fetch_add(1, Ordering::Relaxed);
        raw
    }

    /// Direct Foliage Studio / Live Link API: replace a FLOR/STAT target live.
    pub fn studio_replace_flora(
        &self,
        mod_id: String,
        target: FoliageTarget,
        spec: FloraReplacementSpec,
    ) -> u64 {
        let mut g = self.state.write().unwrap_or_else(|e| e.into_inner());
        let raw = g.alloc_studio_handle();
        let token = HandleToken::new(raw).expect("studio handle is non-zero");
        g.next_write_order += 1;
        let order = g.next_write_order;
        g.flora_rules.insert(
            token,
            RuleEntry {
                owner: OwnerScope::new(
                    SessionEpoch::FIRST,
                    mod_id,
                    InstanceGeneration(0),
                    TierKind::Gameplay,
                ),
                target,
                spec,
                write_order: order,
            },
        );
        self.refresh_flags(&g);
        self.epoch.fetch_add(1, Ordering::Relaxed);
        raw
    }

    /// Direct Foliage Studio / Live Link API: set or replace a single-instance override.
    pub fn studio_set_instance_override(&self, spec: InstanceOverrideSpec) {
        let mut g = self.state.write().unwrap_or_else(|e| e.into_inner());
        g.instance_overrides
            .insert((spec.worldspace_id, spec.ref_id), spec);
        self.refresh_flags(&g);
        self.instance_epoch.fetch_add(1, Ordering::Relaxed);
    }

    /// Direct Foliage Studio / Live Link API: clear a single-instance override.
    pub fn studio_clear_instance_override(&self, worldspace_id: u32, ref_id: u32) -> bool {
        let mut g = self.state.write().unwrap_or_else(|e| e.into_inner());
        let removed = g
            .instance_overrides
            .remove(&(worldspace_id, ref_id))
            .is_some();
        if removed {
            self.refresh_flags(&g);
            self.instance_epoch.fetch_add(1, Ordering::Relaxed);
        }
        removed
    }

    /// Fetch the active single-instance override for `(worldspace_id, ref_id)`, if any.
    pub fn instance_override(
        &self,
        worldspace_id: u32,
        ref_id: u32,
    ) -> Option<InstanceOverrideSpec> {
        if !self.has_instance_overrides() {
            return None;
        }
        let g = self.state.read().unwrap_or_else(|e| e.into_inner());
        g.instance_overrides
            .get(&(worldspace_id, ref_id))
            .or_else(|| {
                (worldspace_id != 0)
                    .then(|| g.instance_overrides.get(&(0, ref_id)))
                    .flatten()
            })
            .cloned()
    }

    /// Snapshot of all active single-instance overrides.
    pub fn instance_overrides(&self) -> Vec<InstanceOverrideSpec> {
        self.state
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .instance_overrides
            .values()
            .cloned()
            .collect()
    }

    /// Snapshot of all active tree, grass, and flora replacement rules.
    pub fn studio_rules_snapshot(&self) -> Vec<StudioRuleSummary> {
        let g = self.state.read().unwrap_or_else(|e| e.into_inner());
        let mut out =
            Vec::with_capacity(g.tree_rules.len() + g.grass_rules.len() + g.flora_rules.len());
        for (tok, entry) in &g.tree_rules {
            out.push(StudioRuleSummary {
                handle: tok.get(),
                kind: FoliageKind::Tree,
                target_desc: format_target_desc(&entry.target),
                asset_path: entry.spec.variants.first().cloned().unwrap_or_default(),
                area: entry.spec.area.clone(),
                priority: entry.spec.priority,
            });
        }
        for (tok, entry) in &g.grass_rules {
            out.push(StudioRuleSummary {
                handle: tok.get(),
                kind: FoliageKind::Grass,
                target_desc: format_target_desc(&entry.target),
                asset_path: entry.spec.mesh_asset.clone(),
                area: entry.spec.area.clone(),
                priority: entry.spec.priority,
            });
        }
        for (tok, entry) in &g.flora_rules {
            out.push(StudioRuleSummary {
                handle: tok.get(),
                kind: FoliageKind::Flora,
                target_desc: format_target_desc(&entry.target),
                asset_path: entry.spec.variants.first().cloned().unwrap_or_default(),
                area: entry.spec.area.clone(),
                priority: entry.spec.priority,
            });
        }
        out
    }

    /// Remove a replacement rule (tree, tree LOD, grass, or flora) by handle.
    pub fn studio_remove_rule(&self, handle: u64) -> bool {
        let Some(token) = HandleToken::new(handle) else {
            return false;
        };
        let mut g = self.state.write().unwrap_or_else(|e| e.into_inner());
        let mut removed = false;
        removed |= g.tree_rules.remove(&token).is_some();
        removed |= g.tree_lod_rules.remove(&token).is_some();
        removed |= g.grass_rules.remove(&token).is_some();
        removed |= g.flora_rules.remove(&token).is_some();
        if removed {
            self.refresh_flags(&g);
            self.epoch.fetch_add(1, Ordering::Relaxed);
        }
        removed
    }

    /// Snapshot of loaded ESM catalog `(trees, grass, flora)` for Live Studio UI dropdowns.
    pub fn catalog_snapshot(
        &self,
    ) -> (
        Vec<FoliageRecordInfo>,
        Vec<FoliageRecordInfo>,
        Vec<FoliageRecordInfo>,
    ) {
        let g = self.state.read().unwrap_or_else(|e| e.into_inner());
        (
            g.trees_catalog.clone(),
            g.grass_catalog.clone(),
            g.flora_catalog.clone(),
        )
    }

    pub fn studio_erase_painted_in_radius(&self, center: [f32; 3], radius: f32) -> u32 {
        let r2 = radius * radius;
        let mut g = self.state.write().unwrap_or_else(|e| e.into_inner());
        let before = g.painted_instances.len();
        g.painted_instances.retain(|_, inst| {
            let p = inst.spec.position;
            let dx = p[0] - center[0];
            let dy = p[1] - center[1];
            let dz = p[2] - center[2];
            dx * dx + dy * dy + dz * dz > r2
        });
        let removed = (before - g.painted_instances.len()) as u32;
        if removed > 0 {
            self.refresh_flags(&g);
            self.paint_epoch.fetch_add(1, Ordering::Relaxed);
        }
        removed
    }

    pub fn studio_clear_all(&self) {
        let mut g = self.state.write().unwrap_or_else(|e| e.into_inner());
        let removed_grass_excl = g.scatter_zones.iter().any(|(h, z)| {
            (*h & 0x8000_0000_0000_0000) != 0 && is_grass_exclusion_zone(&z.spec)
        });
        let removed_wind = g
            .wind_zones
            .keys()
            .any(|h| (*h & 0x8000_0000_0000_0000) != 0);
        g.painted_instances.retain(|h, _| (*h & 0x8000_0000_0000_0000) == 0);
        g.scatter_zones.retain(|h, _| (*h & 0x8000_0000_0000_0000) == 0);
        g.wind_zones.retain(|h, _| (*h & 0x8000_0000_0000_0000) == 0);
        self.refresh_flags(&g);
        self.scatter_epoch.fetch_add(1, Ordering::Relaxed);
        self.paint_epoch.fetch_add(1, Ordering::Relaxed);
        if removed_grass_excl {
            self.epoch.fetch_add(1, Ordering::Relaxed);
        }
        if removed_wind {
            self.wind_epoch.fetch_add(1, Ordering::Relaxed);
            self.tuning_epoch.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub fn stats(&self) -> (usize, usize, usize, usize, usize, usize) {
        let g = self.state.read().unwrap_or_else(|e| e.into_inner());
        (
            g.tree_rules.len(),
            g.tree_lod_rules.len(),
            g.grass_rules.len(),
            g.flora_rules.len(),
            g.scatter_zones.len(),
            g.painted_instances.len(),
        )
    }
}

fn format_target_desc(target: &FoliageTarget) -> String {
    match target {
        FoliageTarget::FormId(id) => format!("form_id:0x{id:08X}"),
        FoliageTarget::EditorId(edid) => format!("editor_id:{edid}"),
        FoliageTarget::EditorIdPrefix(prefix) => format!("prefix:{prefix}"),
        FoliageTarget::ModelPathContains(sub) => format!("path:{sub}"),
        FoliageTarget::All => "all".to_string(),
    }
}

fn pick_best_filtered<'a, T>(
    rules: &'a BTreeMap<HandleToken, RuleEntry<T>>,
    form_id: u32,
    editor_id: &str,
    model_path: &str,
    allow_wildcard_all: bool,
    include: impl Fn(&T) -> bool,
    priority: impl Fn(&T) -> i32,
) -> Option<&'a RuleEntry<T>> {
    let mut best_key: Option<(u8, i32, u64)> = None;
    let mut best: Option<&'a RuleEntry<T>> = None;
    for entry in rules.values() {
        if !allow_wildcard_all && matches!(entry.target, FoliageTarget::All) {
            continue;
        }
        if !include(&entry.spec) {
            continue;
        }
        if !entry.target.matches(form_id, editor_id, model_path) {
            continue;
        }
        let key = (
            entry.target.specificity(),
            priority(&entry.spec),
            entry.write_order,
        );
        if best_key.is_none_or(|cur| key > cur) {
            best_key = Some(key);
            best = Some(entry);
        }
    }
    best
}

#[allow(clippy::too_many_arguments)]
fn pick_best_at<'a, T>(
    rules: &'a BTreeMap<HandleToken, RuleEntry<T>>,
    form_id: u32,
    editor_id: &str,
    model_path: &str,
    world_pos: [f32; 3],
    region_name: &str,
    allow_wildcard_all: bool,
    priority: impl Fn(&T) -> i32,
    area: impl Fn(&T) -> Option<&AreaBoundsSpec>,
) -> Option<(HandleToken, &'a RuleEntry<T>)> {
    let mut best_key: Option<(i32, bool, u8, u64)> = None;
    let mut best: Option<(HandleToken, &'a RuleEntry<T>)> = None;
    for (&token, entry) in rules {
        if !allow_wildcard_all && matches!(entry.target, FoliageTarget::All) {
            continue;
        }
        if !entry.target.matches(form_id, editor_id, model_path) {
            continue;
        }
        let rule_area = area(&entry.spec);
        if rule_area.is_some_and(|a| !a.contains(world_pos[0], world_pos[1], region_name)) {
            continue;
        }
        let key = (
            priority(&entry.spec),
            rule_area.is_some(),
            entry.target.specificity(),
            entry.write_order,
        );
        if best_key.is_none_or(|cur| key > cur) {
            best_key = Some(key);
            best = Some((token, entry));
        }
    }
    best
}

impl FoliageHost for FoliageBridge {
    fn list_trees(&self) -> Vec<FoliageRecordInfo> {
        self.state.read().unwrap_or_else(|e| e.into_inner()).trees_catalog.clone()
    }

    fn list_grass(&self) -> Vec<FoliageRecordInfo> {
        self.state.read().unwrap_or_else(|e| e.into_inner()).grass_catalog.clone()
    }

    fn list_flora(&self) -> Vec<FoliageRecordInfo> {
        self.state.read().unwrap_or_else(|e| e.into_inner()).flora_catalog.clone()
    }

    fn get_climate_state(&self) -> FoliageClimateState {
        self.climate_state()
    }

    fn erase_painted_in_radius(&self, owner: &OwnerScope, center: [f32; 3], radius: f32) -> u32 {
        let r2 = radius * radius;
        let mut g = self.state.write().unwrap_or_else(|e| e.into_inner());
        let before = g.painted_instances.len();
        g.painted_instances.retain(|_, inst| {
            if inst.mod_id != owner.mod_id.as_ref() {
                return true;
            }
            let p = inst.spec.position;
            let dx = p[0] - center[0];
            let dy = p[1] - center[1];
            let dz = p[2] - center[2];
            dx * dx + dy * dy + dz * dz > r2
        });
        let removed = (before - g.painted_instances.len()) as u32;
        if removed > 0 {
            self.refresh_flags(&g);
            self.paint_epoch.fetch_add(1, Ordering::Relaxed);
        }
        removed
    }

    fn execute(&self, command: FoliageCommand) -> Result<(), String> {
        let mut g = self.state.write().unwrap_or_else(|e| e.into_inner());
        let mut rules_changed = false;
        let mut scatter_changed = false;
        let mut paint_changed = false;
        let mut tuning_changed = false;

        match command {
            FoliageCommand::ReplaceTree { owner, token, target, spec } => {
                g.next_write_order += 1;
                let order = g.next_write_order;
                g.tree_rules.insert(token, RuleEntry { owner, target, spec, write_order: order });
                rules_changed = true;
            }
            FoliageCommand::ReplaceTreeLod { owner, token, target, spec } => {
                g.next_write_order += 1;
                let order = g.next_write_order;
                g.tree_lod_rules.insert(token, RuleEntry { owner, target, spec, write_order: order });
                rules_changed = true;
            }
            FoliageCommand::ReplaceGrass { owner, token, target, spec } => {
                g.next_write_order += 1;
                let order = g.next_write_order;
                g.grass_rules.insert(token, RuleEntry { owner, target, spec, write_order: order });
                rules_changed = true;
            }
            FoliageCommand::ReplaceFlora { owner, token, target, spec } => {
                g.next_write_order += 1;
                let order = g.next_write_order;
                g.flora_rules.insert(token, RuleEntry { owner, target, spec, write_order: order });
                rules_changed = true;
            }
            FoliageCommand::AddScatterZone { owner, token, spec } => {
                if is_grass_exclusion_zone(&spec) {
                    rules_changed = true;
                }
                g.scatter_zones.insert(
                    token.get(),
                    ScatterZoneEntry {
                        handle: token.get(),
                        mod_id: owner.mod_id.to_string(),
                        spec,
                    },
                );
                scatter_changed = true;
            }
            FoliageCommand::PaintInstance { owner, token, spec } => {
                g.painted_instances.insert(
                    token.get(),
                    PaintedInstanceEntry {
                        handle: token.get(),
                        mod_id: owner.mod_id.to_string(),
                        spec,
                    },
                );
                paint_changed = true;
            }
            FoliageCommand::ErasePaintedInRadius { owner, center, radius } => {
                let r2 = radius * radius;
                let before = g.painted_instances.len();
                g.painted_instances.retain(|_, inst| {
                    if inst.mod_id != owner.mod_id.as_ref() {
                        return true;
                    }
                    let p = inst.spec.position;
                    let dx = p[0] - center[0];
                    let dy = p[1] - center[1];
                    let dz = p[2] - center[2];
                    dx * dx + dy * dy + dz * dz > r2
                });
                paint_changed = g.painted_instances.len() != before;
            }
            FoliageCommand::SetGlobalTuning { tuning, .. } => {
                g.tuning = tuning;
                tuning_changed = true;
            }
            FoliageCommand::Release { token, .. } => {
                rules_changed |= g.tree_rules.remove(&token).is_some();
                rules_changed |= g.tree_lod_rules.remove(&token).is_some();
                rules_changed |= g.grass_rules.remove(&token).is_some();
                rules_changed |= g.flora_rules.remove(&token).is_some();
                if let Some(removed_zone) = g.scatter_zones.remove(&token.get()) {
                    scatter_changed = true;
                    if is_grass_exclusion_zone(&removed_zone.spec) {
                        rules_changed = true;
                    }
                }
                paint_changed |= g.painted_instances.remove(&token.get()).is_some();
            }
            FoliageCommand::ReleaseHandles { released, .. } => {
                for (token, _) in released {
                    rules_changed |= g.tree_rules.remove(&token).is_some();
                    rules_changed |= g.tree_lod_rules.remove(&token).is_some();
                    rules_changed |= g.grass_rules.remove(&token).is_some();
                    rules_changed |= g.flora_rules.remove(&token).is_some();
                    if let Some(removed_zone) = g.scatter_zones.remove(&token.get()) {
                        scatter_changed = true;
                        if is_grass_exclusion_zone(&removed_zone.spec) {
                            rules_changed = true;
                        }
                    }
                    paint_changed |= g.painted_instances.remove(&token.get()).is_some();
                }
            }
            FoliageCommand::ClearOwner { owner } | FoliageCommand::RetireOwner { owner } => {
                let mid = owner.mod_id.as_ref();
                let had_grass_excl = g
                    .scatter_zones
                    .values()
                    .any(|v| v.mod_id == mid && is_grass_exclusion_zone(&v.spec));
                let (t0, l0, g0, f0, s0, p0) = (
                    g.tree_rules.len(),
                    g.tree_lod_rules.len(),
                    g.grass_rules.len(),
                    g.flora_rules.len(),
                    g.scatter_zones.len(),
                    g.painted_instances.len(),
                );
                g.tree_rules.retain(|_, v| v.owner != owner);
                g.tree_lod_rules.retain(|_, v| v.owner != owner);
                g.grass_rules.retain(|_, v| v.owner != owner);
                g.flora_rules.retain(|_, v| v.owner != owner);
                g.scatter_zones.retain(|_, v| v.mod_id != mid);
                g.painted_instances.retain(|_, v| v.mod_id != mid);
                rules_changed = had_grass_excl
                    || g.tree_rules.len() != t0
                    || g.tree_lod_rules.len() != l0
                    || g.grass_rules.len() != g0
                    || g.flora_rules.len() != f0;
                scatter_changed = g.scatter_zones.len() != s0;
                paint_changed = g.painted_instances.len() != p0;
            }
        }

        if rules_changed || scatter_changed || paint_changed {
            self.refresh_flags(&g);
        }
        if rules_changed {
            self.epoch.fetch_add(1, Ordering::Relaxed);
        }
        if scatter_changed {
            self.scatter_epoch.fetch_add(1, Ordering::Relaxed);
        }
        if paint_changed {
            self.paint_epoch.fetch_add(1, Ordering::Relaxed);
        }
        if tuning_changed {
            self.tuning_epoch.fetch_add(1, Ordering::Relaxed);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn foliage_resolution_respects_specificity_priority_and_cleanup() {
        let bridge = FoliageBridge::new();
        let owner = OwnerScope::new(
            SessionEpoch::FIRST,
            "test-foliage-mod",
            InstanceGeneration(0),
            TierKind::Gameplay,
        );
        let t_all = HandleToken::new(1).unwrap();
        let t_exact = HandleToken::new(2).unwrap();

        let mk = |asset: &str, priority: i32| TreeReplacementSpec {
            variants: vec![asset.into()],
            lod1_variants: vec![],
            lod1_distance: 3000.0,
            lod2_variants: vec![],
            lod2_distance: 6000.0,
            scale: 1.0,
            z_offset: 0.0,
            fit_to_vanilla_height: true,
            wind_sway: 1.0,
            wind: None,
            variation: None,
            shader: None,
            site: None,
            alpha_cutoff: 0.42,
            billboard_texture: None,
            billboard_size: None,
            impostor: None,
            area: None,
            priority,
        };

        bridge
            .execute(FoliageCommand::ReplaceTree {
                owner: owner.clone(),
                token: t_all,
                target: FoliageTarget::All,
                spec: mk("assets/trees/fallback.glb", 100),
            })
            .unwrap();
        bridge
            .execute(FoliageCommand::ReplaceTree {
                owner: owner.clone(),
                token: t_exact,
                target: FoliageTarget::EditorId("SamplePine01".into()),
                spec: mk("assets/trees/pine.glb", 1),
            })
            .unwrap();

        let exact = bridge.resolve_tree(0x100, "SamplePine01", "").unwrap();
        assert_eq!(exact.spec.variants[0], "assets/trees/pine.glb");

        let fb = bridge.resolve_tree(0x101, "OtherOak01", "").unwrap();
        assert_eq!(fb.spec.variants[0], "assets/trees/fallback.glb");

        bridge
            .execute(FoliageCommand::ClearOwner { owner })
            .unwrap();
        assert!(!bridge.has_tree_rules());
        assert!(bridge.resolve_tree(0x100, "SamplePine01", "").is_none());
    }

    #[test]
    fn area_rules_instance_overrides_and_rule_removal() {
        let bridge = FoliageBridge::new();
        let mk = |asset: &str, priority: i32, area: Option<AreaBoundsSpec>| TreeReplacementSpec {
            variants: vec![asset.into()],
            lod1_variants: vec![],
            lod1_distance: 3000.0,
            lod2_variants: vec![],
            lod2_distance: 6000.0,
            scale: 1.0,
            z_offset: 0.0,
            fit_to_vanilla_height: true,
            wind_sway: 1.0,
            wind: None,
            variation: None,
            shader: None,
            site: None,
            alpha_cutoff: 0.42,
            billboard_texture: None,
            billboard_size: None,
            impostor: None,
            area,
            priority,
        };

        let h_global = bridge.studio_replace_tree(
            "test-mod".into(),
            FoliageTarget::EditorId("SampleTree01".into()),
            mk("assets/trees/global.glb", 50, None),
        );
        assert!(!bridge.has_area_rules());

        let h_area = bridge.studio_replace_tree(
            "test-mod".into(),
            FoliageTarget::All,
            mk(
                "assets/trees/grove.glb",
                50,
                Some(AreaBoundsSpec::Circle {
                    center_x: 100.0,
                    center_y: 200.0,
                    radius: 80.0,
                }),
            ),
        );
        assert!(bridge.has_area_rules());

        // Global resolve ignores area rules.
        let global_only = bridge.resolve_tree(0x10, "SampleTree01", "").unwrap();
        assert_eq!(global_only.spec.variants[0], "assets/trees/global.glb");

        // Spatial resolve prefers matching area rule over same-priority global rule inside circle.
        let inside = bridge
            .resolve_tree_at(0x10, "SampleTree01", "", [120.0, 210.0, 0.0], "")
            .unwrap();
        assert_eq!(inside.spec.variants[0], "assets/trees/grove.glb");

        // Outside circle falls back to global rule.
        let outside = bridge
            .resolve_tree_at(0x10, "SampleTree01", "", [900.0, 210.0, 0.0], "")
            .unwrap();
        assert_eq!(outside.spec.variants[0], "assets/trees/global.glb");

        // Snapshot & remove rules.
        assert_eq!(bridge.studio_rules_snapshot().len(), 2);
        assert!(bridge.studio_remove_rule(h_area));
        assert!(!bridge.has_area_rules());
        assert!(bridge.studio_remove_rule(h_global));
        assert!(bridge.studio_rules_snapshot().is_empty());

        // Single-instance overrides + epoch tracking.
        let e0 = bridge.instance_epoch();
        assert!(!bridge.has_instance_overrides());
        bridge.studio_set_instance_override(InstanceOverrideSpec {
            worldspace_id: 0x0000_0001,
            ref_id: 0x1234,
            hidden: true,
            scale_override: Some(1.5),
            ..Default::default()
        });
        assert!(bridge.has_instance_overrides());
        assert_eq!(bridge.instance_epoch(), e0 + 1);
        let ov = bridge.instance_override(0x0000_0001, 0x1234).unwrap();
        assert!(ov.hidden);
        assert_eq!(ov.scale_override, Some(1.5));
        assert_eq!(bridge.instance_overrides().len(), 1);
        assert!(bridge.studio_clear_instance_override(0x0000_0001, 0x1234));
        assert!(!bridge.has_instance_overrides());
        assert_eq!(bridge.instance_epoch(), e0 + 2);
    }

    #[test]
    fn wind_zones_painted_duplication_and_grass_exclusions() {
        use fnv_codemod::foliage::ZoneShapeSpec;

        let bridge = FoliageBridge::new();

        // Wind zones CRUD + epochs.
        assert!(!bridge.has_wind_zones());
        assert_eq!(bridge.wind_epoch(), 0);
        let t0 = bridge.tuning_epoch();
        let wh = bridge.studio_add_wind_zone(WindZoneSpec {
            name: "Gale Ridge".into(),
            kind: WindZoneKind::Directional,
            position: [100.0, 200.0, 50.0],
            radius: 1500.0,
            direction_deg: 45.0,
            strength: 1.8,
            turbulence: 0.7,
            enabled: true,
        });
        assert!(bridge.has_wind_zones());
        assert_eq!(bridge.wind_epoch(), 1);
        assert_eq!(bridge.tuning_epoch(), t0 + 1);
        assert_eq!(bridge.wind_zones().len(), 1);
        assert!(bridge.studio_update_wind_zone(wh, |z| {
            z.kind = WindZoneKind::Spherical;
            z.strength = 2.2;
        }));
        assert_eq!(bridge.wind_epoch(), 2);
        assert_eq!(bridge.tuning_epoch(), t0 + 2);
        assert_eq!(bridge.wind_zones()[0].spec.kind, WindZoneKind::Spherical);
        assert!(!bridge.studio_update_wind_zone(0xDEAD, |_| {}));
        assert!(bridge.studio_remove_wind_zone(wh));
        assert!(!bridge.has_wind_zones());
        assert_eq!(bridge.wind_epoch(), 3);
        assert_eq!(bridge.tuning_epoch(), t0 + 3);

        // Painted duplication preserves metadata and applies offset.
        let p0 = bridge.paint_epoch();
        let orig_h = bridge.studio_paint_instance(
            "test-mod".into(),
            PaintedInstanceSpec {
                asset_path: "assets/trees/sample.glb".into(),
                lod1_asset: None,
                lod2_asset: None,
                kind: FoliageKind::Tree,
                worldspace: None,
                position: [10.0, 20.0, 30.0],
                yaw_rad: 0.5,
                pitch_rad: 0.0,
                roll_rad: 0.0,
                scale: 1.2,
                base_height: 500.0,
                wind: None,
                shader: None,
                alpha_cutoff: 0.42,
                visible: false,
                group_id: Some("grove-a".into()),
                label: Some("Focal Pine".into()),
            },
        );
        let dup = bridge
            .studio_duplicate_painted(orig_h, [15.0, -5.0, 2.0])
            .expect("duplicate succeeds");
        assert_ne!(dup.handle, orig_h);
        assert_eq!(dup.spec.position, [25.0, 15.0, 32.0]);
        assert!(!dup.spec.visible);
        assert_eq!(dup.spec.group_id.as_deref(), Some("grove-a"));
        assert_eq!(dup.spec.label.as_deref(), Some("Focal Pine"));
        assert!(bridge.has_painted_instances());
        assert_eq!(bridge.paint_epoch(), p0 + 2);
        assert!(bridge.studio_duplicate_painted(0xBEEF, [1.0, 0.0, 0.0]).is_none());

        // Grass mow exclusion zones fast-path + epoch reload trigger.
        assert!(!bridge.has_grass_exclusions());
        assert!(!bridge.is_grass_excluded_at([500.0, 500.0]));
        let ep0 = bridge.epoch();
        let mh = bridge.studio_add_scatter_zone(
            "test-mod".into(),
            ScatterZoneSpec {
                name: "Mowed Clearing".into(),
                kind: FoliageKind::Grass,
                worldspace: None,
                shape: ZoneShapeSpec::Circle {
                    cx: 500.0,
                    cy: 500.0,
                    radius: 200.0,
                },
                exclude: true,
                elevation_min: -1000.0,
                elevation_max: 10000.0,
                slope_min_deg: 0.0,
                slope_max_deg: 90.0,
                density_per_cell: 0,
                min_spacing: 64.0,
                seed: 1,
                variants: vec![],
                lod1_variants: vec![],
                lod1_distance: 0.0,
                lod2_variants: vec![],
                lod2_distance: 0.0,
                base_height: 40.0,
                scale: 1.0,
                z_offset: 0.0,
                wind: None,
                variation: None,
                shader: None,
                site: None,
                alpha_cutoff: 0.42,
                priority: 10,
            },
        );
        assert!(bridge.has_grass_exclusions());
        assert_eq!(bridge.epoch(), ep0 + 1);
        assert!(bridge.has_grass_exclusions_in_cell(0, 0, 4096.0));
        assert!(!bridge.has_grass_exclusions_in_cell(3, 3, 4096.0));
        assert!(bridge.is_grass_excluded_at([550.0, 520.0]));
        assert!(!bridge.is_grass_excluded_at([900.0, 520.0]));
        assert!(bridge.studio_remove_scatter_zone(mh));
        assert!(!bridge.has_grass_exclusions());
        assert_eq!(bridge.epoch(), ep0 + 2);
    }

    #[test]
    fn area_rule_and_suppression_resolve_consistently_by_world_position() {
        let bridge = FoliageBridge::new();
        // Global rule replaces base 0x00AA_0010 everywhere; area rule suppresses it inside a circle.
        let _global_h = bridge.studio_replace_tree(
            "test-mod".into(),
            FoliageTarget::FormId(0x00AA_0010),
            TreeReplacementSpec {
                variants: vec!["assets/trees/global_pine.glb".into()],
                lod1_variants: vec![],
                lod1_distance: 3400.0,
                lod2_variants: vec![],
                lod2_distance: 6800.0,
                billboard_texture: None,
                billboard_size: None,
                impostor: None,
                scale: 1.0,
                fit_to_vanilla_height: true,
                z_offset: 0.0,
                wind_sway: 1.0,
                wind: None,
                variation: None,
                shader: None,
                site: None,
                alpha_cutoff: 0.42,
                priority: 10,
                area: None,
            },
        );
        let _area_h = bridge.studio_replace_tree(
            "test-mod".into(),
            FoliageTarget::FormId(0x00AA_0010),
            TreeReplacementSpec {
                variants: vec![], // explicit empty-variant suppression inside clearing area
                lod1_variants: vec![],
                lod1_distance: 3400.0,
                lod2_variants: vec![],
                lod2_distance: 6800.0,
                billboard_texture: None,
                billboard_size: None,
                impostor: None,
                scale: 1.0,
                fit_to_vanilla_height: true,
                z_offset: 0.0,
                wind_sway: 1.0,
                wind: None,
                variation: None,
                shader: None,
                site: None,
                alpha_cutoff: 0.42,
                priority: 10,
                area: Some(AreaBoundsSpec::Circle {
                    center_x: 1000.0,
                    center_y: 2000.0,
                    radius: 400.0,
                }),
            },
        );

        let inside = bridge
            .resolve_tree_at(0x00AA_0010, "SampleTree", "trees/sample.spt", [1100.0, 2050.0, 0.0], "")
            .expect("area suppression rule wins inside circle");
        assert!(inside.spec.variants.is_empty());

        let outside = bridge
            .resolve_tree_at(0x00AA_0010, "SampleTree", "trees/sample.spt", [5000.0, 5000.0, 0.0], "")
            .expect("global rule wins outside circle");
        assert_eq!(outside.spec.variants, vec!["assets/trees/global_pine.glb".to_string()]);
    }
}
