//! Cosmetic outfits (#9876): with the switch `cosmetic-outfits` on (off by default), the key
//! `cosmetic-outfit-key` (C at first) on a piece of apparel in the Pip-Boy's list has the
//! player drawn wearing it. What is worn
//! stays worn: its protection, weight, wear, effects and disguise are the equipped items'
//! alone. Not in the original [design].
//!
//! - The choice ([`Cosmetics::items`]) is kept with the save, and holds at most one item to
//!   a body slot: a new choice takes the place of those it shares a slot with.
//! - Only what the player carries is shown; an item given away shows again once carried.
//! - A chosen piece is drawn in place of the worn pieces it shares a slot with ([`dress`]).
//!   The Pip-Boy and its glove (non-playable items) are always drawn.
//! - Co-op sends the drawn outfit beside the worn one (`nvf_coop::outfit`).

use bevy::prelude::*;
use fnv_actor::resolve::slot;
use fnv_sim::forms::ItemKind;
use fnv_sim::FormId;
use fnv_util::words::{tr, trf};

use super::{Page, PipBoy};
use crate::bindings::{key_name, Bindings, Control};
use crate::menu::model::{Mode, Row, Side};
use crate::menu::ActiveMenu;
use crate::save::SaveHook;
use crate::sim::SimState;

/// The settings row.
pub const SETTING_KEY: &str = "cosmetic-outfits";
/// The row of the key that shows or stops showing the selected piece.
pub const KEY_SETTING: &str = "cosmetic-outfit-key";
/// The keys it can be, the first the default: letters the ITEMS page has no use for, nor
/// presses for a controller (`crate::pad::menu_buttons`) [design].
pub const KEYS: [KeyCode; 16] = [
    KeyCode::KeyC,
    KeyCode::KeyB,
    KeyCode::KeyG,
    KeyCode::KeyI,
    KeyCode::KeyJ,
    KeyCode::KeyK,
    KeyCode::KeyL,
    KeyCode::KeyM,
    KeyCode::KeyN,
    KeyCode::KeyO,
    KeyCode::KeyP,
    KeyCode::KeyT,
    KeyCode::KeyU,
    KeyCode::KeyV,
    KeyCode::KeyY,
    KeyCode::KeyZ,
];
/// The controls that act with the Pip-Boy open: the key cannot be one of theirs.
const OPEN_CONTROLS: [Control; 16] = [
    Control::MenuMode,
    Control::PipBoyGlance,
    Control::PipBoyStats,
    Control::PipBoyItems,
    Control::PipBoyData,
    Control::OpenLocalMap,
    Control::OpenWorldMap,
    Control::OpenQuests,
    Control::OpenRadio,
    Control::RadioVolumeUp,
    Control::RadioVolumeDown,
    Control::SkipRadioSong,
    Control::VoicePushToTalk,
    Control::Chat,
    Control::Console,
    Control::Screenshot,
];

/// The switch, its key, and the apparel chosen to be drawn.
#[derive(Resource, Debug, Clone, PartialEq)]
pub struct Cosmetics {
    pub on: bool,
    /// One of [`KEYS`].
    pub key: KeyCode,
    pub items: Vec<FormId>,
}

impl Default for Cosmetics {
    fn default() -> Self {
        Cosmetics { on: false, key: KEYS[0], items: Vec::new() }
    }
}

impl Cosmetics {
    /// Show `item`, in place of the choices it shares a slot with, or stop showing it.
    /// Whether it is shown now.
    pub fn toggle(&mut self, item: FormId, slots: impl Fn(FormId) -> u32) -> bool {
        if let Some(i) = self.items.iter().position(|&c| c == item) {
            self.items.remove(i);
            return false;
        }
        let mine = slots(item);
        if mine == 0 {
            return false;
        }
        self.items.retain(|&c| slots(c) & mine == 0);
        self.items.push(item);
        true
    }

    /// The chosen items the player carries; none with the switch off.
    pub fn shown(&self, world: &fnv_sim::World<'_>) -> Vec<FormId> {
        if !self.on || self.items.is_empty() {
            return Vec::new();
        }
        let Some(inv) = world.peek(FormId::PLAYER_REF).and_then(|s| s.inventory.as_ref()) else { return Vec::new() };
        self.items.iter().copied().filter(|&i| inv.count(i) > 0).collect()
    }

