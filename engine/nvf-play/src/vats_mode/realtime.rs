//! The real-time V.A.T.S. style (docs/design/vats-mode.md §22) [design: the fork owner
//! 2026-12-10, "it should use the pre existing limb highlighting logic that nvf uses for
//! the classic, though aiming should be done with the mouse or right stick and there
//! should be no marking - it is just a percentage based auto aim, movement should be
//! enabled"; and the owner's answers of 2026-12-11].
//!
//! - **On and off**: V (`Control::Vats`) with the style chosen and a gun or a melee
//!   weapon in hand turns it on; V again, or B on a controller, turns it off (the
//!   controls bound to B are held back meanwhile, `ControlHold::pad_back`); so does
//!   putting the weapon away, another weapon, a menu, a script's lock on fighting, death,
//!   or the AP falling below one round's. Nothing is queued: it is real time. The mode
//!   itself stays off ([`Phase::Off`]): the world runs at its own speed, the player walks
//!   and turns the view as always.
//! - **The lit limb**: the actor under the crosshair, else the nearest within
//!   [`PREVIEW_CONE`] (`preview_target`, Mark and Fire's preview), and of its parts the
//!   one under the crosshair, else the one nearest the crosshair's line ([`nearest`]).
//!   That part is lit by nvforever's `vats_highlight` (`VatsMode::highlighted`), and its
//!   chance is the one label drawn (`draw_previews`), worked out as Mark and Fire's are
//!   (§17). Other co-op players are never lit.
//! - **Rounds**: with a part lit and the trigger held, every round the weapon fires on
//!   its own cycle (an automatic's whole stream) goes at the part: rolled on the shown
//!   chance (§17.4), a hit straight at it, a miss wide of it ([`wide_point`]), through
//!   `crate::combat::fire` (`VatsMode::take_rt_aim`). Each round takes the attack's AP
//!   shared out over a burst's rounds ([`round_cost`]).
//! - **Melee**: a swing's blow with a part lit within reach lands on it on the shown
//!   chance, or on no one (`VatsMode::melee_mark`); each blow takes the attack's AP,
//!   shared out over an automatic blade's blows.
//! - **AP**: they do not come back while the style is on, and drain at [`DRAIN`] a
//!   second besides ([`drained`]).
//!
//! Log: `vats realtime: on (...)`, `vats realtime: off (<why>)`, `vats realtime: shot|blow at
//! <name> <part>: <chance>% to hit: hit|missed (rolled <r>), <cost> AP`.

use super::*;
use crate::bindings::ControlHold;
use crate::coop_mates::SocialMates;

/// AP a second the style drains while on [design: the fork owner 2026-12-11, "a slow
/// drain the whole time you're in VATS"; two a second empties a 70 AP bar in 35 s].
pub const DRAIN: f32 = 2.0;

/// How much wider than a first draw a missed round is drawn when every first draw's line
/// still meets the target (a big creature's other parts) [design].
const WIDER: [f32; 3] = [1.0, 2.0, 3.0];

/// Why the style ends when the AP run out (also the HUD's line).
const OUT_OF_AP: &str = "out of action points";

/// One round's roll on the lit part, kept until a round or blow leaves with it.
#[derive(Debug, Clone)]
struct Roll {
    /// The roll in [0, 1): it hits when below the part's chance at the moment the round
    /// leaves.
    u: f32,
    /// The draws a miss's wide point is taken from ([`wide_point`]).
    draws: [(f32, f32); MISS_DRAWS],
}

/// What left, or would leave now, with a roll: to spend and log.
#[derive(Debug, Clone)]
struct Out {
    name: String,
    part: String,
    chance: f32,
    rolled: f32,
    hit: bool,
    rounds: u32,
}

/// The style's state while it is on.
#[derive(Debug, Default, Clone)]
pub(super) struct Rt {
    /// The actor and part lit now.
    pub lit: Option<(u32, Option<u8>)>,
    /// AP one round or blow takes ([`round_cost`]).
    cost: f32,
    melee: bool,
    /// The roll for the next round.
    next: Option<Roll>,
    /// The roll's outcome now, for the round that leaves with it.
    shown: Option<Out>,
    /// Rounds that left with a roll since the last frame.
    out: Vec<Out>,
    /// The melee blow on the lit part within reach (`VatsMode::melee_mark`): its actor,
    /// point, reach and whether the roll lets it land.
    pub blow: Option<(u32, [f32; 3], f32, bool)>,
}

