//! The one place where the rules call up into the extender functions (#9648).
//!
//! The extender modules (`nvse*`, `ext_probes`) are to move to a crate above this one,
//! which this crate cannot name. So the rules name none of them: what they share is plain
//! data in [`crate::ext_state`] and the readers in [`crate::live_reads`], and what they
//! call is a function of [`EXTENDER`]. The test below keeps it so. When the modules move,
//! the crate above fills the table in place of the paths here.
//!
//! The rules still call some `Game` methods that extender modules define and that run
//! scripts or raise events (`Game::perk_event`, `Game::jg8_fire`, ...). No path shows them,
//! and this seam does not cover them yet; those that only read or set state are in
//! `ext_state`.

use crate::combat_style_session::RawCombatStyle;
use crate::data::GameData;
use crate::ext_state::{ext_probes::QueryStep, nvse_pp::PpState};
use crate::functions::{camera::CameraView, Args, Ctx};
use crate::game::{Game, RunCtx};
use fnv_script::vm::XVal;
use fnv_sim::FormId;
use serde_json::{Map, Value};

/// An extender function's answer; `None` when the name is not one of theirs.
type Answer = Option<Result<XVal, String>>;

/// The place on screen and depth of the point in the arguments, and whether it shows.
type LegacyWorldToScreen = fn(Option<&CameraView>, &[XVal]) -> ([f64; 3], bool);

/// What the rules ask of the extender functions.
pub(crate) struct ExtenderCalls {
    /// Any extender function by name (lower case).
    pub call: fn(&mut Game, &RunCtx, &str, Option<FormId>, &[XVal]) -> Answer,
    /// The families Code Mods may call by name (lower case), on the subject.
    pub gameplay_call: fn(&mut Game, &str, Option<FormId>, &[XVal]) -> Answer,
    /// Whether a command reads no placed actor's inventory source.
    pub keeps_actor_sources: fn(&str) -> bool,
    /// JGLegacyWorldToScreen's projection, and whether the point is on screen.
    pub legacy_world_to_screen: LegacyWorldToScreen,
    /// Before SetActorValue changes a value, for UnsetAV.
    pub note_set_av: fn(&mut Game, &Ctx, &Args),
    /// An InsertNode or AttachModel call, for JIPPPLN's runtime node lists.
    pub record_runtime_node: fn(&mut Game, FormId, bool, &str, f64),
    /// A combat style's traits and flags as the scripts left them.
    pub combat_style_snapshot: fn(&Game, FormId) -> RawCombatStyle,
    /// The console's GetINISetting: the lines it prints.
    pub ini_get: fn(&mut Game, &[XVal]) -> Vec<String>,
    /// The console's SetINISetting.
    pub ini_set: fn(&mut Game, &[XVal]),
    /// Starts GetTimePlayed's clock.
    pub mark_launch: fn(),
    /// Loads the ppNVSE devkit files into a new game's state.
    pub load_devkit: fn(&GameData, &mut PpState) -> usize,
    /// Runs one query step of an observe job.
    pub run_query_step: fn(&mut Game<'_>, &QueryStep) -> Map<String, Value>,
}

/// The extender functions of this build.
pub(crate) static EXTENDER: ExtenderCalls = ExtenderCalls {
    call: crate::nvse::call,
    gameplay_call: crate::nvse::gameplay_call,
    keeps_actor_sources: crate::nvse_leveled::keeps_actor_sources,
    legacy_world_to_screen: crate::nvse_jg_nif::legacy_world_to_screen,
    note_set_av: crate::nvse_jg6::note_set_av,
    record_runtime_node: crate::nvse_jippp::record,
    combat_style_snapshot: crate::nvse_jip4::combat_style_raw_snapshot,
    ini_get: crate::nvse_console::ini_get,
    ini_set: crate::nvse_console::ini_set,
    mark_launch: crate::nvse_jg5::mark_launch,
    load_devkit: crate::nvse_pp_devkit::load_devkit_from_data,
    run_query_step: crate::ext_probes::run_step,
};

#[cfg(test)]
#[path = "ext_calls_tests.rs"]
mod tests;
