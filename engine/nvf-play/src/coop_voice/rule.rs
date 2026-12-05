//! The host's Voice Range rule reaches every guest: the host tells it on the co-op
//! connection's actions (`crate::coop_tables`, [`game::VOICE_RULE`], one byte, the range's
//! place in [`VoiceRange::ALL`]) when it changes and every [`AGAIN`] seconds after, so a
//! player who joins late has it. A guest takes it from the host only, and its own Voice Range
//! row is greyed while it is in a session [design].

use bevy::prelude::*;

use super::{VoiceChat, VoiceRange};
use crate::coop_tables::{game, Tables, R, W};

/// Seconds between two tellings of an unchanged rule [design].
const AGAIN: f32 = 2.0;
/// The host's player id in a session.
const HOST: u8 = 0;

pub fn encode(range: VoiceRange) -> Vec<u8> {
    let i = VoiceRange::ALL.iter().position(|r| *r == range).unwrap_or(1) as u8;
    let mut w = W::default();
    w.u8(i);
    w.0
}

/// The rule in a blob; `None` for one that is not one (too short, or a place past the
/// list).
pub fn decode(blob: &[u8]) -> Option<VoiceRange> {
    let i = R(blob).u8()?;
    VoiceRange::ALL.get(i as usize).copied()
}

#[derive(Default)]
struct Told {
    range: Option<VoiceRange>,
    at: f32,
}

fn sync(time: Res<Time<Real>>, tables: Option<ResMut<Tables>>, mut chat: ResMut<VoiceChat>, mut told: Local<Told>) {
    let Some(mut tables) = tables else { return };
    if !tables.on {
        told.range = None;
        if chat.host_range.is_some() {
            chat.host_range = None;
        }
        return;
    }
    let now = time.elapsed_secs();
    if tables.host {
        if told.range != Some(chat.range) || now - told.at >= AGAIN {
            tables.send(game::EVERYONE, game::VOICE_RULE, encode(chat.range));
            told.range = Some(chat.range);
            told.at = now;
        }
        // Nobody else's rule counts on the host.
        tables.take_actions(game::VOICE_RULE);
        return;
    }
    for (from, _, blob) in tables.take_actions(game::VOICE_RULE) {
        if from != HOST {
            continue;
        }
        if let Some(r) = decode(&blob) {
            if chat.host_range != Some(r) {
                info!("co-op voice: the host's voice range is {} ({:.0} units)", r.name(), r.units());
                chat.host_range = Some(r);
            }
        }
    }
}

/// The Voice Range row is the host's to change: greyed in a session on a guest's game.
pub fn disabled(w: &World) -> Option<&'static str> {
    let t = w.get_resource::<Tables>()?;
    (t.on && !t.host).then_some("Only the host's rule counts.")
}

pub fn build(app: &mut App) {
    app.add_systems(Update, sync.in_set(crate::PlaySet::Ui));
    crate::settings::set_disabled_status(app, "coop-voice-range", disabled);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_range_round_trips_and_nonsense_is_refused() {
        for r in VoiceRange::ALL {
            assert_eq!(decode(&encode(r)), Some(r));
        }
        assert_eq!(decode(&[]), None);
        assert_eq!(decode(&[9]), None);
    }

    fn app(host: bool) -> App {
        let mut app = App::new();
        app.init_resource::<Time<Real>>().insert_resource(Tables { on: true, host, me: Some(if host { 0 } else { 1 }), ..default() }).insert_resource(VoiceChat::default());
        app.add_systems(Update, sync);
        app
    }

    #[test]
    fn the_host_tells_its_rule_and_a_guest_takes_it_from_the_host_only() {
        let mut host = app(true);
        host.world_mut().resource_mut::<VoiceChat>().range = VoiceRange::Far;
        host.update();
        let sent = host.world().resource::<Tables>().actions_out.clone();
        assert_eq!(sent.len(), 1);
        assert_eq!((sent[0].0, sent[0].1), (game::EVERYONE, game::VOICE_RULE));
        // Unchanged and soon after: not told again.
        host.world_mut().resource_mut::<Tables>().actions_out.clear();
        host.update();
        assert!(host.world().resource::<Tables>().actions_out.is_empty());

        let mut guest = app(false);
        // A guest's claim is ignored, the host's taken.
        guest.world_mut().resource_mut::<Tables>().actions_in.push((2, game::EVERYONE, game::VOICE_RULE, encode(VoiceRange::Short)));
        guest.update();
        assert_eq!(guest.world().resource::<VoiceChat>().range_now(), VoiceRange::Normal);
        guest.world_mut().resource_mut::<Tables>().actions_in.push((0, game::EVERYONE, game::VOICE_RULE, encode(VoiceRange::Far)));
        guest.update();
        assert_eq!(guest.world().resource::<VoiceChat>().range_now(), VoiceRange::Far);
        assert_eq!(guest.world().resource::<VoiceChat>().range, VoiceRange::Normal, "the guest's own saved range stays");
        // A blob that is not a rule changes nothing.
        guest.world_mut().resource_mut::<Tables>().actions_in.push((0, game::EVERYONE, game::VOICE_RULE, vec![200]));
        guest.update();
        assert_eq!(guest.world().resource::<VoiceChat>().range_now(), VoiceRange::Far);
    }

    #[test]
    fn the_row_is_greyed_on_a_guest_in_a_session_only() {
        let mut w = World::new();
        assert_eq!(disabled(&w), None, "no co-op side at all");
        w.insert_resource(Tables { on: true, host: true, ..default() });
        assert_eq!(disabled(&w), None);
        w.resource_mut::<Tables>().host = false;
        assert!(disabled(&w).is_some());
        w.resource_mut::<Tables>().on = false;
        assert_eq!(disabled(&w), None);
    }
}
