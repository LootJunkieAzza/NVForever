//! The one place where the rules call up into the extender functions (#9648).
//!
//! The extender modules (`nvse*`, `ext_probes`) are to move to a crate above this one,
//! which this crate cannot name. So the rules name none of them: what they share is plain
//! data in [`crate::ext_state`] and the readers in [`crate::live_reads`], and what they
//! call is a function of [`EXTENDER`]. The test below keeps it so. When the modules move,
//! the crate above fills the table in place of the paths here.
//!
//! That holds for the `Game` methods too: one that an extender module defines and the rules
//! need is in `ext_state` when it only reads or sets state, and in the table when it runs
//! scripts or raises events.

use crate::combat_style_session::RawCombatStyle;
use crate::data::{GameData, Response};
use crate::dialogue::Choice;
use crate::ext_state::{ext_probes::QueryStep, nvse_jg8::Ev, nvse_jip3::JgEvent, nvse_pp::{PpSession, PpState}};
use crate::functions::{camera::CameraView, Args, Ctx};
use crate::game::{Game, RunCtx};
use fnv_script::vm::XVal;
use fnv_sim::FormId;
use serde_json::{Map, Value};
use std::collections::BTreeSet;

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
    /// A perk is gained or lost, with the ranks before and after.
    pub perk_event: fn(&mut Game<'_>, FormId, bool, u8, u8),
    /// An actor's value changes.
    pub av_event: fn(&mut Game<'_>, FormId, u16, f64, f64),
    /// A corner message comes up, with its icon and seconds.
    pub queue_corner_message: fn(&mut Game<'_>, &str, &str, f64),
    /// ITR's key taps and holds, each frame.
    pub itr_key_gestures: fn(&mut Game<'_>),
    /// The player is banned from a casino.
    pub itr_queue_casino_ban: fn(&mut Game<'_>, FormId),
    /// ITR's handlers of the dialogue menu; the choices they leave.
    pub itr_menu: fn(&mut Game<'_>, FormId, Vec<Choice>) -> Vec<Choice>,
    /// A JohnnyGuitar event: its handlers' filter keys and arguments.
    pub jg8_fire: fn(&mut Game<'_>, Ev, &[XVal], Vec<XVal>),
    /// An NPC's value changes, for JohnnyGuitar.
    pub jg8_actor_value: fn(&mut Game<'_>, FormId, u16, f64, f64),
    /// An NPC says a response.
    pub jg8_npc_response: fn(&mut Game<'_>, FormId, FormId, usize, &Response),
    /// The activation prompt comes up on a reference.
    pub jg8_crosshair: fn(&mut Game<'_>, FormId),
    /// The keyboard moves the selection in a menu.
    pub jg8_keyboard_selection: fn(&mut Game<'_>, f64),
    /// A JohnnyGuitar event on a form.
    pub jg_event: fn(&mut Game<'_>, JgEvent, Option<FormId>),
    /// Before an inventory item is used; whether it may be.
    pub pre_activate_inventory_item_alt: fn(&mut Game<'_>, FormId, FormId, i32, bool) -> bool,
    /// The view goes to first or third person.
    pub showoff_on_pov_change: fn(&mut Game<'_>, bool),
    /// An actor starts to draw their weapon.
    pub showoff_begin_unholster: fn(&mut Game<'_>, FormId),
    /// MessageBoxExAlt's callback once its box is answered, each frame.
    pub run_box_callback: fn(&mut Game<'_>),
    /// kNVSE's AnimGroupOverride folders, each frame.
    pub anim_folders_tick: fn(&mut Game<'_>),
    /// A quest starts or stops.
    pub quest_event: fn(&mut Game<'_>, FormId, bool),
    /// The corner message's end and the weapon changes due, each frame.
    pub hud_tick: fn(&mut Game<'_>),
    /// ITR's alert timers and watched tile values, each frame.
    pub itr_tick: fn(&mut Game<'_>),
    /// A cell is loaded: the references first seen, and those there before.
    pub jg8_loaded: fn(&mut Game<'_>, &[FormId], Option<BTreeSet<FormId>>),
    /// JIP LN's auxiliary timers, each frame.
    pub expire_aux_timers: fn(&mut Game<'_>),
    /// SetAnimCurrentTime's calls take effect, each frame.
    pub knvse_tick: fn(&mut Game<'_>),
    /// Lutana's cell enter and exit events, each frame.
    pub lu3_tick: fn(&mut Game<'_>),
    /// ppNVSE's handlers and instances are taken over after a load.
    pub pp_put_session: fn(&mut Game<'_>, PpSession),
    /// ppNVSE's loops, each frame.
    pub run_pp_loops: fn(&mut Game<'_>),
    /// An actor has drawn their weapon.
    pub showoff_on_weapon_unholster: fn(&mut Game<'_>, FormId),
    /// An actor fires a weapon; the number of handlers run.
    pub showoff_on_fire_weapon: fn(&mut Game<'_>, FormId, FormId, bool) -> usize,
    /// An objective is displayed.
    pub showoff_on_display_objective: fn(&mut Game<'_>, FormId, i32),
    /// An objective is completed.
    pub showoff_on_complete_objective: fn(&mut Game<'_>, FormId, i32),
    /// Before a script activates a reference; whether it may.
    pub pre_scripted_activation_allows: fn(&mut Game<'_>, FormId, FormId, bool) -> bool,
    /// An item is added to an inventory.
    pub showoff_on_add: fn(&mut Game<'_>, FormId, FormId, Option<FormId>),
    /// CacheUI's loops, tile scripts and typewriter animations, each frame.
    pub small_tick: fn(&mut Game<'_>),
    /// SUP's interpolations and bar values, each frame.
    pub sup7_tick: fn(&mut Game<'_>),
    /// The moon's fade, DeferRefUpdate3D and the queued console command, each frame.
    pub vheyes_tick: fn(&mut Game<'_>),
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
    perk_event: |g, perk, gained, before, after| g.perk_event(perk, gained, before, after),
    av_event: |g, actor, code, old, new| g.av_event(actor, code, old, new),
    queue_corner_message: |g, text, icon, seconds| g.queue_corner_message(text, icon, seconds),
    itr_key_gestures: |g| g.itr_key_gestures(),
    itr_queue_casino_ban: |g, casino| g.itr_queue_casino_ban(casino),
    itr_menu: |g, actor, choices| g.itr_menu(actor, choices),
    jg8_fire: |g, ev, keys, args| g.jg8_fire(ev, keys, args),
    jg8_actor_value: |g, actor, code, old, new| g.jg8_actor_value(actor, code, old, new),
    jg8_npc_response: |g, speaker, info, index, response| g.jg8_npc_response(speaker, info, index, response),
    jg8_crosshair: |g, r| g.jg8_crosshair(r),
    jg8_keyboard_selection: |g, menu| g.jg8_keyboard_selection(menu),
    jg_event: |g, ev, subject| g.jg_event(ev, subject),
    pre_activate_inventory_item_alt: |g, actor, item, key, flag| g.pre_activate_inventory_item_alt(actor, item, key, flag),
    showoff_on_pov_change: |g, first_person| g.showoff_on_pov_change(first_person),
    showoff_begin_unholster: |g, actor| g.showoff_begin_unholster(actor),
    run_box_callback: |g| g.run_box_callback(),
    anim_folders_tick: |g| g.anim_folders_tick(),
    quest_event: |g, quest, started| g.quest_event(quest, started),
    hud_tick: |g| g.hud_tick(),
    itr_tick: |g| g.itr_tick(),
    jg8_loaded: |g, first_seen, before| g.jg8_loaded(first_seen, before),
    expire_aux_timers: |g| g.expire_aux_timers(),
    knvse_tick: |g| g.knvse_tick(),
    lu3_tick: |g| g.lu3_tick(),
    pp_put_session: |g, session| g.pp_put_session(session),
    run_pp_loops: |g| g.run_pp_loops(),
    showoff_on_weapon_unholster: |g, actor| g.showoff_on_weapon_unholster(actor),
    showoff_on_fire_weapon: |g, actor, weapon, dedup| g.showoff_on_fire_weapon(actor, weapon, dedup),
    showoff_on_display_objective: |g, quest, index| g.showoff_on_display_objective(quest, index),
    showoff_on_complete_objective: |g, quest, index| g.showoff_on_complete_objective(quest, index),
    pre_scripted_activation_allows: |g, actor, target, run_block| g.pre_scripted_activation_allows(actor, target, run_block),
    showoff_on_add: |g, to, item, world_ref| g.showoff_on_add(to, item, world_ref),
    small_tick: |g| g.small_tick(),
    sup7_tick: |g| g.sup7_tick(),
    vheyes_tick: |g| g.vheyes_tick(),
};

#[cfg(test)]
#[path = "ext_calls_tests.rs"]
mod tests;
