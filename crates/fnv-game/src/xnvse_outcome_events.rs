//! xNVSE's lock, terminal and repair events (docs/spec-notes/ext-events.md §2.1, #9045):
//! `OnLockpickSuccess`, `OnLockpickBroken`, `OnLockBroken`, `OnTerminalHacked`,
//! `OnTerminalHackFailed` and `OnRepair`.
//!
//! [documented: NVSE Event Handling] these events give no first argument: the lock events
//! and the terminal events pass the object, `OnRepair` the repaired inventory item, the
//! repairer and the repair kind (0 normal, 1 vendor). As with `OnApplyIMOD`
//! (`Game::apply_image_modifier`), the handler's arguments start with what is given, so a handler
//! takes `{ref rObject}` for a lock or terminal and `{ref rItem, ref rRepairer, int iKind}`
//! for a repair [design].
//!
//! Where they fire from: `crate::lockpick::{opened, broke, pin_broke}`,
//! `crate::terminal::hacked`, and the two repairs of nvf-play (the Pip-Boy's and a vendor's),
//! which call [`Game::repaired`].

use crate::Game;
use fnv_script::vm::XVal;
use fnv_sim::FormId;

/// The repair kinds `OnRepair` passes [documented: NVSE Event Handling].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepairKind {
    /// The player's own repair (the Pip-Boy's).
    Normal = 0,
    /// A vendor's repair services.
    Vendor = 1,
}

impl Game<'_> {
    /// Fire one of the lock or terminal events for `object`, when a handler waits for it.
    pub(crate) fn object_event(&mut self, event: &str, object: FormId) {
        if self.handled(&event.to_ascii_lowercase()) {
            self.dispatch_event(event, vec![XVal::Ref(object.0)], None);
        }
    }

    /// An item in `owner`'s inventory was repaired by `repairer`: `OnRepair`. The item
    /// has no reference of its own, so the handler gets the extender's inventory
    /// reference for it, as the ShowOff inventory events do [design: `Game::temp_ref`].
    pub fn repaired(&mut self, owner: FormId, item: FormId, repairer: FormId, kind: RepairKind) {
        if !self.handled("onrepair") {
            return;
        }
        let inv_ref = self.temp_ref(owner, item);
        self.dispatch_event("OnRepair", vec![XVal::Ref(inv_ref.0), XVal::Ref(repairer.0), XVal::Num(f64::from(kind as u8))], None);
    }
}

#[cfg(test)]
#[path = "xnvse_outcome_events_tests.rs"]
mod tests;