    /// What the player is drawn wearing over `worn`; `None` when nothing is shown.
    pub fn outfit(&self, world: &fnv_sim::World<'_>, worn: &[FormId]) -> Option<Vec<FormId>> {
        let shown = self.shown(world);
        (!shown.is_empty()).then(|| dress(worn, &shown, |i| world.effective_slots(i).unwrap_or(0), |i| world.effective_non_playable(i)))
    }
}

/// `worn` with the `shown` pieces in place of those they share a body slot with. `fixed`
/// pieces (the Pip-Boy, its glove) stay. A piece that would take off a suit covering the
/// body without covering it itself (a hat over a suit with a helmet of its own) is left
/// out, or the body would be drawn bare [design].
pub fn dress(worn: &[FormId], shown: &[FormId], slots: impl Fn(FormId) -> u32, fixed: impl Fn(FormId) -> bool) -> Vec<FormId> {
    let body = shown.iter().any(|&s| slots(s) & slot::UPPER_BODY != 0);
    let bares = |s: FormId| worn.iter().any(|&w| w != s && !fixed(w) && slots(w) & slot::UPPER_BODY != 0 && slots(w) & slots(s) != 0);
    let drawn: Vec<FormId> = shown.iter().copied().filter(|&s| body || !bares(s)).collect();
    let covered = drawn.iter().fold(0, |acc, &s| acc | slots(s));
    let kept = worn.iter().copied().filter(|&w| !drawn.contains(&w) && (fixed(w) || slots(w) & covered == 0));
    kept.chain(drawn.iter().copied()).collect()
}

/// Whether `row` can be shown: a piece of apparel.
pub fn can_show(row: &Row) -> bool {
    row.folder.is_none() && row.kind == Some(ItemKind::Armor)
}

/// The key's hint for the selected row, with the switch on.
pub(super) fn hint(cosmetics: Option<&Cosmetics>, row: Option<&Row>) -> Option<super::frame::Hint> {
    let c = cosmetics.filter(|c| c.on)?;
    let r = row.filter(|r| can_show(r))?;
    let key = crate::pad::hint(&[c.key], crate::pad::at_menu(fnv_game::game::menus::INVENTORY));
    Some(super::frame::Hint::new(if r.look { tr("Hide look") } else { tr("Show look") }, key, false))
}

/// [`Cosmetics::key`] on the ITEMS page: the selected (or pointed at) piece of apparel.
#[allow(clippy::too_many_arguments)]
pub(super) fn keys(
    keys: crate::pad::PageKeys,
    pip: Res<PipBoy>,
    (repair, modding): (Res<super::repair::PipRepair>, Res<super::item_mod::PipItemMod>),
    hold: Res<super::hotkey_panel::HotkeyHold>,
    taken: Res<super::KeysTaken>,
    active: Res<ActiveMenu>,
    sim: Option<Res<SimState>>,
    mut aid: ResMut<super::PipBoyAid>,
    mut cosmetics: ResMut<Cosmetics>,
) {
    let aided = aid.look && std::mem::take(&mut aid.look);
    if !cosmetics.on || !pip.open() || pip.page != Page::Items || taken.taken() || repair.is_open() || modding.is_open() || hold.slot.is_some() {
        return;
    }
    if !aided && !keys.snapshot().just_pressed(cosmetics.key) {
        return;
    }
    let (Some(sim), Some(m)) = (sim, active.0.as_ref().filter(|m| m.mode == Mode::Inventory && m.quantity.is_none())) else { return };
    let Some(r) = m.selected_row(Side::Player).filter(|r| can_show(r)) else { return };
    let shown = cosmetics.toggle(r.item, |i| sim.world.effective_slots(i).unwrap_or(0));
    info!("cosmetic outfit: {} ({}) {}", r.name, r.item, if shown { "shown" } else { "not shown" });
}

/// Mark the list's shown rows ([`Row::look`]), which draws the page again when one changes.
pub(super) fn mark(cosmetics: Res<Cosmetics>, mut active: ResMut<ActiveMenu>) {
    let look = |r: &Row| cosmetics.on && can_show(r) && cosmetics.items.contains(&r.item);
    let stale = active.0.as_ref().is_some_and(|m| m.mode == Mode::Inventory && m.list(Side::Player).rows.iter().any(|r| r.look != look(r)));
    if !stale {
        return;
    }
    if let Some(m) = active.0.as_mut() {
        for r in &mut m.lists[Side::Player as usize].rows {
            r.look = look(r);
        }
    }
}

