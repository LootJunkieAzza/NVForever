//! Runtime gameplay tweaks exposed in the pause menu and `NVForever.ini`:
//! - `cell-respawn-hours`: override `iHoursToRespawnCell` (0 = vanilla/plugin default)
//! - `enemy-spawn-mult`: multiply respawning actors when entering/resetting a cell (1 = vanilla)
//! - `enemy-hp-mult`: scale non-player actor max health (1.0 = vanilla)
//! - `enemy-damage-mult`: scale damage dealt to the player (1.0 = vanilla)

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

static CELL_RESPAWN_HOURS: AtomicU32 = AtomicU32::new(0); // f32 bits; 0.0 = default
static SHOP_RESTOCK_HOURS: AtomicU32 = AtomicU32::new(0); // f32 bits; 0.0 = default (Wed/Sun midnight)
static ALL_CELLS_RESET: AtomicBool = AtomicBool::new(false);
static ALL_LOOT_RESPAWNS: AtomicBool = AtomicBool::new(false);
static ENEMY_SPAWN_MULT: AtomicU32 = AtomicU32::new(1);
static ENEMY_HP_MULT: AtomicU32 = AtomicU32::new(0x3f80_0000); // 1.0f32
static ENEMY_DAMAGE_MULT: AtomicU32 = AtomicU32::new(0x3f80_0000); // 1.0f32
static HEADSHOT_DAMAGE_MULT: AtomicU32 = AtomicU32::new(0x3f80_0000); // 1.0f32
// Sofia AI Suite — Phase 1: Performance (Distance LOD, Think Budget, Sight Ray Budget)
static SOFIA_AI_LOD: AtomicU32 = AtomicU32::new(1); // 0 = Off, 1 = Balanced, 2 = Aggressive
static SOFIA_AI_BUDGET: AtomicU32 = AtomicU32::new(16); // 0 = Unlimited, else max heavy searches/frame
static SOFIA_SIGHT_BUDGET: AtomicU32 = AtomicU32::new(512); // 256 / 512 / 1024
// Sofia AI Suite — Phase 2: Firefight Realism (Tactical Cover Reload & Bullet Suppression)
static SOFIA_COVER_RELOAD: AtomicBool = AtomicBool::new(true);
static SOFIA_SUPPRESSION: AtomicBool = AtomicBool::new(true);
static MULTIPLIED_CELLS: OnceLock<Mutex<HashSet<u32>>> = OnceLock::new();
static SOFIA_NEXT_TACTIC: OnceLock<Mutex<HashMap<u32, f32>>> = OnceLock::new();
static SOFIA_SUPPRESSION_MAP: OnceLock<Mutex<HashMap<u32, f32>>> = OnceLock::new();

pub fn cell_respawn_hours() -> Option<f32> {
    let v = f32::from_bits(CELL_RESPAWN_HOURS.load(Ordering::Relaxed));
    (v > 0.0).then_some(v)
}

pub fn set_cell_respawn_hours(hours: Option<f32>) {
    let v = hours.filter(|&h| h > 0.0).unwrap_or(0.0);
    CELL_RESPAWN_HOURS.store(v.to_bits(), Ordering::Relaxed);
}

pub fn shop_restock_hours() -> Option<f32> {
    let v = f32::from_bits(SHOP_RESTOCK_HOURS.load(Ordering::Relaxed));
    (v > 0.0).then_some(v)
}

pub fn set_shop_restock_hours(hours: Option<f32>) {
    let v = hours.filter(|&h| h > 0.0).unwrap_or(0.0);
    SHOP_RESTOCK_HOURS.store(v.to_bits(), Ordering::Relaxed);
}

pub fn all_cells_reset() -> bool {
    ALL_CELLS_RESET.load(Ordering::Relaxed)
}

pub fn set_all_cells_reset(on: bool) {
    ALL_CELLS_RESET.store(on, Ordering::Relaxed);
}

pub fn all_loot_respawns() -> bool {
    ALL_LOOT_RESPAWNS.load(Ordering::Relaxed)
}

pub fn set_all_loot_respawns(on: bool) {
    ALL_LOOT_RESPAWNS.store(on, Ordering::Relaxed);
}

pub fn enemy_spawn_mult() -> u32 {
    ENEMY_SPAWN_MULT.load(Ordering::Relaxed).clamp(1, 10)
}

pub fn set_enemy_spawn_mult(mult: u32) {
    ENEMY_SPAWN_MULT.store(mult.clamp(1, 10), Ordering::Relaxed);
}

pub fn enemy_hp_mult() -> f64 {
    f32::from_bits(ENEMY_HP_MULT.load(Ordering::Relaxed)).clamp(0.1, 20.0) as f64
}

pub fn set_enemy_hp_mult(mult: f32) {
    ENEMY_HP_MULT.store(mult.clamp(0.1, 20.0).to_bits(), Ordering::Relaxed);
}

pub fn enemy_damage_mult() -> f64 {
    f32::from_bits(ENEMY_DAMAGE_MULT.load(Ordering::Relaxed)).clamp(0.1, 20.0) as f64
}

pub fn set_enemy_damage_mult(mult: f32) {
    ENEMY_DAMAGE_MULT.store(mult.clamp(0.1, 20.0).to_bits(), Ordering::Relaxed);
}

pub fn headshot_damage_mult() -> f64 {
    f32::from_bits(HEADSHOT_DAMAGE_MULT.load(Ordering::Relaxed)).clamp(0.1, 20.0) as f64
}

