//! Co-op: what an item's pickup does to the host's story, whichever player took it (#6105)
//! [design].
//!
//! An item's script can move a story when a player gets it (an `OnAdd` block that adds a
//! note, counts a quest variable, sets a stage or an objective: the Hidden Valley patrol
//! holotapes, SCPT 0x0015D9D3 to 0x0015D9D5). With per-player loot a guest's take runs that
//! block in the guest's game only, and the host's story pages then overwrite what it wrote
//! (`crate::coop::HostStory`), so the host's quest never counted it. The host therefore runs
//! the block's story half itself when a guest takes such an item ([`Game::guest_took`]).
//!
//! **Which items** ([`Game::story_item`]) is read from the script: an `OnAdd` block that
//! writes a quest's variable or calls one of [`STORY_CALLS`]. An `OnAdd` block with an
//! extender statement (`let`, `eval`, a loop) or bytes the decoder cannot read is left out:
//! what such a statement does cannot be told here, and it stays the taker's own as before.
//!
//! **The two halves.** One block often does both: it moves the story and it acts on the
//! player who got the item. Each statement of the block belongs to one half ([`StoryRun`]):
//! - *the world's*: [`STORY_CALLS`], a write to a global or to another script's variable,
//!   `ShowMap` (the host's map is the session's, docs/design/coop-shared-progress.md §2),
//!   and a call on a named thing that is not the player (`SomeREF.Enable`). The last goes
//!   with the story because such scripts note in the quest that the thing was done: Sunset
//!   Sarsaparilla's star cap (SCPT 0x00169E13) brings people in and marks the quest, and with
//!   the mark alone they would never come;
//! - *the taker's*: every other call (on the player, or on nothing: `RemoveMe`,
//!   `ShowMessage`, `AddAchievement`, `player.AddItem`).
//!
//! Conditions and the script's own variables run in both. A guest's take runs the world's
//! half here, with variables of its own for the run; the taker's half ran in the guest's own
//! game. When the host's own player later takes its copy, that run is the taker's half alone.
//! A stage it sets runs its result script whole, as any stage the host sets does.
//!
//! **Once.** [`Game::coop_story_counted`] keeps, by where the item lay (the loose reference,
//! or the container or body) and the item, how many units of the host's own copy have been
//! counted for guests. A take counts only while the host's copy still holds an uncounted
//! unit, so a second player's copy of the same item, a guest that comes back and takes its
//! copy again, and an item the host took first count nothing. It is saved with the quests
//! it moved ([`crate::game::GameSnapshot::coop_story_counted`]). Several units of one stack taken at
//! once run the script once, as the host's own take of a stack does. What a guest puts into
//! the host's world (a dropped item, a put into a shared container) is counted already
//! ([`Game::guest_put`]): the host taking it up runs the taker's half alone.
//!
//! **Not covered.** A condition that asks about the player (`player.GetItemCount`,
//! `player.GetInCell`) asks the host's player. An item the host's player put back into a
//! container, or that came back with the container's reset, is told from the first only by
//! the count.

use crate::functions;
use crate::game::{event, Game};
use fnv_script::ir::Stmt;
use fnv_script::unit::RefSlot;
use fnv_script::vm::Value;
use fnv_sim::FormId;
use std::collections::BTreeSet;
use std::sync::Arc;

/// The functions that move the story (`crate::functions`): AddNote, RemoveNote, SetStage,
/// SetObjectiveCompleted, SetObjectiveDisplayed, CompleteAllObjectives, CompleteQuest,
/// StartQuest, StopQuest and ResetQuest. RemoveNote is AddNote's pair: a script swaps one
/// note for another.
const STORY_CALLS: [u16; 10] = [0x117C, 0x117D, 0x1039, 0x11A2, 0x11A3, 0x11AD, 0x1071, 0x1036, 0x1037, 0x11DB];
/// ShowMap: of the world's half, but no story of its own (module notes).
const SHOW_MAP: u16 = 0x1055;

/// One half of an item's `OnAdd` block being run (module notes).
#[derive(Debug, Clone)]
pub(crate) struct StoryRun {
    /// The item script's key (`Compiled::shared_key`).
    pub unit: Arc<str>,
    /// The nesting depth the block runs at: a script it starts (a stage's) runs whole.
    pub depth: u32,
    /// The world's half (else the taker's).
    pub world: bool,
    /// The functions the block calls as statements; one it only asks in an expression is
    /// a question and answers in both halves.
    pub calls: BTreeSet<u16>,
}