/// Forget the choice (a game about to be loaded).
pub(crate) fn clear(world: &mut World) {
    if let Some(mut c) = world.get_resource_mut::<Cosmetics>() {
        c.items.clear();
    }
}

/// The choice in a save, by FormID; a game loaded without one starts with none.
pub const SAVE_HOOK: SaveHook = SaveHook {
    key: "cosmetic_outfit",
    save: |w| {
        let items: Vec<u32> = w.get_resource::<Cosmetics>()?.items.iter().map(|i| i.0).collect();
        Some(serde_json::Value::from(items))
    },
    load: |w, v| {
        let items: Vec<u32> = serde_json::from_value(v.clone()).unwrap_or_default();
        if let Some(mut c) = w.get_resource_mut::<Cosmetics>() {
            c.items = items.into_iter().map(FormId).collect();
        }
    },
    remap: Some(|v, r| {
        if let Some(a) = v.as_array_mut() {
            *a = a.iter().filter_map(|i| i.as_u64()).filter_map(|i| r.map(i as u32)).map(serde_json::Value::from).collect();
        }
    }),
};

/// Take the key of this name; false: not one of [`KEYS`].
fn take_key(w: &mut World, name: &str) -> bool {
    let Some(k) = KEYS.into_iter().find(|k| key_name(*k).is_some_and(|n| n.eq_ignore_ascii_case(name.trim()))) else { return false };
    w.resource_mut::<Cosmetics>().key = k;
    true
}

fn key_now(w: &World) -> String {
    key_name(w.resource::<Cosmetics>().key).unwrap_or_default().to_string()
}

/// Why the key of this name is out of reach: a control that acts in the Pip-Boy has it.
fn key_unavailable(w: &World, name: &str) -> Option<String> {
    let b = w.get_resource::<Bindings>()?;
    let c = OPEN_CONTROLS.into_iter().find(|&c| b.get(c).key.and_then(key_name) == Some(name))?;
    Some(trf("Used by {control} in Controls.", &[("control", &tr(crate::bindings::label(c)))]))
}

pub(super) fn setup(app: &mut App) {
    app.init_resource::<Cosmetics>();
    crate::save::add_save_hook(app, SAVE_HOOK);
    crate::settings::add_setting(
        app,
        crate::settings::Setting {
            key: SETTING_KEY,
            group: crate::pause::GROUP_MENUS,
            label: "Cosmetic outfits",
            note: "On: the key below on apparel in the Pip-Boy shows it on you while what you wear keeps its effects. Co-op players see it too. Not in the original.",
            switches: "",
            get: |w| w.resource::<Cosmetics>().on,
            set: |w, on| w.resource_mut::<Cosmetics>().on = on,
            slider: None,
        },
    );
    crate::settings::add_choice_list(
        app,
        crate::settings::Setting {
            key: KEY_SETTING,
            group: crate::pause::GROUP_MENUS,
            label: "Cosmetic outfit key",
            note: "The key that shows or hides the selected apparel's look in the Pip-Boy. Only keys the Pip-Boy does not use are listed.",
            switches: "",
            get: |_| false,
            set: |_, _| {},
            slider: None,
        },
        crate::settings::ChoiceList {
            names: |_| KEYS.iter().filter_map(|k| key_name(*k)).map(String::from).collect(),
            chosen: key_now,
            pick: take_key,
            save: key_now,
            load: take_key,
            ask_keep: false,
        },
    );
    crate::settings::set_choice_unavailable(app, KEY_SETTING, key_unavailable);
}

#[cfg(test)]
mod tests {
    use super::*;

    const ARMOUR: FormId = FormId(1);
    const HELMET: FormId = FormId(2);
    const SUIT: FormId = FormId(3);
    const COAT: FormId = FormId(4);
    const HAT: FormId = FormId(5);
    const PIPBOY: FormId = FormId(6);

    fn slots(i: FormId) -> u32 {
        match i {
            ARMOUR | COAT => slot::UPPER_BODY,
            HELMET | HAT => slot::HAIR | slot::HAT,
            SUIT => slot::UPPER_BODY | slot::HAIR | slot::HAT | slot::PIPBOY,
            PIPBOY => slot::PIPBOY,
            _ => 0,
        }
    }

    fn drawn(worn: &[FormId], shown: &[FormId]) -> Vec<FormId> {
        dress(worn, shown, slots, |i| i == PIPBOY)
    }