impl Rt {
    /// `rounds` left with the roll now: it is spent; the next round rolls afresh.
    pub fn fired(&mut self, rounds: u32) {
        if let Some(o) = self.shown.take() {
            self.out.push(Out { rounds: rounds.max(1), ..o });
            self.next = None;
            self.blow = None;
        }
    }
}

/// AP one round of an attack takes: the attack's `cost` (one shot, one burst, one swing)
/// shared out over its `rounds` [design: the fork owner 2026-12-11, "a 3-shot burst
/// costing 9 AP means 3 AP per shot"].
pub fn round_cost(cost: f32, rounds: u32) -> f32 {
    cost / rounds.max(1) as f32
}

/// The rounds of one attack of `style`; `blows` for a melee weapon.
pub fn rounds_of(style: AttackStyle, blows: u32) -> u32 {
    match style {
        AttackStyle::Burst { shots, .. } => shots,
        AttackStyle::Melee => blows,
        AttackStyle::Single | AttackStyle::Thrown => 1,
    }
}

/// The AP `dt` seconds in the style take, at most what is left.
pub fn drained(ap: f32, dt: f32) -> f32 {
    (DRAIN * dt.max(0.0)).min(ap.max(0.0))
}

/// The AP `rounds` rounds of `cost` take, at most what is left.
pub fn spent(ap: f32, cost: f32, rounds: u32) -> f32 {
    (cost * rounds as f32).min(ap.max(0.0))
}

/// Whether the style stays on with `ap` left: one more round's worth.
pub fn stays(ap: f32, cost: f32) -> bool {
    ap + 1e-3 >= cost
}

/// The point a missed round goes through: the first of the `draws` (`miss_point`) whose
/// line from `eye` does not meet the target (`meets`), then the same drawn wider
/// ([`WIDER`]); the widest last draw if every one does. A miss does not land on the
/// target it missed [observed: the first version, a miss that still struck].
pub fn wide_point(eye: [f32; 3], point: [f32; 3], draws: &[(f32, f32)], mut meets: impl FnMut([f32; 3]) -> bool) -> [f32; 3] {
    let mut last = point;
    for k in WIDER {
        for &(u1, u2) in draws {
            let m = miss_point(eye, point, u1, u2);
            let p = [point[0] + (m[0] - point[0]) * k, point[1] + (m[1] - point[1]) * k, point[2] + (m[2] - point[2]) * k];
            if !meets(p) {
                return p;
            }
            last = p;
        }
    }
    last
}

/// Of the parts' points, the one nearest the crosshair's line from `from` along `dir` (a
/// unit vector), by angle; points behind the eye are skipped.
pub fn nearest(from: [f32; 3], dir: [f32; 3], points: &[[f32; 3]]) -> Option<usize> {
    let mut best: Option<(f32, usize)> = None;
    for (i, p) in points.iter().enumerate() {
        let d = [p[0] - from[0], p[1] - from[1], p[2] - from[2]];
        let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        if len < 1e-3 {
            continue;
        }
        let cos = (d[0] * dir[0] + d[1] * dir[1] + d[2] * dir[2]) / len;
        if cos > 0.0 && best.is_none_or(|b| cos > b.0) {
            best = Some((cos, i));
        }
    }
    best.map(|b| b.1)
}

/// Which preview part is lit: the one under the crosshair, else the one nearest its line.
pub fn lit_part(under: Option<usize>, from: [f32; 3], dir: [f32; 3], points: &[[f32; 3]]) -> Option<usize> {
    under.or_else(|| nearest(from, dir, points))
}

fn leave(v: &mut VatsMode, why: &str, sounds: &mut Sounds) {
    if v.rt.take().is_some() {
        v.preview = Preview::default();
        v.rt_aim = None;
        sounds.play(v, "UIVATSExit");
        info!("vats realtime: off ({why})");
    }
}

/// Take `amount` AP off the player (none in god mode).
fn take_ap(script: Option<&mut ScriptState>, sim: &mut SimState, amount: f32) {
    if amount <= 0.0 || crate::combat::god_mode() {
        return;
    }
    if let Some(rt) = script.and_then(|s| s.rt.as_mut()) {
        with_world(rt, sim, |rt| fnv_game::functions::add_actor_value_damage(&mut rt.game, FormId::PLAYER_REF, ACTION_POINTS, f64::from(amount)));
    }
}

