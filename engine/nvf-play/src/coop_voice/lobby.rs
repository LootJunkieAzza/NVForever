//! The pause menu's Lobby page works the voice chat settings (`crate::lobby`): its buttons
//! are the same rows as the Settings page's (`settings.rs`), so a change on either shows on
//! both and is kept in the settings file the same way. This module is what the page needs
//! of the voice side: a copy of the settings to draw ([`View`]), the buttons ([`VoiceRow`]),
//! the words on them ([`label`]) and what taking one does ([`press`]).
//!
//! Every button steps a row to its next value (a list to the next choice, a volume to the
//! next quarter, wrapping), so the page needs no list or slider of its own [design].

use bevy::prelude::*;
use fnv_util::words::{tr, trf};

use super::talk::TalkMode;
use super::{VoiceChat, VoiceRange};
use crate::coop_mates::SocialMates;
use crate::settings::{self, Settings};

/// The Lobby page's voice buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceRow {
    /// Voice Chat on or off.
    Chat,
    /// Input Device: the next microphone.
    Device,
    Mode,
    /// Mic Volume.
    Mic,
    /// Voice Volume.
    Volume,
    /// Voice Range (the host's rule).
    Range,
    /// Mute or unmute the player with this co-op id (this game only).
    Mute(u8),
}

/// The voice settings as the Lobby page draws them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct View {
    pub enabled: bool,
    pub device: String,
    pub mode: Option<TalkMode>,
    pub mic: f32,
    pub volume: f32,
    pub range: Option<VoiceRange>,
    /// The other players: id, name, muted by this player.
    pub mates: Vec<(u8, String, bool)>,
}

/// The view of `chat` and the players around.
pub fn view(chat: &VoiceChat, mates: Option<&SocialMates>) -> View {
    let mates_of = mates.map(|m| m.mates.iter().map(|p| (p.id, p.name.clone(), chat.muted.contains(&p.id))).collect()).unwrap_or_default();
    View {
        enabled: chat.enabled,
        device: super::settings::chosen(&chat.device, &chat.devices),
        mode: Some(chat.mode),
        mic: chat.mic_volume,
        volume: chat.voice_volume,
        range: Some(chat.range_now()),
        mates: mates_of,
    }
}

/// The buttons shown for `view`: Voice Chat, and while it is on the rest, the rule last
/// (the host's), then a Mute for each other player.
pub fn rows(view: &View) -> Vec<VoiceRow> {
    let mut v = vec![VoiceRow::Chat];
    if view.enabled {
        v.extend([VoiceRow::Device, VoiceRow::Mode, VoiceRow::Mic, VoiceRow::Volume, VoiceRow::Range]);
        v.extend(view.mates.iter().map(|(id, _, _)| VoiceRow::Mute(*id)));
    }
    v
}

fn on_off(on: bool) -> String {
    tr(if on { "On" } else { "Off" }).into()
}

fn percent(v: f32) -> String {
    format!("{:.0}%", v * 100.0)
}

/// The words on a button [design: our own words].
pub fn label(row: VoiceRow, view: &View) -> String {
    match row {
        VoiceRow::Chat => trf("Voice Chat: {state}", &[("state", &on_off(view.enabled))]),
        VoiceRow::Device => trf("Input Device: {name}", &[("name", &view.device)]),
        VoiceRow::Mode => trf("Talk Mode: {mode}", &[("mode", &tr(view.mode.map_or("", TalkMode::name)))]),
        VoiceRow::Mic => trf("Mic Volume: {value}", &[("value", &percent(view.mic))]),
        VoiceRow::Volume => trf("Voice Volume: {value}", &[("value", &percent(view.volume))]),
        VoiceRow::Range => trf("Voice Range: {range}", &[("range", &tr(view.range.map_or("", VoiceRange::name)))]),
        VoiceRow::Mute(id) => {
            let (name, muted) = view.mates.iter().find(|(i, _, _)| *i == id).map(|(_, n, m)| (n.as_str(), *m)).unwrap_or(("", false));
            trf("Mute {name}: {state}", &[("name", &name), ("state", &on_off(muted))])
        }
    }
}

/// The next of the quarters 0, 25, 50, 75 and 100 % after `v`, wrapping to 0.
fn next_quarter(v: f32) -> f32 {
    [0.0, 0.25, 0.5, 0.75, 1.0].into_iter().find(|q| *q > v + 0.01).unwrap_or(0.0)
}

fn row_of(world: &World, key: &str) -> Option<usize> {
    world.get_resource::<Settings>().and_then(|s| s.index(key))
}

/// The next of `names` after `now`, wrapping.
fn next_name<'a>(names: &'a [String], now: &str) -> Option<&'a str> {
    let i = names.iter().position(|n| n == now)?;
    names.get((i + 1) % names.len()).map(String::as_str)
}