    #[test]
    fn a_shown_piece_replaces_only_what_shares_its_slots() {
        let worn = [ARMOUR, HELMET, PIPBOY];
        assert_eq!(drawn(&worn, &[COAT]), [HELMET, PIPBOY, COAT]);
        assert_eq!(drawn(&worn, &[HAT]), [ARMOUR, PIPBOY, HAT]);
        assert_eq!(drawn(&worn, &[COAT, HAT]), [PIPBOY, COAT, HAT]);
        assert_eq!(drawn(&worn, &[ARMOUR]), [HELMET, PIPBOY, ARMOUR], "what is worn already is drawn once");
        assert_eq!(drawn(&[], &[COAT]), [COAT]);
        assert_eq!(drawn(&worn, &[]), worn);
    }

    #[test]
    fn the_pipboy_stays_under_a_suit_that_covers_its_slot() {
        assert_eq!(drawn(&[ARMOUR, PIPBOY], &[SUIT]), [PIPBOY, SUIT]);
    }

    #[test]
    fn a_hat_never_bares_the_body_of_a_worn_suit() {
        assert_eq!(drawn(&[SUIT, PIPBOY], &[HAT]), [SUIT, PIPBOY]);
        assert_eq!(drawn(&[SUIT, PIPBOY], &[HAT, COAT]), [PIPBOY, HAT, COAT]);
    }

    #[test]
    fn a_choice_takes_the_place_of_those_on_its_slots_and_toggles_off() {
        let mut c = Cosmetics::default();
        assert!(c.toggle(COAT, slots));
        assert!(c.toggle(HAT, slots));
        assert_eq!(c.items, [COAT, HAT]);
        assert!(c.toggle(SUIT, slots));
        assert_eq!(c.items, [SUIT]);
        assert!(!c.toggle(SUIT, slots));
        assert!(c.items.is_empty());
        assert!(!c.toggle(FormId(9), slots), "an item with no body slot cannot be shown");
        assert!(c.items.is_empty());
    }

    #[test]
    fn the_choice_is_saved_and_a_game_without_one_clears_it() {
        let mut w = World::new();
        w.insert_resource(Cosmetics { on: true, key: KeyCode::KeyG, items: vec![COAT, HAT] });
        let v = (SAVE_HOOK.save)(&w).unwrap();
        w.resource_mut::<Cosmetics>().items.clear();
        (SAVE_HOOK.load)(&mut w, &v);
        assert_eq!(*w.resource::<Cosmetics>(), Cosmetics { on: true, key: KeyCode::KeyG, items: vec![COAT, HAT] });
        (SAVE_HOOK.load)(&mut w, &serde_json::Value::Null);
        assert_eq!(*w.resource::<Cosmetics>(), Cosmetics { on: true, key: KeyCode::KeyG, items: vec![] }, "the switch and the key are the player's settings");
    }

    #[test]
    fn the_key_is_one_of_the_listed_free_ones() {
        let mut w = World::new();
        w.init_resource::<Cosmetics>();
        assert_eq!(key_now(&w), "C");
        assert!(take_key(&mut w, "g"));
        assert_eq!((w.resource::<Cosmetics>().key, key_now(&w)), (KeyCode::KeyG, "G".to_string()));
        for no in ["E", "Tab", "", "nonsense"] {
            assert!(!take_key(&mut w, no), "{no:?}");
        }
        assert_eq!(key_now(&w), "G", "a refused name changes nothing");
        let at = crate::pad::at_menu(fnv_game::game::menus::INVENTORY);
        for k in KEYS {
            assert!(key_name(k).is_some(), "{k:?} has a name to list");
            assert_eq!(crate::pad::button_for(k, at), None, "{k:?}: a controller's button presses it in the list");
        }
    }

    #[test]
    fn a_key_of_a_control_that_acts_in_the_pipboy_is_out_of_reach() {
        let mut w = World::new();
        assert_eq!(key_unavailable(&w, "B"), None, "no bindings, nothing taken");
        w.init_resource::<Bindings>();
        assert_eq!(key_unavailable(&w, "B").as_deref(), Some("Used by Voice: Push to Talk in Controls."));
        assert!(key_unavailable(&w, "Y").is_some(), "co-op Chat");
        assert_eq!(key_unavailable(&w, "C"), None);
        assert_eq!(key_unavailable(&w, "Z"), None, "Grab does nothing with the Pip-Boy open");
    }
}
