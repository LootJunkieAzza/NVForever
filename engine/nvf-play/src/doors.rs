//! Doors that open in place (DOOR references without XTEL whose model has "Open" and
//! "Close" sequences): whether each is open and where its animation is. One clock for
//! everything that follows a door: the renderer poses the door's nodes from it
//! (nvforever), the physics moves the door's keyframed bodies with it ([`crate::phys`]),
//! and actors waiting to walk through check it (nvforever's travelling NPCs).
//! docs/design/navmesh.md §6.1, docs/spec-notes/doors.md.
//!
//! In `--play`, the simulation's open state (`fnv_sim` `RefState::open`, toggled by
//! activation and `SetOpenState`) drives the doors; a door opened here (by an actor) is
//! written back to it. Without the simulation, a door starts as its placement says (ONAM
//! "Open by Default"). A load puts each door at rest as the save has it, silently
//! ([`Doors::rest_as_restored`]); what changes after that moves it as any change does.
//!
//! Sounds: the sequences' `sound:` text keys name them; passing one sends a [`DoorSound`],
//! which nvforever plays at the door (`anim_sounds.rs`). A sequence without sound keys
//! asks for the DOOR record's open (SNAM) or close (ANAM) sound as it starts [design;
//! docs/spec-notes/audio.md §10].
//!
//! Seamless doors (#5771, docs/design/seamless-doors.md): with the `seamless-doors` row on,
//! nvforever also draws a seamless door's load doors with a rig and knows them here: one
//! whose model has the two sequences by them, a single leaf without any by its generated
//! swing ([`DoorTiming::leaf`]). Their moves stay the clock's own ([`Doors::register_load_door`]),
//! and the staged pair's two doors move together ([`Doors::mirror_pair`], [`set_pair`])
//! [design, #5771].

use crate::sim::SimState;
use bevy::prelude::*;
use fnv_collide::anim::{sequence_end, AnimSequence, DoorMotion};
use fnv_sim::FormId;
use std::collections::HashMap;

/// The timing of a door model's two sequences.
#[derive(Debug, Clone, PartialEq)]
pub struct DoorTiming {
    /// Seconds from the start of "Open" (and "Close") to its `end` text key.
    pub open_end: f32,
    pub close_end: f32,
    /// Sounds named by the sequences' text keys: (seconds from the start, SOUN editor ID).
    pub open_sounds: Vec<(f32, String)>,
    pub close_sounds: Vec<(f32, String)>,
}

impl DoorTiming {
    /// From each sequence's start and stop times and text keys.
    pub fn new(open: (f32, f32, &[(f32, String)]), close: (f32, f32, &[(f32, String)])) -> DoorTiming {
        let sounds = |(start, _, keys): (f32, f32, &[(f32, String)])| {
            keys.iter().filter_map(|(t, k)| Some((t - start, AnimSequence::sound_of(k)?.to_string()))).collect()
        };
        DoorTiming {
            open_end: sequence_end(open.0, open.1, open.2),
            close_end: sequence_end(close.0, close.1, close.2),
            open_sounds: sounds(open),
            close_sounds: sounds(close),
        }
    }

    pub fn from_sequences(open: &AnimSequence, close: &AnimSequence) -> DoorTiming {
        DoorTiming::new((open.start, open.stop, &open.text_keys), (close.start, close.stop, &close.text_keys))
    }

    /// [design, #5771] A seamless door's generated leaf swing (a model with no sequences to
    /// time it): [`LEAF_SWING_SECS`] each way and no sound keys, so its DOOR record's open
    /// (SNAM) and close (ANAM) sounds play as it starts, as for a sequence that names none.
    pub fn leaf() -> DoorTiming {
        DoorTiming { open_end: LEAF_SWING_SECS, close_end: LEAF_SWING_SECS, open_sounds: Vec::new(), close_sounds: Vec::new() }
    }
}

/// [design, #5771] Seconds a seamless door's generated leaf swing takes, opening and closing.
pub const LEAF_SWING_SECS: f32 = 1.0;