/// The hold on the controls bound to B (`ControlHold::pad_back`): on while real time is
/// on, and after it until the B that left is let go, since a control that acts on its
/// release (the Pip-Boy) must not follow it [design: as the classic screen's B, issue
/// #2311]. Its own system, after [`frame`]: `ControlInput` reads the hold, so `frame`
/// cannot also write it.
pub(super) fn hold_b(vats: Res<VatsMode>, pads: crate::pad::ActionPads, hold: Option<ResMut<ControlHold>>) {
    let Some(mut hold) = hold else { return };
    let b_down = pads.iter().any(|g| g.pressed(GamepadButton::East));
    let want = held_back(vats.rt.is_some(), hold.pad_back, b_down);
    if hold.pad_back != want {
        hold.pad_back = want;
    }
}

/// Whether B's controls are held back: real time is `on`, or they `were` and B is still down.
pub fn held_back(on: bool, were: bool, b_down: bool) -> bool {
    on || (were && b_down)
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn frame(
    (real, time, state, locks): (Res<Time<Real>>, Res<Time>, Res<State<PlayState>>, Res<ControlLocks>),
    mut vats: ResMut<VatsMode>,
    (combat, parts): (Option<Res<Combat>>, Res<ActorParts>),
    mut sim: ResMut<SimState>,
    mut script: Option<ResMut<ScriptState>>,
    mut phys: ResMut<PhysState>,
    (player, control): (Res<Player>, Res<PlayerControl>),
    input: ControlInput,
    mates: Option<Res<SocialMates>>,
    mut hud: ResMut<HudMessage>,
    mut sounds: Sounds,
) {
    let v = &mut *vats;
    v.now = real.elapsed_secs_f64();
    v.rt_aim = None;
    let ask = std::mem::take(&mut v.rt_ask);
    let Some(combat) = combat else { return };
    let playing = *state.get() == PlayState::Playing;
    if v.rt.is_none() {
        if !ask || v.phase != Phase::Off {
            return;
        }
        // On: a gun or a melee weapon in hand [design: the fork owner 2026-12-11,
        // "real-time VATS works for melee too"].
        let allowed = playing && !locks.fighting && control.weapon_out;
        let ready = match validate_enter(VatsStyle::RealTime, &combat, script.as_deref_mut(), &mut sim, phys.world.params.gravity, allowed) {
            Ok(r) if r.weapon.style != AttackStyle::Thrown => r,
            Ok(_) => return refuse_enter(v, "Real-time V.A.T.S. needs a gun or a melee weapon.", &mut hud, &mut sounds),
            Err(why) => return refuse_enter(v, why, &mut hud, &mut sounds),
        };
        let w = ready.weapon;
        let melee = w.style == AttackStyle::Melee;
        let cost = round_cost(w.cost, rounds_of(w.style, combat.player_vats_blows()));
        // At least one round's AP, else it would end as it began.
        if !stays(ready.ap_now - ready.entry_ap as f32, cost) {
            return refuse_enter(v, Refusal::ActionPoints.message(), &mut hud, &mut sounds);
        }
        deduct_entry_ap(script.as_deref_mut(), &mut sim, ready.entry_ap);
        let sight_fov = combat.sight_fov().filter(|&(id, _)| id == w.id).map_or(0.0, |(_, f)| f);
        v.weapon = Some(InHand { id: w.id, reach: w.reach, style: w.style, melee_reach: w.melee_reach, sight_fov, skill: ready.skill, hit: combat.rules.vats_hit, special: None });
        v.style = VatsStyle::RealTime;
        v.preview = Preview::default();
        v.rt = Some(Rt { cost, melee, ..Default::default() });
        v.stats.entered += 1;
        sounds.play(v, "UIVATSEnter");
        info!(
            "vats realtime: on ({}, {:.1} AP a {} ({:.0} an attack), {} AP)",
            w.edid,
            cost,
            if melee { "blow" } else { "round" },
            w.cost,
            ready.ap_raw.map_or_else(|| "unlimited".to_string(), |a| format!("{:.0}", a.0))
        );
        return;
    }
    // What left since the last frame takes its AP, and the stay drains more [design: the
    // fork owner 2026-12-11, "drains per shot, plus a slow drain the whole time you're
    // in VATS"].
    let (cost, melee, out) = match v.rt.as_mut() {
        Some(rt) => (rt.cost, rt.melee, std::mem::take(&mut rt.out)),
        None => return,
    };
    for o in out {
        let ap = ap_to_mark(script.as_deref_mut(), &mut sim);
        let take = spent(ap, cost, o.rounds);
        take_ap(script.as_deref_mut(), &mut sim, take);
        for _ in 0..o.rounds {
            v.record_roll(o.hit);
        }
        v.fired += o.rounds;
        v.stats.shots += o.rounds;
        v.spent += take;
        v.stats.ap_spent += take;
        info!(
            "vats realtime: {} at {} {}: {:.0}% to hit: {} (rolled {:.0}){}, {take:.1} AP",
            if melee { "blow" } else { "shot" },
            o.name,
            o.part,
            o.chance,
            if o.hit { "hit" } else { "missed" },
            o.rolled,
            if o.rounds > 1 { format!(", {} rounds", o.rounds) } else { String::new() },
        );
    }
    let ap = ap_to_mark(script.as_deref_mut(), &mut sim);
    take_ap(script.as_deref_mut(), &mut sim, drained(ap, time.delta_secs()));
    let ap = ap_to_mark(script.as_deref_mut(), &mut sim);
    let dead = script.as_deref().and_then(|s| s.rt.as_ref()).is_some_and(|rt| rt.game.is_dead(FormId::PLAYER_REF));
    let pad_back = playing && input.pads.iter().any(|g| g.just_pressed(GamepadButton::East));
    let why = if ask {
        Some("V pressed again")
    } else if pad_back {
        Some("B pressed")
    } else if !playing {
        Some("a menu opened")
    } else if dead {
        Some("the player died")
    } else if locks.fighting {
        Some("a script disabled fighting")
    } else if !control.weapon_out || v.weapon.as_ref().map(|w| w.id) != combat.player_weapon() {
        Some("the weapon left the hand")
    } else if !stays(ap, cost) {
        Some(OUT_OF_AP)
    } else {
        None
    };
    if let Some(why) = why {
        if why == OUT_OF_AP {
            hud.show(Refusal::ActionPoints.message().to_string());
            sounds.play(v, "UIVATSInsufficientAP");
        }
        return leave(v, why, &mut sounds);
    }
    // The part lit: Mark and Fire's preview of the actor at the crosshair, one part of it.
    preview(v, &combat, &parts, None, None, script.as_deref_mut(), &mut sim, &mut phys, &player, &control, None);
    let mate = |actor: u32| mates.as_deref().is_some_and(|m| m.mates.iter().any(|x| x.reference == actor));
    if v.preview.target.and_then(ClassicTarget::actor).is_some_and(mate) {
        v.preview = Preview::default();
    }
    let (from, dir) = Crosshair::ray(control.crosshair.as_ref(), player.eye(), player.look_dir());
    let points: Vec<[f32; 3]> = v.preview.parts.iter().map(|p| p.spot.point).collect();
    let under = v.preview.parts.iter().position(|p| p.under);
    let lit = v.preview.target.and_then(ClassicTarget::actor).and_then(|actor| lit_part(under, from, dir, &points).map(|i| (actor, i)));
    for (i, p) in v.preview.parts.iter_mut().enumerate() {
        let on = lit.is_some_and(|(_, l)| l == i);
        (p.under, p.shown) = (on, on);
    }
    let lit_now = lit.and_then(|(actor, i)| v.preview.parts.get(i).map(|p| (actor, p.part)));
    // A roll for the lit part, kept while it stays lit; another part rolls afresh.
    let stale = v.rt.as_ref().is_some_and(|rt| rt.lit != lit_now);
    if stale {
        if let Some((actor, i)) = lit {
            let p = &v.preview.parts[i];
            debug!("vats realtime: lit {} {actor:08X} {} {}", p.spot.name, p.spot.part, chance_text(p.spot.chance));
        }
    }
    let need_roll = lit_now.is_some() && (stale || v.rt.as_ref().is_some_and(|rt| rt.next.is_none()));
    let fresh = need_roll.then(|| {
        let u = v.two().0;
        let draws: [(f32, f32); MISS_DRAWS] = std::array::from_fn(|_| v.two());
        (u, draws)
    });
    let Some(rt) = v.rt.as_mut() else { return };
    rt.lit = lit_now;
    if stale {
        rt.next = None;
    }
    if let Some((u, draws)) = fresh {
        rt.next = Some(Roll { u, draws });
    }
    rt.shown = None;
    rt.blow = None;
    let (Some((actor, i)), Some(roll)) = (lit, rt.next.clone()) else { return };
    let (point, chance, name, part) = {
        let s = &v.preview.parts[i].spot;
        (s.point, s.chance, s.name.clone(), s.part.clone())
    };
    // The roll on the chance shown now (§17.4); the test aid forces it.
    let hit = forced_roll().unwrap_or_else(|| rolled_hit(chance, roll.u));
    let shown = Out { name, part, chance, rolled: roll.u * 100.0, hit, rounds: 1 };
    let eye = player.eye();
    if melee {
        // Within the swing's reach across the ground, as Mark and Fire's blow (§16.2).
        let close = v.weapon.as_ref().map_or(0.0, |w| w.melee_reach) + CLOSE_SLACK;
        let flat = ((point[0] - eye[0]).powi(2) + (point[1] - eye[1]).powi(2)).sqrt();
        if let Some(rt) = v.rt.as_mut().filter(|_| flat <= close) {
            rt.blow = Some((actor, point, close, hit));
            rt.shown = Some(shown);
        }
        return;
    }
    if !control.trigger {
        return;
    }
    let aim = if hit {
        point
    } else {
        // Wide of the part, on a line that meets the target nowhere [design: the fork
        // owner 2026-12-11, "show the bullet actually going wide"].
        let filter = shot_filter(&phys);
        wide_point(eye, point, &roll.draws, |p| {
            let d = [p[0] - eye[0], p[1] - eye[1], p[2] - eye[2]];
            let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1e-3);
            let met = phys.ray(eye, [d[0] / len, d[1] / len, d[2] / len], REACH, filter.clone());
            met.is_some_and(|h| matches!(h.owner, Owner::Actor { form_id, .. } if form_id == actor))
        })
    };
    v.rt_aim = Some(aim);
    if let Some(rt) = v.rt.as_mut() {
        rt.shown = Some(shown);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_part_nearest_the_crosshair_is_lit_when_none_is_under_it() {
        let parts = [[100.0, 30.0, 0.0], [100.0, 5.0, 0.0], [100.0, -20.0, 0.0]];
        assert_eq!(lit_part(None, [0.0; 3], [1.0, 0.0, 0.0], &parts), Some(1));
        // The part the ray strikes wins over a nearer centre.
        assert_eq!(lit_part(Some(2), [0.0; 3], [1.0, 0.0, 0.0], &parts), Some(2));
        // Nothing behind the eye.
        assert_eq!(nearest([0.0; 3], [1.0, 0.0, 0.0], &[[-100.0, 0.0, 0.0]]), None);
        assert_eq!(nearest([0.0; 3], [1.0, 0.0, 0.0], &[]), None);
    }

    #[test]
    fn the_shown_percentage_is_the_marks_chance_and_falls_with_range() {
        let gun = InHand { id: FormId(1), reach: REACH, style: AttackStyle::Single, melee_reach: 75.0, sight_fov: 0.0, skill: 50.0, hit: HitTuning::default(), special: None };
        let head = Spot { point: [500.0, 0.0, 0.0], base: 30.0, size: SIZE_TORSO, ..Default::default() };
        let near = chance_of(&head, &gun, [0.0; 3], Some(2.0));
        let far = chance_of(&Spot { point: [3000.0, 0.0, 0.0], ..head.clone() }, &gun, [0.0; 3], Some(2.0));
        assert!(near > far && far >= 0.0 && near <= 100.0, "{near} {far}");
        let mut text = String::new();
        preview_text(&mut text, "Head", near, true);
        assert_eq!(text, format!("[Head {near:.0}%]"));
    }

    #[test]
    fn a_round_takes_the_attacks_ap_shared_over_its_rounds() {
        // The owner's example: a 3-shot burst costing 9 AP is 3 AP a shot.
        let burst = AttackStyle::Burst { shots: 3, interval: 0.1 };
        assert_eq!(round_cost(9.0, rounds_of(burst, 1)), 3.0);
        // A single shot, a shotgun's pellets included, takes the whole attack's.
        assert_eq!(round_cost(20.0, rounds_of(AttackStyle::Single, 1)), 20.0);
        // A swing takes its own; an automatic blade's blows share it.
        assert_eq!(round_cost(15.0, rounds_of(AttackStyle::Melee, 1)), 15.0);
        assert_eq!(round_cost(30.0, rounds_of(AttackStyle::Melee, 5)), 6.0);
        // No rounds count as one.
        assert_eq!(round_cost(12.0, 0), 12.0);
        // Ten rounds of a 4-round SMG burst of 25 AP take 62.5.
        let smg = AttackStyle::Burst { shots: 4, interval: 1.0 / 9.0 };
        assert!((spent(100.0, round_cost(25.0, rounds_of(smg, 1)), 10) - 62.5).abs() < 1e-4);
    }

    #[test]
    fn the_ap_drain_slowly_and_never_below_none() {
        assert!((drained(70.0, 1.0) - DRAIN).abs() < 1e-6);
        assert!((drained(70.0, 0.5) - DRAIN * 0.5).abs() < 1e-6);
        // A 70 AP bar lasts 35 s with no shots.
        let (mut ap, mut t) = (70.0_f32, 0.0_f32);
        while ap > 0.0 && t < 100.0 {
            ap -= drained(ap, 0.1);
            t += 0.1;
        }
        assert!((t - 35.0).abs() < 0.2, "{t}");
        assert_eq!(drained(0.5, 1.0), 0.5, "no more than is left");
        assert_eq!(drained(10.0, -1.0), 0.0);
        // Rounds take no more than is left either.
        assert_eq!(spent(5.0, 3.0, 2), 5.0);
        assert_eq!(spent(-1.0, 3.0, 2), 0.0);
    }

    #[test]
    fn the_style_ends_when_the_ap_fall_below_one_round() {
        assert!(stays(3.0, 3.0));
        assert!(stays(9.0, 3.0));
        assert!(!stays(2.9, 3.0));
        assert!(!stays(0.0, 0.5));
        // Unlimited AP (god mode) never end it.
        assert!(stays(f32::INFINITY, 25.0));
    }

    #[test]
    fn a_miss_goes_wide_of_every_part_of_the_target() {
        let (eye, point) = ([0.0; 3], [1000.0, 0.0, 0.0]);
        let draws = [(0.0, 0.5), (0.5, 0.1), (1.0, 0.9)];
        let away = |p: [f32; 3]| ((p[1] - point[1]).powi(2) + (p[2] - point[2]).powi(2)).sqrt();
        // A small target: the first draw misses it.
        let p = wide_point(eye, point, &draws, |p| away(p) < 30.0);
        assert_eq!(p, miss_point(eye, point, 0.0, 0.5));
        // A big one, 100 units every way: the draws go wider until the line clears it.
        let p = wide_point(eye, point, &draws, |p| away(p) < 100.0);
        assert!(away(p) >= 100.0, "{}", away(p));
    }

    #[test]
    fn a_rounds_roll_is_spent_once_and_the_next_rolls_afresh() {
        let mut rt = Rt { cost: 3.0, next: Some(Roll { u: 0.2, draws: [(0.0, 0.0); MISS_DRAWS] }), ..Default::default() };
        // Nothing shown (the trigger let go): nothing is spent.
        rt.fired(2);
        assert!(rt.out.is_empty() && rt.next.is_some());
        rt.shown = Some(Out { name: "Raider".into(), part: "Head".into(), chance: 50.0, rolled: 20.0, hit: true, rounds: 1 });
        rt.fired(2);
        assert_eq!(rt.out.len(), 1);
        assert_eq!(rt.out[0].rounds, 2);
        assert!(rt.next.is_none() && rt.shown.is_none() && rt.blow.is_none());
    }

    #[test]
    fn bs_controls_stay_held_back_until_b_is_let_go() {
        assert!(held_back(true, false, false), "on: held back");
        assert!(held_back(false, true, true), "left with B: still held while B is down");
        assert!(!held_back(false, true, false), "B let go: free again");
        assert!(!held_back(false, false, true), "B outside real time is B");
    }

    /// The systems' parameters do not conflict (bevy's B0002 is a panic when the system
    /// is first built, which no other test here does) [observed: the first laptop run,
    /// `frame` wrote `ControlHold` while its `ControlInput` read it].
    #[test]
    fn the_systems_parameters_do_not_conflict() {
        use bevy::ecs::system::IntoSystem;
        let mut world = World::new();
        let mut a = IntoSystem::into_system(frame);
        a.initialize(&mut world);
        let mut b = IntoSystem::into_system(hold_b);
        b.initialize(&mut world);
    }

}