pub fn set_headshot_damage_mult(mult: f32) {
    HEADSHOT_DAMAGE_MULT.store(mult.clamp(0.1, 20.0).to_bits(), Ordering::Relaxed);
}

/// Mark `cell_id` as multiplied for the current visit. Returns `true` if it was not yet marked.
pub fn mark_cell_multiplied(cell_id: u32) -> bool {
    MULTIPLIED_CELLS
        .get_or_init(|| Mutex::new(HashSet::new()))
        .lock()
        .map(|mut s| s.insert(cell_id))
        .unwrap_or(false)
}

/// Clear `cell_id` when a cell resets so its respawned enemies can be multiplied again.
pub fn clear_cell_multiplied(cell_id: u32) {
    if let Some(m) = MULTIPLIED_CELLS.get() {
        if let Ok(mut s) = m.lock() {
            s.remove(&cell_id);
        }
    }
}

/// Sofia AI Suite — Distance LOD mode: 0 = Off, 1 = Balanced, 2 = Aggressive.
pub fn sofia_ai_lod() -> u32 {
    SOFIA_AI_LOD.load(Ordering::Relaxed).min(2)
}

pub fn set_sofia_ai_lod(mode: u32) {
    SOFIA_AI_LOD.store(mode.min(2), Ordering::Relaxed);
}

/// Sofia AI Suite — Max heavy tactical searches per frame (0 = Unlimited).
pub fn sofia_ai_budget() -> usize {
    SOFIA_AI_BUDGET.load(Ordering::Relaxed) as usize
}

pub fn set_sofia_ai_budget(budget: u32) {
    SOFIA_AI_BUDGET.store(budget, Ordering::Relaxed);
}

/// Sofia AI Suite — Sight raycast budget per detection measurement.
pub fn sofia_sight_budget() -> usize {
    SOFIA_SIGHT_BUDGET.load(Ordering::Relaxed).clamp(64, 4096) as usize
}

pub fn set_sofia_sight_budget(budget: u32) {
    SOFIA_SIGHT_BUDGET.store(budget.clamp(64, 4096), Ordering::Relaxed);
}

/// Returns `true` if `actor_id` is allowed to run an expensive tactical search (cover,
/// bound, wall-step raycast) on this frame under the active Sofia AI LOD and budget.
pub fn sofia_allow_heavy_tactic(actor_id: u32, clock: f32, dist_to_player: f32, used_this_frame: &mut usize) -> bool {
    let budget = sofia_ai_budget();
    if budget > 0 && *used_this_frame >= budget {
        return false;
    }
    let lod = sofia_ai_lod();
    if lod > 0 {
        let interval = if dist_to_player < 1500.0 {
            0.0
        } else if dist_to_player < 3500.0 {
            if lod == 2 { 0.15 } else { 0.08 }
        } else if lod == 2 {
            0.40
        } else {
            0.20
        };
        if interval > 0.0 {
            let map = SOFIA_NEXT_TACTIC.get_or_init(|| Mutex::new(HashMap::new()));
            if let Ok(mut guard) = map.lock() {
                if guard.len() > 2048 {
                    guard.retain(|_, &mut next| next > clock);
                }
                if let Some(&next) = guard.get(&actor_id) {
                    if clock < next {
                        return false;
                    }
                }
                guard.insert(actor_id, clock + interval);
            }
        }
    }
    *used_this_frame += 1;
    true
}

/// Sofia AI Suite — Phase 2: Tactical Cover Reload toggle.
pub fn sofia_cover_reload() -> bool {
    SOFIA_COVER_RELOAD.load(Ordering::Relaxed)
}

pub fn set_sofia_cover_reload(on: bool) {
    SOFIA_COVER_RELOAD.store(on, Ordering::Relaxed);
}

/// Sofia AI Suite — Phase 2: Bullet Suppression & Pinning toggle.
pub fn sofia_suppression() -> bool {
    SOFIA_SUPPRESSION.load(Ordering::Relaxed)
}

pub fn set_sofia_suppression(on: bool) {
    SOFIA_SUPPRESSION.store(on, Ordering::Relaxed);
}

/// Add suppression (0..=100) to `actor_id` from hits or incoming fire.
pub fn sofia_add_suppression(actor_id: u32, amount: f32) {
    if !sofia_suppression() || amount <= 0.0 {
        return;
    }
    let map = SOFIA_SUPPRESSION_MAP.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut guard) = map.lock() {
        let entry = guard.entry(actor_id).or_insert(0.0);
        *entry = (*entry + amount).min(100.0);
    }
}

/// Decay `actor_id`'s suppression by `dt` seconds and return its current level (0..=100).
pub fn sofia_tick_suppression(actor_id: u32, dt: f32) -> f32 {
    if !sofia_suppression() {
        return 0.0;
    }
    let Some(map) = SOFIA_SUPPRESSION_MAP.get() else {
        return 0.0;
    };
    if let Ok(mut guard) = map.lock() {
        if let Some(val) = guard.get_mut(&actor_id) {
            *val = (*val - 15.0 * dt).max(0.0);
            let cur = *val;
            if cur <= 0.0 {
                guard.remove(&actor_id);
            }
            return cur;
        }
    }
    0.0
}

/// Read `actor_id`'s current suppression level (0..=100).
pub fn sofia_suppression_of(actor_id: u32) -> f32 {
    if !sofia_suppression() {
        return 0.0;
    }
    SOFIA_SUPPRESSION_MAP
        .get()
        .and_then(|m| m.lock().ok())
        .and_then(|g| g.get(&actor_id).copied())
        .unwrap_or(0.0)
}