/// One door.
#[derive(Debug, Clone, PartialEq)]
pub struct Door {
    pub motion: DoorMotion,
    pub timing: DoorTiming,
    /// The simulation's open flag when last read.
    sim_seen: Option<bool>,
    /// Opened or closed here (not by the simulation): to write to the simulation.
    to_sim: Option<bool>,
    /// A seamless door's load door ([`Doors::register_load_door`]): its moves are never
    /// written to the simulation.
    load: bool,
    /// An opening of a seamless pair ([`Doors::register_opening`]): it never follows the
    /// simulation, asks for no sound and is not told to the scripts.
    opening: bool,
}

/// Every door seen so far, by FormID. Doors are kept when their cells unload, so a door
/// left open stays open.
#[derive(Resource, Default, Debug)]
pub struct Doors {
    map: HashMap<u32, Door>,
}

impl Doors {
    /// Know door `id`, `open` (or closed) at rest when first seen; later calls keep the
    /// state it has.
    pub fn register(&mut self, id: u32, open: bool, timing: DoorTiming) {
        self.map.entry(id).or_insert_with(|| Door {
            motion: DoorMotion::new(open, timing.open_end, timing.close_end),
            timing,
            sim_seen: None,
            to_sim: None,
            load: false,
            opening: false,
        });
    }

    /// [design, #5771] Know load door `id`, drawn with a rig while the `seamless-doors` row is
    /// on, as [`Doors::register`] does, but with its moves kept out of the simulation:
    /// activating a load door travels, it does not open it (fnv-sim), so its open flag stays
    /// as placed (unless a script sets it, which the door follows), and a load puts the door
    /// at rest as that flag has it ([`Doors::rest_as_restored`]): closed.
    pub fn register_load_door(&mut self, id: u32, open: bool, timing: DoorTiming) {
        self.map.entry(id).or_insert_with(|| Door {
            motion: DoorMotion::new(open, timing.open_end, timing.close_end),
            timing,
            sim_seen: None,
            to_sim: None,
            load: true,
            opening: false,
        });
    }

    /// [design, #5771] Door `id`, an opening of the staged seamless pair (a door whose model
    /// draws nothing but darkness, `crate::seamless::opening`), stands open at rest from now on:
    /// it has nothing to move, so its pair walks, lights and sounds through it as through an
    /// open door ([`Doors::is_open`]). A load door's moves stay out of the simulation, as
    /// [`Doors::register_load_door`]'s, and an opening's clock does not follow the
    /// simulation's open flag, asks for no sound ([`Doors::advance`]) and is not told to the
    /// scripts; releasing its pair closes it ([`Doors::set_open`], `crate::seamless::release`).
    pub fn register_opening(&mut self, id: u32) {
        let timing = DoorTiming::leaf();
        let d = self.map.entry(id).or_insert_with(|| Door { motion: DoorMotion::new(true, timing.open_end, timing.close_end), timing, sim_seen: None, to_sim: None, load: true, opening: true });
        (d.load, d.opening, d.to_sim) = (true, true, None);
        if !d.motion.is_open() {
            d.motion = DoorMotion::new(true, d.timing.open_end, d.timing.close_end);
        }
    }

    pub fn get(&self, id: u32) -> Option<&Door> {
        self.map.get(&id)
    }

    /// Open (`true`) or close door `id`. Returns whether its animation started (false for
    /// an unknown door or one already headed there).
    pub fn set_open(&mut self, id: u32, open: bool) -> bool {
        let Some(d) = self.map.get_mut(&id) else { return false };
        let started = d.motion.set_open(open);
        if started {
            if !d.load {
                d.to_sim = Some(open);
            }
            info!("door 0x{id:08X} {}", if open { "opening" } else { "closing" });
        }
        started
    }

    /// Whether door `id` is fully open (its "Open" sequence has ended); `None` for a door
    /// not known here.
    pub fn is_open(&self, id: u32) -> Option<bool> {
        self.map.get(&id).map(|d| d.motion.is_open())
    }

    /// [design, #5771] Keep doors `a` and `b`, a seamless pair, headed the same way (open or
    /// closed): `was` is where both were headed when last seen agreeing (`None`: not seen
    /// yet). One told to move since (activation, a script, an actor) and the other not: the
    /// other is told too, turning back from where it is if it was swinging; a pair found
    /// disagreeing with nothing seen before rests closed. Where both are headed now; `None`
    /// while either is not known here (drawn without a rig).
    pub fn mirror_pair(&mut self, a: u32, b: u32, was: Option<bool>) -> Option<bool> {
        let (ta, tb) = (self.map.get(&a)?.motion.opens(), self.map.get(&b)?.motion.opens());
        // Disagreeing, one of them is still where both were: the other moved.
        let want = if ta == tb { ta } else { was.is_some_and(|w| !w) };
        self.set_open(a, want);
        self.set_open(b, want);
        Some(want)
    }

