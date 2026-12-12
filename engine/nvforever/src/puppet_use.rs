//! The other players' item use on their stand-ins: eating, drinking, injecting.
//!
//! A player's game says in its state which kind of item it used last and how many it has
//! used (`PlayerState::use_kind`, `PlayerState::uses`, sent from `coop.rs`); the others'
//! games play the matching third-person idle once per use on the stand-in's upper body,
//! layered over what its legs do as the Pip-Boy's raised arm is (`puppet_pipboy.rs`).
//!
//! - **Which kind**: the sound the item makes when used (its ALCH consume sound, the
//!   record the inventory plays it from): `NPCHumanDrinking…` drinks, `NPCHumanEating…`
//!   (food and Mentats) eats, and the other `NPCHumanUsing…` ones, the Stimpak, Jet,
//!   Psycho, Morphine, Rad-X and RadAway, inject; a comic's `NPCHumanUsingComic` and an
//!   item with no such sound show nothing [observed: `fnvtool esm decode` of the ALCH
//!   records of FalloutNV.esm, e.g. `--edid Stimpak`: the ENIT `sound_consume` field names
//!   a SOUN record in 186 of the 189 ALCH records; the grouping is a design choice
//!   [design]: food means eating, a drink means drinking, chems and stimpaks mean
//!   injecting]. An item from a mod whose consume sound is named otherwise shows nothing
//!   (no animation, no error).
//! - **Which clip**: the drink is the people's standing drinking idle (`SodaDrinkingStanding`
//!   0x0005C394, `DrinkingStandingA.kf`) and the injection their Stimpak idle
//!   (`3rdPSpecialIdleStimpak` 0x0009070F, the one an NPC plays, `npc_stimpaks.rs`)
//!   [observed: `fnvtool esm decode --formid 5C394` and `--formid 9070F` on FalloutNV.esm:
//!   IDLE records, EDID as named, the clip in MODL]. No IDLE record names a standing eating
//!   clip; `EatIdle.kf` is in the people's idle folder of the meshes archive, so it is the
//!   eating [hypothesis: the clip's name; no record or script of the data plays it].
//! - **Not replayed**: the counter a peer is first seen with (a late join, a rejoin) is
//!   only remembered (`nvf_coop::net::UseWatch`).
//!
//! Log lines: `use: puppet … eats` / `drinks` / `injects`.

use crate::idles::ActorIdle;
use crate::limbs::ActorRig;
use crate::pipboy_check::upper_clip;
use bevy::prelude::*;
use fnv_actor::idle_play::{IdleKeys, IdlePlay};
use fnv_game::idles::IdleSource;
use nvf_assets::actor::{bind_clip, ActorCtx, ActorParts};
use nvf_assets::model::ModelCtx;
use nvf_coop::net::use_kind;
use std::sync::Arc;

/// The clips the stand-in plays, in the people's idle folder of the meshes archive: the drink's and
/// the injection's are the MODL of the IDLE records named above [observed: `fnvtool esm decode
/// --schema schemas/fnv --formid 5C394` and `--formid 9070F` on FalloutNV.esm]; the eating's has
/// no record, only its file name [hypothesis: the clip's name].
const EAT: &str = "meshes\\characters\\_male\\idleanims\\eatidle.kf";
const DRINK: &str = "meshes\\characters\\_male\\idleanims\\drinkingstandinga.kf";
const INJECT: &str = "meshes\\characters\\_male\\idleanims\\3rdp_specialidle_stempak.kf";

/// Which use animation an item whose consume sound is `edid` has ([`use_kind`]).
pub fn kind_of_sound(edid: &str) -> u8 {
    let e = edid.to_ascii_lowercase();
    if e.starts_with("npchumandrinking") {
        use_kind::DRINK
    } else if e.starts_with("npchumaneating") {
        use_kind::EAT
    } else if e.starts_with("npchumanusing") && !e.contains("comic") {
        use_kind::INJECT
    } else {
        use_kind::NONE
    }
}

fn clip_of(kind: u8) -> Option<(&'static str, &'static str)> {
    match kind {
        use_kind::EAT => Some((EAT, "eats")),
        use_kind::DRINK => Some((DRINK, "drinks")),
        use_kind::INJECT => Some((INJECT, "injects")),
        _ => None,
    }
}

/// This player's last use and the count of them, for its state (`coop.rs`).
#[derive(Resource, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalUse {
    pub kind: u8,
    pub uses: u8,
}

impl LocalUse {
    /// One more item used, of `kind`; an item with no animation changes nothing.
    pub fn used(&mut self, kind: u8) {
        if kind != use_kind::NONE {
            *self = LocalUse { kind, uses: self.uses.wrapping_add(1) };
        }
    }
}

/// The uses to play: (stand-in reference, [`use_kind`]) (written by `coop.rs`, taken here).
#[derive(Resource, Default, Debug)]
pub struct PeerUses(pub Vec<(u32, u8)>);