impl Game<'_> {
    /// `item`'s script and the functions its `OnAdd` blocks call, when they move the story
    /// (module notes).
    fn story_script(&self, item: FormId) -> Option<(FormId, BTreeSet<u16>)> {
        let script = self.data.script_of_base(item)?;
        let unit = self.data.enabled_script(script)?;
        let (mut story, mut unclear, mut calls) = (false, false, BTreeSet::new());
        unit.program.walk_event(event::ON_ADD, &mut |s| match s {
            Stmt::Set { target, .. } => {
                if let Some(RefSlot::Form(f)) = target.on.and_then(|r| unit.unit.slot(r)) {
                    story |= self.data.quests.contains_key(&FormId(f));
                }
            }
            Stmt::Call { call } => {
                story |= STORY_CALLS.contains(&call.opcode);
                calls.insert(call.opcode);
            }
            Stmt::Let { .. } | Stmt::Eval { .. } | Stmt::While { .. } | Stmt::ForEach { .. } | Stmt::GoToExpr { .. } | Stmt::Raw { .. } => unclear = true,
            _ => {}
        });
        (story && !unclear).then_some((script, calls))
    }

    /// Whether getting `item` moves the story (module notes).
    pub fn story_item(&self, item: FormId) -> bool {
        self.story_script(item).is_some()
    }

    /// How many of `item` the host's copy holds at `source`: the item lying there itself, or
    /// what the container or body holds. `None`: a holder that is gone.
    fn story_held(&mut self, source: FormId, item: FormId) -> Option<i32> {
        if functions::base_of(self, source) == Some(item) {
            // A placed item nobody touched has no state yet.
            let _ = self.world.get(source);
            return Some(self.world.peek(source).filter(|s| !s.deleted()).map_or(0, |s| s.count.max(1)));
        }
        if self.world.peek(source).is_some_and(|s| s.deleted()) {
            return None;
        }
        self.world.item_count(source, item).ok()
    }

    fn set_story_counted(&mut self, source: FormId, item: FormId, n: i32) {
        if n > 0 {
            self.coop_story_counted.insert((source, item), n);
        } else {
            self.coop_story_counted.remove(&(source, item));
        }
    }

    /// The host: a guest took `count` of `item` from `source` (the loose reference, or the
    /// container or body that held it), checked by the network side. `gone`: the units left
    /// the host's copy too (shared loot); else the guest took its own. The item's story
    /// half runs here unless it was counted already. `None`: the item moves no story;
    /// else whether it ran.
    pub fn guest_took(&mut self, source: FormId, item: FormId, count: i32, gone: bool) -> Option<bool> {
        let (script, calls) = self.story_script(item)?;
        let count = count.max(1);
        let held = self.story_held(source, item).unwrap_or(0).max(0);
        let counted = self.coop_story_counted.get(&(source, item)).copied().unwrap_or(0);
        let new = if gone {
            // Of the units that left, those counted before.
            let spent = (counted - held).max(0);
            self.set_story_counted(source, item, counted.min(held));
            spent < count
        } else {
            let n = count.min(held - counted);
            if n > 0 {
                self.set_story_counted(source, item, counted + n);
            }
            n > 0
        };
        Some(new && self.run_item_story(item, script, calls))
    }

    /// The host's own player just got `item` (from the loose reference `source`, when it was
    /// one): the taker's half of its script, to be run alone, when a guest's take of the same
    /// units has moved the story already.
    pub(crate) fn story_counted_already(&mut self, item: FormId, source: Option<FormId>) -> Option<StoryRun> {
        if self.coop_story_counted.is_empty() || self.coop_guest {
            return None;
        }
        let from: Vec<(FormId, i32)> = self.coop_story_counted.iter().filter(|((s, i), _)| *i == item && source.is_none_or(|x| x == *s)).map(|((s, _), n)| (*s, *n)).collect();
        let mut spent = false;
        for (s, counted) in from {
            // Not out of a container: an item lying in the world names itself.
            if source.is_none() && functions::base_of(self, s) == Some(item) {
                continue;
            }
            // A holder that is gone holds nothing to count again.
            let Some(held) = self.story_held(s, item) else {
                self.set_story_counted(s, item, 0);
                continue;
            };
            if held < counted {
                self.set_story_counted(s, item, held);
                spent = true;
            }
        }
        if !spent {
            return None;
        }
        let (script, calls) = self.story_script(item)?;
        let unit = self.data.enabled_script(script)?.shared_key().clone();
        Some(StoryRun { unit, depth: self.depth + 1, world: false, calls })
    }

    /// The host: a guest put `count` of `item` into the host's world as `source` (its drop
    /// made here) or into the container `source` (shared loot). The story had these units
    /// when the guest got them.
    pub fn guest_put(&mut self, source: FormId, item: FormId, count: i32) {
        // Drops and bodies that are gone keep no count.
        let world = &self.world;
        self.coop_story_counted.retain(|(s, _), _| !s.is_dynamic() || world.peek(*s).is_some_and(|x| !x.deleted()));
        if count > 0 && self.story_item(item) {
            let n = self.coop_story_counted.entry((source, item)).or_default();
            *n = n.saturating_add(count);
        }
    }

    /// Whether the statement call `opcode` on `on` belongs to the half that is not being run
    /// ([`StoryRun`]), and is left out. `unit` is the running script's key.
    pub(crate) fn story_leaves_out_call(&self, unit: &Arc<str>, opcode: u16, on: Option<Value>) -> bool {
        let Some(run) = self.coop_story_run.as_ref().filter(|r| r.depth == self.depth && r.calls.contains(&opcode) && r.unit == *unit) else { return false };
        let named = on.and_then(Value::as_form).map(FormId).is_some_and(|f| f != FormId::PLAYER_REF && f != FormId::PLAYER_BASE);
        (STORY_CALLS.contains(&opcode) || opcode == SHOW_MAP || named) != run.world
    }

    /// Whether a write to a global or another script's variable is left out: it is the
    /// world's half.
    pub(crate) fn story_leaves_out_write(&self, unit: &Arc<str>) -> bool {
        self.coop_story_run.as_ref().is_some_and(|r| r.depth == self.depth && !r.world && r.unit == *unit)
    }
}
