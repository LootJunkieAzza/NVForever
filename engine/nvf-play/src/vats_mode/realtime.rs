//! The real-time V.A.T.S. style (docs/design/vats-mode.md §22) [design: the fork owner
//! 2026-12-10, "it should use the pre existing limb highlighting logic that nvf uses for
//! the classic, though aiming should be done with the mouse or right stick and there
//! should be no marking - it is just a percentage based auto aim, movement should be
//! enabled"].
//!
//! - **On and off**: V (`Control::Vats`) with the style chosen and a gun in hand turns it
//!   on; V again, or B on a controller, turns it off; so does putting the gun away,
//!   another weapon, a menu, a script's lock on fighting or death. The mode itself stays
//!   off ([`Phase::Off`]): the world runs at its own speed, the player walks and turns
//!   the view as always, and nothing is held back from the game.
//! - **The lit limb**: the actor under the crosshair, else the nearest within
//!   [`PREVIEW_CONE`] (`preview_target`, Mark and Fire's preview), and of its parts the
//!   one under the crosshair, else the one nearest the crosshair's line ([`nearest`]).
//!   That part is lit by nvforever's `vats_highlight` (`VatsMode::highlighted`), and its
//!   chance is the one label drawn (`draw_previews`), worked out as Mark and Fire's are
//!   (§17). Other co-op players are never lit.
//! - **A shot**: a pull of the trigger with a part lit, the weapon ready to fire and the
//!   attack's AP left is rolled on the shown chance (§17.4): a hit goes straight at the
//!   part, a miss wide of it (`miss_point`), through `crate::combat::fire` as a marked
//!   shot does (`VatsMode::take_shot`); the AP are spent as a mark's are. Without a part
//!   lit or without the AP, the pull is an ordinary shot.
//!
//! Log: `vats realtime: on (...)`, `vats realtime: off (<why>)`, `vats realtime: shot at
//! <name> <part>: <chance>% to hit: hit|missed (rolled <r>), <cost> AP`.

use super::*;
use crate::coop_mates::SocialMates;

