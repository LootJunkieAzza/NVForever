//! Runtime gameplay tweaks exposed in the pause menu and `NVForever.ini`:
//! - `cell-respawn-hours`: override `iHoursToRespawnCell` (0 = vanilla/plugin default)
//! - `enemy-spawn-mult`: multiply respawning actors when entering/resetting a cell (1 = vanilla)
//! - `enemy-hp-mult`: scale non-player actor max health (1.0 = vanilla)
//! - `enemy-damage-mult`: scale damage dealt to the player (1.0 = vanilla)

use std::collections::HashSet;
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
static MULTIPLIED_CELLS: OnceLock<Mutex<HashSet<u32>>> = OnceLock::new();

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