/// Takes a button: steps its row, through the settings (kept in the settings file) when
/// the row is there, else on the resource alone. Voice Range is the host's: a guest's
/// press changes nothing (its row is greyed there).
pub fn press(world: &mut World, row: VoiceRow) {
    match row {
        VoiceRow::Chat => match row_of(world, "coop-voice") {
            Some(i) => {
                settings::flip(world, i);
            }
            None => {
                let mut c = world.resource_mut::<VoiceChat>();
                c.enabled = !c.enabled;
            }
        },
        VoiceRow::Device => {
            let (names, now) = {
                let c = world.resource::<VoiceChat>();
                let names = c.devices.clone();
                let now = super::settings::chosen(&c.device, &c.devices);
                (names, now)
            };
            if let (Some(next), Some(i)) = (next_name(&names, &now), row_of(world, "coop-voice-input")) {
                let next = next.to_string();
                settings::pick(world, i, &next);
            }
        }
        VoiceRow::Mode => {
            let now = world.resource::<VoiceChat>().mode;
            let names: Vec<String> = TalkMode::ALL.iter().map(|m| m.name().to_string()).collect();
            if let (Some(next), Some(i)) = (next_name(&names, now.name()), row_of(world, "coop-voice-mode")) {
                let next = next.to_string();
                settings::pick(world, i, &next);
            }
        }
        VoiceRow::Mic => {
            let next = next_quarter(world.resource::<VoiceChat>().mic_volume);
            if let Some(i) = row_of(world, "coop-voice-mic") {
                settings::set_slider(world, i, next);
            }
        }
        VoiceRow::Volume => {
            let next = next_quarter(world.resource::<VoiceChat>().voice_volume);
            if let Some(i) = row_of(world, "coop-voice-volume") {
                settings::set_slider(world, i, next);
            }
        }
        VoiceRow::Range => {
            let now = world.resource::<VoiceChat>().range_now();
            let names: Vec<String> = VoiceRange::ALL.iter().map(|r| r.name().to_string()).collect();
            if let (Some(next), Some(i)) = (next_name(&names, now.name()), row_of(world, "coop-voice-range")) {
                let next = next.to_string();
                settings::pick(world, i, &next);
            }
        }
        VoiceRow::Mute(id) => {
            let muted = world.resource_mut::<VoiceChat>().toggle_mute(id);
            info!("co-op voice: player {id} {}", if muted { "muted" } else { "unmuted" });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat(on: bool) -> VoiceChat {
        VoiceChat { enabled: on, devices: vec!["Mic A".into(), "Mic B".into()], ..default() }
    }

    #[test]
    fn the_rows_follow_the_switch_and_the_players() {
        let mut v = view(&chat(false), None);
        assert_eq!(rows(&v), vec![VoiceRow::Chat]);
        v = view(&chat(true), None);
        assert_eq!(rows(&v).len(), 6);
        v.mates = vec![(2, "Ada".into(), false)];
        assert_eq!(rows(&v).last(), Some(&VoiceRow::Mute(2)));
    }

    #[test]
    fn the_words_say_what_each_row_is_set_to() {
        let mut v = view(&chat(true), None);
        v.mates = vec![(2, "Ada".into(), true)];
        assert_eq!(label(VoiceRow::Chat, &v), "Voice Chat: On");
        assert_eq!(label(VoiceRow::Device, &v), "Input Device: Mic A");
        assert_eq!(label(VoiceRow::Mode, &v), "Talk Mode: Push to Talk");
        assert_eq!(label(VoiceRow::Mic, &v), "Mic Volume: 50%");
        assert_eq!(label(VoiceRow::Volume, &v), "Voice Volume: 100%");
        assert_eq!(label(VoiceRow::Range, &v), "Voice Range: Normal");
        assert_eq!(label(VoiceRow::Mute(2), &v), "Mute Ada: On");
    }

    #[test]
    fn volumes_step_by_quarters_and_wrap() {
        assert_eq!(next_quarter(0.0), 0.25);
        assert_eq!(next_quarter(0.5), 0.75);
        assert_eq!(next_quarter(1.0), 0.0);
        assert_eq!(next_quarter(0.6), 0.75);
    }

    #[test]
    fn lists_step_to_the_next_name_and_wrap() {
        let names: Vec<String> = vec!["a".into(), "b".into()];
        assert_eq!(next_name(&names, "a"), Some("b"));
        assert_eq!(next_name(&names, "b"), Some("a"));
        assert_eq!(next_name(&names, "zzz"), None);
    }

    #[test]
    fn mute_toggles_without_the_settings_page() {
        let mut w = World::new();
        w.insert_resource(chat(true));
        press(&mut w, VoiceRow::Mute(3));
        assert!(w.resource::<VoiceChat>().muted.contains(&3));
        press(&mut w, VoiceRow::Mute(3));
        assert!(!w.resource::<VoiceChat>().muted.contains(&3));
        // Voice Chat falls back to the resource when there is no settings page.
        press(&mut w, VoiceRow::Chat);
        assert!(!w.resource::<VoiceChat>().enabled);
    }
}