/// The style's state while it is on.
#[derive(Debug, Default, Clone)]
pub(super) struct Rt {
    /// The actor and part lit now.
    pub lit: Option<(u32, Option<u8>)>,
    /// What one attack takes, AP (after the Action Point Cost perks).
    cost: f32,
    /// The trigger was held last frame (a shot is a fresh pull).
    trigger_was: bool,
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

/// Whether a pull becomes a real-time V.A.T.S. shot: a fresh pull, a part lit, the weapon
/// ready and the attack's AP left.
pub fn auto_aims(pulled: bool, lit: bool, ready: bool, ap: f32, cost: f32) -> bool {
    pulled && lit && ready && ap >= cost
}

fn leave(v: &mut VatsMode, why: &str, sounds: &mut Sounds) {
    if v.rt.take().is_some() {
        v.preview = Preview::default();
        sounds.play(v, "UIVATSExit");
        info!("vats realtime: off ({why})");
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn frame(
    (real, state, locks): (Res<Time<Real>>, Res<State<PlayState>>, Res<ControlLocks>),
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
    let ask = std::mem::take(&mut v.rt_ask);
    let Some(combat) = combat else { return };
    let playing = *state.get() == PlayState::Playing;
    if v.rt.is_none() {
        if !ask || v.phase != Phase::Off {
            return;
        }
        // On: a gun in hand (the attack goes out as a marked shot does).
        let allowed = playing && !locks.fighting && control.weapon_out;
        let ready = match validate_enter(VatsStyle::RealTime, &combat, script.as_deref_mut(), &mut sim, phys.world.params.gravity, allowed) {
            Ok(r) if matches!(r.weapon.style, AttackStyle::Single | AttackStyle::Burst { .. }) => r,
            Ok(_) => return refuse_enter(v, "Real-time V.A.T.S. needs a gun.", &mut hud, &mut sounds),
            Err(why) => return refuse_enter(v, why, &mut hud, &mut sounds),
        };
        deduct_entry_ap(script.as_deref_mut(), &mut sim, ready.entry_ap);
        let w = ready.weapon;
        let sight_fov = combat.sight_fov().filter(|&(id, _)| id == w.id).map_or(0.0, |(_, f)| f);
        v.weapon = Some(InHand { id: w.id, reach: w.reach, style: w.style, melee_reach: w.melee_reach, sight_fov, skill: ready.skill, hit: combat.rules.vats_hit, special: None });
        v.style = VatsStyle::RealTime;
        v.preview = Preview::default();
        v.rt = Some(Rt { lit: None, cost: w.cost, trigger_was: control.trigger });
        v.stats.entered += 1;
        sounds.play(v, "UIVATSEnter");
        info!("vats realtime: on ({}, {:.0} AP a shot, {} AP)", w.edid, w.cost, ready.ap_raw.map_or_else(|| "unlimited".to_string(), |a| format!("{:.0}", a.0)));
        return;
    }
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
    } else {
        None
    };
    if let Some(why) = why {
        return leave(v, why, &mut sounds);
    }
    // The part lit: Mark and Fire's preview of the actor at the crosshair, one part of it.
    preview(v, &combat, &parts, None, script.as_deref_mut(), &mut sim, &mut phys, &player, &control, None);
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
    let (pulled, cost) = match v.rt.as_mut() {
        Some(rt) => {
            let pulled = control.trigger && !rt.trigger_was;
            rt.trigger_was = control.trigger;
            if rt.lit != lit_now {
                if let Some((actor, i)) = lit {
                    let p = &v.preview.parts[i];
                    debug!("vats realtime: lit {} {actor:08X} {} {}", p.spot.name, p.spot.part, chance_text(p.spot.chance));
                }
            }
            rt.lit = lit_now;
            (pulled, rt.cost)
        }
        None => return,
    };
    let Some((_, i)) = lit.filter(|_| pulled) else { return };
    let ready = combat.player_attack_ready() && !combat.player_reloading();
    let ap = ap_to_mark(script.as_deref_mut(), &mut sim);
    if !auto_aims(pulled, true, ready, ap, cost) {
        if ready && ap < cost {
            sounds.play(v, "UIVATSInsufficientAP");
            info!("vats realtime: {ap:.0} AP, the shot needs {cost:.0}: an ordinary shot");
        }
        return;
    }
    let (point, chance, name, part) = {
        let s = &v.preview.parts[i].spot;
        (s.point, s.chance, s.name.clone(), s.part.clone())
    };
    let (rolled, hit) = v.roll(chance);
    let aim = if hit {
        point
    } else {
        let (u1, u2) = v.two();
        miss_point(player.eye(), point, u1, u2)
    };
    v.shot = Some(aim);
    v.fired += 1;
    v.stats.shots += 1;
    if !crate::combat::god_mode() {
        if let Some(rt) = script.as_deref_mut().and_then(|s| s.rt.as_mut()) {
            with_world(rt, &mut sim, |rt| fnv_game::functions::add_actor_value_damage(&mut rt.game, FormId::PLAYER_REF, ACTION_POINTS, cost as f64));
        }
    }
    v.spent += cost;
    v.stats.ap_spent += cost;
    info!("vats realtime: shot at {name} {part}: {chance:.0}% to hit: {} (rolled {rolled:.0}), {cost:.0} AP", if hit { "hit" } else { "missed" });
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
    fn a_pull_auto_aims_only_with_a_part_lit_the_gun_ready_and_the_ap() {
        assert!(auto_aims(true, true, true, 30.0, 25.0));
        assert!(!auto_aims(false, true, true, 30.0, 25.0), "held, not pulled");
        assert!(!auto_aims(true, false, true, 30.0, 25.0), "nothing lit: an ordinary shot");
        assert!(!auto_aims(true, true, false, 30.0, 25.0), "between shots");
        assert!(!auto_aims(true, true, true, 20.0, 25.0), "too few AP");
        // The roll is the marks' roll on the shown chance.
        assert!(rolled_hit(100.0, 0.99));
        assert!(!rolled_hit(0.0, 0.0));
        assert!(rolled_hit(60.0, 0.5) && !rolled_hit(40.0, 0.5));
    }
}