    /// Every door known here (co-op shares the ones that move, nvforever `coop.rs`).
    pub fn ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.map.keys().copied()
    }

    /// Follow the simulation's open flags (activation, scripts) and write back the doors
    /// opened here.
    fn follow_sim(&mut self, sim: &mut SimState) {
        for (&id, d) in self.map.iter_mut().filter(|(_, d)| !d.opening) {
            if let Some(open) = d.to_sim.take() {
                if let Ok(s) = sim.world.get(FormId(id)) {
                    s.open = open;
                }
                d.sim_seen = Some(open);
                continue;
            }
            let open = sim_open(sim, id);
            match d.sim_seen {
                // First sight: the door is as the simulation says, at rest.
                None => d.motion = DoorMotion::new(open, d.timing.open_end, d.timing.close_end),
                Some(seen) if seen != open => {
                    d.motion.set_open(open);
                    info!("door 0x{id:08X} {}", if open { "opening" } else { "closing" });
                }
                _ => {}
            }
            d.sim_seen = Some(open);
        }
    }

    /// A save was just put into the simulation: every door known so far (they register
    /// from the plugins' state while the world streams in under the loading screen) stands
    /// at rest as the save has it, and what it saw or meant to write of the world before is
    /// forgotten. Called before the load's own scripts run, so a door one of them changes
    /// moves as any other change does. A seamless door's load door, whose moves never reach
    /// the simulation ([`Doors::register_load_door`]), stands as placed: closed.
    pub(crate) fn rest_as_restored(&mut self, sim: &SimState) {
        for (&id, d) in self.map.iter_mut() {
            let open = sim_open(sim, id);
            d.motion = DoorMotion::new(open, d.timing.open_end, d.timing.close_end);
            d.sim_seen = Some(open);
            d.to_sim = None;
        }
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Advance every moving door by `dt` seconds; returns the sounds asked for.
    pub fn advance(&mut self, dt: f32) -> Vec<DoorSound> {
        let mut sounds = Vec::new();
        for (&id, d) in self.map.iter_mut() {
            let (opening, _) = d.motion.pose();
            let Some(before) = d.motion.update(dt) else { continue };
            if d.opening {
                continue;
            }
            let list = if opening { &d.timing.open_sounds } else { &d.timing.close_sounds };
            // A key at the very start is passed by the first step.
            let from = if before <= 0.0 { -1.0 } else { before };
            sounds.extend(list.iter().filter(|(t, _)| *t > from && *t <= d.motion.time).map(|(_, s)| DoorSound { door: id, opening, key: Some(s.clone()) }));
            if list.is_empty() && before <= 0.0 {
                sounds.push(DoorSound { door: id, opening, key: None });
            }
            if !matches!(d.motion.phase, fnv_collide::anim::DoorPhase::Opening | fnv_collide::anim::DoorPhase::Closing) {
                debug!("door 0x{id:08X} {:?}", d.motion.phase);
            }
        }
        sounds.sort();
        sounds
    }
}

/// [design, #5771] Open (`true`) or close both doors of a seamless pair, `a` and `b`, in one
/// go (`crate::seamless`'s flow): they start in the same frame, and [`Doors::mirror_pair`]
/// then finds them agreeing. A door not known here (drawn without a rig) is left out, as
/// [`Doors::set_open`] leaves it.
pub fn set_pair(doors: &mut Doors, a: u32, b: u32, open: bool) {
    doors.set_open(a, open);
    doors.set_open(b, open);
}

/// A sound a moving door asks for: at the door, by nvforever.
#[derive(Message, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct DoorSound {
    pub door: u32,
    /// Opening, else closing.
    pub opening: bool,
    /// The SOUN editor ID a sequence's sound key names; `None`: the sequence names none
    /// and the DOOR record's open or close sound is meant.
    pub key: Option<String>,
}

/// Runs before physics, so a door's bodies and nodes are posed from this frame's time.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DoorSystems;

/// Added by nvforever with or without `--play`.
pub struct DoorsPlugin;