pub struct PuppetUsePlugin;

impl Plugin for PuppetUsePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<LocalUse>().init_resource::<PeerUses>().add_systems(Update, (note_own, play.after(nvf_play::player::BodySet)));
    }
}

/// This player's items used, by the kind of use each has.
fn note_own(mut used: MessageReader<nvf_play::ItemUsed>, mut own: ResMut<LocalUse>, ui: Option<Res<nvf_play::ui_sounds::UiSounds>>, sfx: Option<Res<nvf_play::sfx::Sfx>>) {
    for u in used.read() {
        let kind = match (ui.as_deref(), sfx.as_deref()) {
            (Some(ui), Some(sfx)) => ui.consume_sound_edid(sfx, u.item).map_or(use_kind::NONE, |e| kind_of_sound(&e)),
            _ => use_kind::NONE,
        };
        own.used(kind);
    }
}

fn play(
    mut peers: ResMut<PeerUses>,
    mut rigs: Query<(Entity, &ActorRig, Option<&mut ActorIdle>)>,
    mut commands: Commands,
    (mut parts, mut models): (ResMut<ActorParts>, ModelCtx),
    emotes: Option<Res<crate::emote_play::PeerEmotes>>,
) {
    if peers.0.is_empty() {
        return;
    }
    let mut ctx = ActorCtx { cache: &mut parts, models: &mut models };
    for (reference, kind) in std::mem::take(&mut peers.0) {
        let Some((path, what)) = clip_of(kind) else { continue };
        let Some((ent, rig, idle)) = rigs.iter_mut().find(|(_, r, _)| r.reference == reference) else { continue };
        // An emote has the body: the use waits for no one (it is not played).
        if emotes.as_ref().is_some_and(|e| e.0.iter().any(|(r, e)| *r == reference && e.id != 0)) {
            continue;
        }
        let Some(clip) = ctx.clip(path) else {
            warn!("use: puppet {reference:08X}: {path} cannot be read: it shows no use");
            continue;
        };
        let clip = upper_clip(&clip);
        let play = IdlePlay::new(IdleKeys::read(clip.start, clip.stop, &clip.text_keys), Some(1));
        let bound = Arc::new(bind_clip(&rig.skel, Arc::new(clip)));
        match idle {
            Some(mut i) => {
                i.0.start_clip(IdleSource::Script, bound, play);
            }
            None => {
                let mut i = ActorIdle::default();
                i.0.start_clip(IdleSource::Script, bound, play);
                commands.entity(ent).insert(i);
            }
        }
        info!("use: puppet {reference:08X} {what}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The consume sounds of FalloutNV.esm's ALCH records sort into the three animations.
    #[test]
    fn consume_sounds_tell_eating_from_drinking_and_injecting() {
        for (sound, kind) in [
            ("NPCHumanEatingFoodChewy", use_kind::EAT),
            ("NPCHumanEatingFoodCrunchy", use_kind::EAT),
            ("NPCHumanEatingMentats", use_kind::EAT),
            ("NPCHumanDrinkingSoda", use_kind::DRINK),
            ("NPCHumanDrinkingNukaCola", use_kind::DRINK),
            ("NPCHumanDrinkingBottleGulp", use_kind::DRINK),
            ("NPCHumanUsingStimpak", use_kind::INJECT),
            ("NPCHumanUsingJet", use_kind::INJECT),
            ("NPCHumanUsingPsycho", use_kind::INJECT),
            ("NPCHumanUsingRadaway", use_kind::INJECT),
            ("NPCHumanUsingComic", use_kind::NONE),
            ("NPCHumanBugSwat", use_kind::NONE),
            ("OBJStealthBoyActivateDvce", use_kind::NONE),
        ] {
            assert_eq!(kind_of_sound(sound), kind, "{sound}");
        }
    }

    /// An item with no animation does not count as a use; each other one steps the counter
    /// (which wraps) and names its kind.
    #[test]
    fn only_an_item_with_an_animation_steps_the_counter() {
        let mut own = LocalUse::default();
        own.used(use_kind::NONE);
        assert_eq!(own, LocalUse::default());
        own.used(use_kind::EAT);
        own.used(use_kind::DRINK);
        assert_eq!(own, LocalUse { kind: use_kind::DRINK, uses: 2 });
        own.uses = 255;
        own.used(use_kind::INJECT);
        assert_eq!(own, LocalUse { kind: use_kind::INJECT, uses: 0 });
    }

    #[test]
    fn every_kind_has_a_clip() {
        for k in [use_kind::EAT, use_kind::DRINK, use_kind::INJECT] {
            assert!(clip_of(k).is_some());
        }
        assert!(clip_of(use_kind::NONE).is_none() && clip_of(9).is_none());
    }
}
