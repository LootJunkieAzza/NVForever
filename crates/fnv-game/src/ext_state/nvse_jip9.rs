//! What `nvse_jip9` and the rules share: plain data, apart from the functions that work
//! on it (#9648).

use crate::game::Game;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use fnv_sim::FormId;
use crate::game::RunCtx;

/// What this batch keeps for the session; none of it is saved [hypothesis: the pages
/// say nothing of saves; the immortal mode and the disabled types are a mod's to set
/// again on load, as JIP's other session switches].
#[derive(Debug)]
pub struct Jip9State {
    /// ToggleHUDCursor: the cursor works the HUD; off when any menu opens [documented].
    pub hud_cursor: bool,
    /// ToggleMouseMovement: bit 0 horizontal, bit 1 vertical [documented: 0-3].
    pub mouse_axes: u8,
    /// ToggleVanityWheel: the wheel moves the third-person camera.
    pub vanity_wheel: bool,
    /// ToggleCameraCollision: the third-person camera stops in front of walls.
    pub camera_collision: bool,
    /// SetCursorPos for the engine: (x, y, in XML coordinates).
    pub cursor_warp: Option<(f64, f64, bool)>,
    /// A pending XML warp belongs to StartMenu's scaled frame. The held page's
    /// temporary context ends before the engine consumes it (mcm-page-key-events.md).
    pub cursor_warp_start_menu: bool,
    /// Engine-owned acknowledgement receipt; transient and cleared when this game is replaced.
    pub cursor_warp_receipt: Option<u64>,
    /// Game-level issuer of the last explicit request, for engine diagnostics.
    pub cursor_warp_origin: RunCtx,
    /// Cursor ownership generation, advanced when a menu or HUD cursor lifetime ends.
    pub cursor_warp_generation: u64,
    /// Generation that accepted the queued request, before any later owner transition.
    pub cursor_warp_requested_generation: u64,
    /// The cursor in the window's pixels from its top left, as the engine last told it.
    pub cursor_px: Option<(f64, f64)>,
    /// The window's size in pixels, as the engine last told it; `None` until it does
    /// (a headless run: the INI's display size, [`window`]).
    pub window: Option<(f64, f64)>,
    /// The game volumes 0-100 in GetGameVolume's order, as the engine last told them
    /// (SetGameVolume's change at once).
    pub volumes: [f32; 6],
    /// SetGameVolume's changes for the engine.
    pub volume_sets: Vec<(usize, f32)>,
    /// SetFontFile's files, by font type (`Game::font_file`).
    pub fonts: BTreeMap<i64, String>,
    /// SetSystemColor's colours, by interface 1-5.
    pub colours: BTreeMap<u8, [u8; 3]>,
    /// SetSystemColor's changes for the engine.
    pub colour_sets: Vec<(u8, [u8; 3])>,
    /// The actor whose health bar the HUD shows, as the engine last told it.
    pub enemy_target: Option<FormId>,
    /// ToggleImmortalMode's value as set, stored as a `u8` byte (`-1` wraps to `255`)
    /// [observed: jip9 immortal.5 reads 5 back; Fallout: New Vegas 1.4.0.525 + xNVSE
    /// 6.4.9 + JIP LN 57.30, 2026-11-24, `GSDocMitchellHouse` (`0x00103DF9`), 10
    /// official base masters, `w4d_18_immortal_mode_oob`
    /// (`tools/capture/nvse/catalogs/wave4d_extenders.json`, #3679):
    /// `m0=0|neg(prev=0,cur=255)|m3(prev=255,cur=3,hp=200.0->190.0)|m99(prev=3,cur=99)|rest(prev=99,cur=0)`;
    /// no DLL or source consulted]; 1 health not below 1, 2 no health or limb damage,
    /// others off.
    pub immortal: u8,
    /// SetInteractionDisabledType's form type codes.
    pub disabled_types: BTreeSet<i32>,
}

impl Game<'_> {
    /// The player's immortal mode (ToggleImmortalMode): 0 off, 1 Health not below 1,
    /// 2 no Health or limb damage.
    pub fn immortal_mode(&self) -> u8 {
        // Another byte value is kept and read back and holds nothing [observed: jip9
        // immortal.5; w4d_18_immortal_mode_oob: mode 3 lets DamageAV Health 10 drop
        // HP 200.0->190.0].
        match self.other.jip9.immortal {
            m @ (1 | 2) => m,
            _ => 0,
        }
    }
}