impl Plugin for DoorsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Doors>()
            .add_message::<DoorSound>()
            .configure_sets(Update, DoorSystems.before(crate::PlaySet::Physics))
            .add_systems(Update, (sync_sim.run_if(resource_exists::<SimState>), mirror_pair, advance, tell_scripts).chain().in_set(DoorSystems));
    }
}

fn sync_sim(mut doors: ResMut<Doors>, mut sim: ResMut<SimState>) {
    doors.follow_sim(&mut sim);
}

/// The staged pair (lower door first) and where it was last heading.
type SeenPair = Option<((u32, u32), Option<bool>)>;

/// [design, #5771] The staged seamless pair's two doors move together, whichever of them
/// was told to ([`Doors::mirror_pair`]); before [`advance`], so both start in one frame.
fn mirror_pair(staged: Option<Res<crate::seamless::Staged>>, mut doors: ResMut<Doors>, mut seen: Local<SeenPair>) {
    let Some(pair) = staged.as_deref().and_then(|s| s.0.as_ref()).map(|s| (s.link.door.min(s.link.partner), s.link.door.max(s.link.partner))) else {
        *seen = None;
        return;
    };
    let was = (*seen).filter(|(p, _)| *p == pair).and_then(|(_, w)| w);
    *seen = Some((pair, doors.mirror_pair(pair.0, pair.1, was)));
}

/// Tell the scripts the open state of every door and animated container known here
/// (GetOpenState: 1 open, 2 opening, 3 closed, 4 closing).
fn tell_scripts(doors: Res<Doors>, script: Option<ResMut<crate::script::ScriptState>>) {
    use fnv_collide::anim::DoorPhase;
    let Some(mut script) = script else { return };
    let code = |d: &Door| match d.motion.phase {
        DoorPhase::Open => 1,
        DoorPhase::Opening => 2,
        DoorPhase::Closed => 3,
        DoorPhase::Closing => 4,
    };
    let Some(states) = script.rt.as_ref().map(|rt| &rt.game.senses.open_states) else { return };
    // An opening's clock is NVForever's own (`Doors::register_opening`): the scripts keep
    // seeing the simulation's door.
    let told = || doors.map.iter().filter(|(_, d)| !d.opening).map(|(&id, d)| (FormId(id), code(d)));
    if states.len() == told().count() && told().all(|(id, c)| states.get(&id) == Some(&c)) {
        return;
    }
    if let Some(rt) = script.rt.as_mut() {
        rt.game.senses.open_states = told().collect();
    }
}

fn advance(time: Res<Time>, mut doors: ResMut<Doors>, mut out: MessageWriter<DoorSound>) {
    for s in doors.advance(time.delta_secs()) {
        debug!("door 0x{:08X} sound {:?}", s.door, s.key);
        out.write(s);
    }
}

/// The simulation's open flag of door `id`. The simulation keeps a reference's state only
/// once something has touched it; until then the door is as placed (ONAM "Open by
/// Default", fnv-sim's starting state).
fn sim_open(sim: &SimState, id: u32) -> bool {
    match sim.world.peek(FormId(id)) {
        Some(s) => s.open,
        None => sim.refs.get(FormId(id)).is_some_and(|p| p.open_by_default),
    }
}

/// The open state a door should start in when first seen: the simulation's, else its
/// placement's ONAM "Open by Default".
pub fn initial_open(sim: Option<&SimState>, id: u32, open_by_default: bool) -> bool {
    sim.map_or(open_by_default, |s| sim_open(s, id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use fnv_collide::anim::DoorPhase;

    fn timing() -> DoorTiming {
        let open = vec![(0.0, "start".to_string()), (0.00001, "sound: DRSOpen".to_string()), (1.5, "end".to_string())];
        let close = vec![(0.0, "start".to_string()), (0.9, "Sound: DRSClose node".to_string()), (1.0, "end".to_string())];
        DoorTiming::new((0.0, 1.5, &open), (0.0, 1.0, &close))
    }

    #[test]
    fn doors_open_close_and_pass_their_sounds() {
        let mut doors = Doors::default();
        doors.register(7, false, timing());
        doors.register(7, true, timing()); // kept as first seen
        assert_eq!(doors.is_open(7), Some(false));
        assert_eq!(doors.is_open(8), None);
        assert!(doors.set_open(7, true));
        assert!(!doors.set_open(7, true));
        let key = |opening, k: &str| DoorSound { door: 7, opening, key: Some(k.to_string()) };
        assert_eq!(doors.advance(0.5), vec![key(true, "DRSOpen")]);
        assert_eq!(doors.is_open(7), Some(false));
        assert!(doors.advance(1.0).is_empty());
        assert_eq!(doors.is_open(7), Some(true));
        doors.set_open(7, false);
        assert!(doors.advance(0.5).is_empty());
        assert_eq!(doors.advance(0.5), vec![key(false, "DRSClose")]);
        assert_eq!(doors.get(7).unwrap().motion.phase, fnv_collide::anim::DoorPhase::Closed);
        // A door whose sequences name no sound asks for its record's as it starts.
        let silent = DoorTiming::new((0.0, 1.0, &[]), (0.0, 1.0, &[]));
        doors.register(9, false, silent);
        doors.set_open(9, true);
        assert_eq!(doors.advance(0.1), vec![DoorSound { door: 9, opening: true, key: None }]);
        assert!(doors.advance(0.1).is_empty());
    }

    /// Door references (id, placed open) over one DOOR base.
    fn door_sim(placements: &[(u32, bool)]) -> SimState {
        use crate::sim::test_world::{door_base, placed, sim};
        const DOOR: u32 = 0x130;
        let refs = placements.iter().map(|&(id, open_by_default)| fnv_sim::refs::PlacedRef { open_by_default, ..placed(id, DOOR) }).collect();
        sim(vec![door_base(DOOR)], refs)
    }

    fn phase(doors: &Doors, id: u32) -> DoorPhase {
        doors.get(id).unwrap().motion.phase
    }

    #[test]
    fn a_door_saved_open_rests_open_and_a_real_close_after_the_load_still_moves_it() {
        let mut sim = door_sim(&[(7, false)]);
        let mut doors = Doors::default();
        // Registered and seen from the plugins' state, closed, under the loading screen.
        doors.register(7, false, timing());
        doors.follow_sim(&mut sim);
        // The restore: the saved flag is in the simulation.
        sim.world.get(FormId(7)).unwrap().open = true;
        doors.rest_as_restored(&sim);
        assert_eq!(phase(&doors, 7), DoorPhase::Open);
        doors.follow_sim(&mut sim);
        assert_eq!(phase(&doors, 7), DoorPhase::Open, "no animation of the restored flag");
        assert!(doors.advance(2.0).is_empty(), "no sound of it");
        // A real change right after the load: the same frames as any close.
        sim.world.get(FormId(7)).unwrap().open = false;
        doors.follow_sim(&mut sim);
        assert_eq!(phase(&doors, 7), DoorPhase::Closing);
        assert_eq!(doors.advance(1.0), vec![DoorSound { door: 7, opening: false, key: Some("DRSClose".to_string()) }]);
        assert_eq!(phase(&doors, 7), DoorPhase::Closed);
    }

    #[test]
    fn a_door_saved_closed_rests_closed_and_a_write_back_from_before_the_load_is_dropped() {
        // 7 placed open and saved closed; 8 placed closed, opened by an actor in the frames
        // before the restore (its write to the simulation still waiting), not open in the save.
        let mut sim = door_sim(&[(7, true), (8, false)]);
        let mut doors = Doors::default();
        doors.register(7, true, timing());
        doors.register(8, false, timing());
        doors.follow_sim(&mut sim);
        assert!(doors.set_open(8, true));
        sim.world.get(FormId(7)).unwrap().open = false;
        doors.rest_as_restored(&sim);
        doors.follow_sim(&mut sim);
        assert!(!sim_open(&sim, 8), "the old write does not reach the restored world");
        assert!(doors.advance(2.0).is_empty());
        assert_eq!((phase(&doors, 7), phase(&doors, 8)), (DoorPhase::Closed, DoorPhase::Closed));
        // A door opened here after the load is written back and heard as ever.
        assert!(doors.set_open(8, true));
        doors.follow_sim(&mut sim);
        assert!(sim_open(&sim, 8));
        assert_eq!(doors.advance(0.5), vec![DoorSound { door: 8, opening: true, key: Some("DRSOpen".to_string()) }]);
    }

    /// #5771: a seamless door's load door moves on the clock alone: its opening is not
    /// written to the simulation, the simulation's flag it left alone does not shut it
    /// again, its leaf swing asks for the DOOR record's sound as it starts and ends after
    /// [`LEAF_SWING_SECS`], and a load puts it at rest closed.
    #[test]
    fn a_load_doors_moves_stay_out_of_the_simulation() {
        let mut sim = door_sim(&[(7, false)]);
        let mut doors = Doors::default();
        doors.register_load_door(7, false, DoorTiming::leaf());
        doors.follow_sim(&mut sim);
        assert!(doors.set_open(7, true));
        doors.follow_sim(&mut sim);
        assert!(!sim_open(&sim, 7), "not written");
        assert_eq!(phase(&doors, 7), DoorPhase::Opening, "not shut by the flag left alone");
        assert_eq!(doors.advance(0.1), vec![DoorSound { door: 7, opening: true, key: None }]);
        doors.advance(LEAF_SWING_SECS);
        assert_eq!(phase(&doors, 7), DoorPhase::Open);
        doors.rest_as_restored(&sim);
        assert_eq!(phase(&doors, 7), DoorPhase::Closed);
    }

    /// #5771: an opening of the staged pair stands open at rest at once, a load door drawn with
    /// a rig before included; its clock never follows the simulation's flag and asks for no
    /// sound as it moves; released (closed), it stands open again at rest when its pair is an
    /// opening's once more.
    #[test]
    fn an_opening_stands_open_on_the_clock_without_a_sound() {
        let mut sim = door_sim(&[(7, false), (8, false)]);
        let mut doors = Doors::default();
        doors.register_load_door(8, false, DoorTiming::leaf());
        doors.register_opening(7);
        doors.register_opening(8);
        assert_eq!((phase(&doors, 7), phase(&doors, 8)), (DoorPhase::Open, DoorPhase::Open), "at rest, no swing");
        doors.follow_sim(&mut sim);
        assert_eq!(phase(&doors, 7), DoorPhase::Open, "not shut by the simulation's flag");
        assert!(!sim_open(&sim, 7), "nothing written");
        set_pair(&mut doors, 7, 8, false);
        assert!(doors.advance(0.1).is_empty(), "no sound as it closes");
        doors.advance(LEAF_SWING_SECS);
        assert_eq!(phase(&doors, 7), DoorPhase::Closed);
        doors.register_opening(7);
        assert_eq!(phase(&doors, 7), DoorPhase::Open, "open again at rest");
        assert!(doors.advance(0.1).is_empty());
    }

    /// #5771: one door of the staged pair told to open, close or turn back takes its partner
    /// along; `set_pair` moves both at once; a pair found disagreeing with nothing seen
    /// before rests closed; a door not known here (drawn without a rig) leaves it alone.
    #[test]
    fn one_door_of_the_staged_pair_takes_its_partner_along() {
        let mut doors = Doors::default();
        doors.register_load_door(1, false, DoorTiming::leaf());
        doors.register_load_door(2, false, timing());
        assert_eq!(doors.mirror_pair(1, 2, None), Some(false));
        assert_eq!(doors.mirror_pair(1, 3, Some(false)), None, "a door not known here");
        assert!(doors.set_open(2, true));
        assert_eq!(doors.mirror_pair(1, 2, Some(false)), Some(true));
        assert_eq!((phase(&doors, 1), phase(&doors, 2)), (DoorPhase::Opening, DoorPhase::Opening));
        // Halfway, the first is told to close: the second turns back with it.
        doors.advance(0.5);
        assert!(doors.set_open(1, false));
        assert_eq!(doors.mirror_pair(1, 2, Some(true)), Some(false));
        assert_eq!(phase(&doors, 2), DoorPhase::Closing);
        doors.advance(2.0);
        set_pair(&mut doors, 1, 2, true);
        assert_eq!((phase(&doors, 1), phase(&doors, 2)), (DoorPhase::Opening, DoorPhase::Opening));
        assert_eq!(doors.mirror_pair(1, 2, Some(false)), Some(true));
        doors.advance(2.0);
        assert!(doors.set_open(1, false));
        assert_eq!(doors.mirror_pair(1, 2, None), Some(false), "nothing seen before");
        assert_eq!(phase(&doors, 2), DoorPhase::Closing);
    }
}
