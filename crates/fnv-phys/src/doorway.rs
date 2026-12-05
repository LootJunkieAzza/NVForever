//! The passage through an open seamless door (#5771, docs/design/seamless-doors.md): while
//! a door pair stands open, a character in the doorway walks on into whatever stands behind
//! the opening (a door set in a solid facade has wall there) until it crosses the opening's
//! plane, where the game moves it into the place beyond (`nvf_play::seamless`).
//!
//! The references that block the opening (the wall behind it, the door's frame and leaf,
//! the floor under it: [`PhysWorld::passage`]) do not stop a character's horizontal sweeps
//! while it stands in the passage ([`Doorway::inside`]); its support, its vertical moves and
//! its settling still meet them, and its centre keeps within the opening's width
//! ([`Doorway::clamp_lateral`]), so it never walks into the wall beside the opening. The
//! controller reads [`crate::Character::doorway`] at every step (`crate::character`).
//!
//! Everything here is NVForever's own design [design, #5771]: the original game shows a
//! loading screen at every load door.

use crate::layers::LayerSet;
use crate::world::{Filter, Key, Owner, PhysWorld};
use fnv_collide::{Iso, Shape};
use fnv_world::doorway::DoorFrame;
use std::sync::Arc;

/// A passage reaches this far in front of the opening's plane beyond the character's radius
/// (`front` = radius + this), game units [design, #5771].
pub const FRONT_MARGIN: f32 = 8.0;
/// How far behind the opening's plane [`PhysWorld::passage`] looks for the far face of what
/// stands behind it, game units [design, #5771].
pub const BACK_REACH: f32 = 64.0;
/// A character is in the passage while its centre is within the opening's width less its
/// radius, and this much more (pressed against a jamb) [design, #5771].
pub const SIDE_SLACK: f32 = 2.0;
/// The passage reaches this far under the opening's bottom: a step down at the threshold
/// (the characters' step height, `CharacterParams::step_height`'s default) [design, #5771].
pub const BELOW: f32 = 24.0;
/// The heights of the rays that find the far face behind the opening, shares of its height
/// [design, #5771].
const RAY_HEIGHTS: [f32; 3] = [0.25, 0.5, 0.75];

/// The passage through one open door's opening, for one character's size.
#[derive(Debug, Clone, PartialEq)]
pub struct Doorway {
    /// The opening, game space. Its half width may be less than the door's own: a pair's
    /// passages take the narrower of its two openings, so a character within one is within
    /// the other after the crossing.
    pub frame: DoorFrame,
    /// The references whose collision does not stop the character's horizontal sweeps in the
    /// passage, sorted.
    pub bypass: Arc<[u32]>,
    /// How far in front of the opening's plane (frame-local `n`) and behind it the passage
    /// reaches, game units.
    pub front: f32,
    pub back: f32,
}

impl Doorway {
    /// Whether a character `radius` wide with its feet at `feet` stands in the passage: its
    /// centre within the opening's width less its radius (and [`SIDE_SLACK`]), between `back`
    /// behind the opening's plane and `front` in front of it, its feet from [`BELOW`] under the
    /// opening's bottom up to its top.
    pub fn inside(&self, feet: [f32; 3], radius: f32) -> bool {
        let [u, n, z] = self.frame.local(feet);
        u.abs() <= self.frame.half_width - radius + SIDE_SLACK && n > -self.back && n < self.front && (-BELOW..=self.frame.height).contains(&z)
    }

    /// `feet` with the centre kept within the opening's width: at most `half_width - radius`
    /// (never less than 0) to either side of its middle; the depth and the height as they are.
    pub fn clamp_lateral(&self, feet: [f32; 3], radius: f32) -> [f32; 3] {
        let limit = (self.frame.half_width - radius).max(0.0);
        let [u, n, z] = self.frame.local(feet);
        if u.abs() <= limit {
            return feet;
        }
        let [x, y, _] = self.frame.world([u.clamp(-limit, limit), n, z]);
        [x, y, feet[2]]
    }
}

impl PhysWorld {
    /// The passage through `opening`, door `door`'s, for a character `radius` wide that passes
    /// through the layers in `ignore` (`Character::ignore_layers`). It reaches
    /// [`FRONT_MARGIN`] beyond the radius in front of the opening's plane, and behind it to the
    /// far face of what stands there plus the radius: where three rays cast back towards the
    /// opening from [`BACK_REACH`] behind it, through its middle at a quarter, a half and three
    /// quarters of its height, first meet something (the door itself left out; a ray that
    /// starts inside a solid finds it reaching past the reach). It passes the references whose
    /// collision lies in that box over the opening's width, from [`BELOW`] under its bottom up
    /// to its top, and the door itself; actors, moving bodies, the landscape and the ignored
    /// layers are not passed. `None` when the opening is too narrow for the character or its
    /// frame is not a finite one [design, #5771].
    pub fn passage(&mut self, door: u32, opening: &DoorFrame, radius: f32, ignore: LayerSet) -> Option<Doorway> {
        let finite = opening.origin.iter().chain(&opening.n).chain(&[opening.half_width, opening.height, radius]).all(|v| v.is_finite());
        if !finite || opening.height <= 0.0 || opening.half_width - radius + SIDE_SLACK < 0.0 {
            return None;
        }
        let front = radius + FRONT_MARGIN;
        let fixed = Filter { exclude: vec![Key::Ref(door)], no_terrain: true, no_dynamic: true, no_actors: true, exclude_layers: ignore };
        let q = self.queries_no_hitvol();
        let towards = [opening.n[0], opening.n[1], 0.0];
        let deepest = RAY_HEIGHTS
            .iter()
            .filter_map(|share| q.ray(opening.world([0.0, -BACK_REACH, opening.height * share]), towards, BACK_REACH + front, &fixed))
            .map(|hit| BACK_REACH - hit.distance)
            .fold(0.0f32, f32::max);
        let back = deepest + radius;
        let (n, u) = (opening.n, opening.u());
        let half = [(front + back) * 0.5, opening.half_width, (opening.height + BELOW) * 0.5];
        // The box's x along `n` and y along `u` (`n × u = +z`, a turn).
        let at = Iso { translation: opening.world([0.0, (front - back) * 0.5, (opening.height - BELOW) * 0.5]), rotation: [n[0], u[0], 0.0, n[1], u[1], 0.0, 0.0, 0.0, 1.0] };
        let fixed = Filter { exclude: Vec::new(), ..fixed };
        let found = q.overlap(&Shape::Box { half_extents: half }, &at, &fixed).ok()?;
        let mut bypass: Vec<u32> = found.into_iter().filter_map(|o| if let Owner::Ref { form_id, .. } = o { Some(form_id) } else { None }).chain([door]).collect();
        bypass.sort_unstable();
        bypass.dedup();
        Some(Doorway { frame: *opening, bypass: bypass.into(), front, back })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::character::{CharacterInput, CharacterParams};
    use crate::world::{PhysParams, RefPose};
    use fnv_collide::{CollisionObject, Motion};

    const FLOOR: u32 = 1;
    const WALL: u32 = 2;
    const DOOR: u32 = 3;

    /// An opening 100 wide and 200 high at the origin, its front towards +y (so `+u` is -x).
    fn opening() -> DoorFrame {
        DoorFrame { origin: [0.0; 3], n: [0.0, 1.0], half_width: 50.0, height: 200.0 }
    }

    fn passage() -> Doorway {
        Doorway { frame: opening(), bypass: Arc::from([WALL]), front: 30.0, back: 40.0 }
    }

    /// #5771: a character is in the passage while its centre keeps within the opening's
    /// width less its radius (and a little slack), between the passage's depths before and
    /// behind the opening, and its feet are on the opening's floor or a step below it; kept
    /// to the width, its centre moves sideways only.
    #[test]
    fn a_character_is_in_the_passage_within_the_openings_width_and_depth() {
        let d = passage();
        let r = 22.0;
        assert!(d.inside([0.0, 0.0, 0.0], r));
        assert!(d.inside([-(50.0 - r + SIDE_SLACK), 10.0, 0.0], r) && !d.inside([-(50.0 - r + SIDE_SLACK + 0.1), 10.0, 0.0], r), "the width");
        assert!(d.inside([0.0, 29.9, 0.0], r) && !d.inside([0.0, 30.0, 0.0], r), "in front");
        assert!(d.inside([0.0, -39.9, 0.0], r) && !d.inside([0.0, -40.0, 0.0], r), "behind");
        assert!(d.inside([0.0, 0.0, -BELOW], r) && !d.inside([0.0, 0.0, -BELOW - 0.1], r), "a step below the threshold");
        assert!(d.inside([0.0, 0.0, 200.0], r) && !d.inside([0.0, 0.0, 200.1], r), "the floor above");
        // Kept to the width: the centre comes back to `half_width - radius`, the depth and the
        // height as they were; within it, nothing moves.
        assert_eq!(d.clamp_lateral([10.0, -5.0, 3.0], r), [10.0, -5.0, 3.0]);
        let kept = d.clamp_lateral([-40.0, -5.0, 3.0], r);
        assert!((kept[0] + 28.0).abs() < 1e-4 && (kept[1] + 5.0).abs() < 1e-4 && kept[2] == 3.0, "{kept:?}");
        let kept = d.clamp_lateral([33.0, 12.0, 0.0], r);
        assert!((kept[0] - 28.0).abs() < 1e-4 && (kept[1] - 12.0).abs() < 1e-4, "{kept:?}");
        // An opening narrower than the character: held on its middle line.
        let narrow = Doorway { frame: DoorFrame { half_width: 15.0, ..opening() }, ..passage() };
        assert!(narrow.clamp_lateral([4.0, 0.0, 0.0], r)[0].abs() < 1e-4);
        // Turned: the width runs along the frame's own `u`.
        let turned = Doorway { frame: DoorFrame { origin: [100.0, 50.0, 10.0], n: [1.0, 0.0], ..opening() }, ..passage() };
        assert!(turned.inside([105.0, 50.0 + 25.0, 10.0], r) && !turned.inside([105.0, 50.0 + 31.0, 10.0], r));
        let kept = turned.clamp_lateral([95.0, 50.0 - 40.0, 12.0], r);
        assert!((kept[0] - 95.0).abs() < 1e-4 && (kept[1] - (50.0 - 28.0)).abs() < 1e-4 && kept[2] == 12.0, "{kept:?}");
    }

    /// A static box of reference `id` at `at` (half extents `half`).
    fn place(world: &mut PhysWorld, id: u32, boxes: &[([f32; 3], [f32; 3])]) {
        let objects: Vec<CollisionObject> = boxes
            .iter()
            .map(|&(at, half)| CollisionObject {
                node: None,
                node_block: 0,
                node_transform: Iso::IDENTITY,
                body_transform: Iso { translation: at, rotation: Iso::IDENTITY.rotation },
                motion: Motion::Static,
                layer: crate::layers::STATIC,
                mass: 0.0,
                friction: 0.5,
                restitution: 0.0,
                shape: Shape::Box { half_extents: half }.into(),
                shell: 0.0,
                material: None,
                wind: false,
            })
            .collect();
        world.add_ref(&RefPose { form_id: id, position: [0.0; 3], rotation: Iso::IDENTITY.rotation, scale: 1.0 }, &objects);
    }

    /// A floor, and a wall 16 thick in the plane `y` 0..-16 with a door's opening 100 wide cut
    /// into it, closed behind by more of the wall 8 deep: a door set in a solid facade, the
    /// wall one reference.
    fn facade() -> PhysWorld {
        let mut world = PhysWorld::new(PhysParams::default());
        place(&mut world, FLOOR, &[([0.0, 0.0, -10.0], [600.0, 600.0, 10.0])]);
        place(&mut world, WALL, &[([-150.0, -8.0, 120.0], [100.0, 8.0, 120.0]), ([150.0, -8.0, 120.0], [100.0, 8.0, 120.0]), ([0.0, -12.0, 120.0], [50.0, 4.0, 120.0])]);
        world.step();
        world
    }

    /// Walk a character from `from` at `velocity` for `secs`; its feet at each step.
    fn walk(world: &mut PhysWorld, from: [f32; 3], doorway: Option<Doorway>, velocity: [f32; 2], secs: f32) -> Vec<[f32; 3]> {
        let mut c = world.add_character(9, CharacterParams::default(), from);
        c.doorway = doorway;
        for _ in 0..10 {
            world.move_character(&mut c, CharacterInput::default());
            world.step();
        }
        let steps = (secs / world.params.dt).round() as usize;
        let path = (0..steps)
            .map(|_| {
                world.move_character(&mut c, CharacterInput { velocity, ..Default::default() });
                world.step();
                c.feet
            })
            .collect();
        world.remove_character(c);
        path
    }

    /// #5771: walking into a door set in a solid wall, a character stops at the wall; with the
    /// door's passage it walks on through the wall behind the opening, standing on the floor
    /// all the way, and its centre keeps within the opening's width, never in the wall beside
    /// it. The passage finds the wall's far face and passes the wall, the floor and the door.
    #[test]
    fn a_character_walks_through_the_wall_behind_an_open_door_only_by_its_passage() {
        let mut world = facade();
        let r = CharacterParams::default().radius;
        let d = world.passage(DOOR, &opening(), r, crate::layers::character_ignores()).expect("wide enough");
        assert_eq!(&*d.bypass, &[FLOOR, WALL, DOOR]);
        assert!((d.front - (r + FRONT_MARGIN)).abs() < 1e-4);
        assert!((d.back - (16.0 + r)).abs() < 0.1, "the wall's far face 16 behind the opening, and the radius: {}", d.back);
        assert!(world.passage(DOOR, &DoorFrame { half_width: 15.0, ..opening() }, r, crate::layers::character_ignores()).is_none(), "too narrow");

        let ahead = walk(&mut world, [0.0, 100.0, 1.0], None, [0.0, -150.0], 2.0);
        let stop = ahead.last().copied().unwrap();
        assert!(stop[1] > -8.0 + r - 1.0 && stop[1] < -8.0 + r + 2.0, "stopped at the wall behind the opening: {stop:?}");

        let through = walk(&mut world, [0.0, 100.0, 1.0], Some(d.clone()), [0.0, -150.0], 2.0);
        let end = through.last().copied().unwrap();
        assert!(end[1] < -16.0 - r - 50.0, "through the wall: {end:?}");
        assert!(through.iter().all(|p| p[2].abs() < 2.0), "on the floor all the way");

        // At a slant towards the wall beside the opening: held within the width while in the
        // passage, then on through.
        let slant = walk(&mut world, [0.0, 40.0, 1.0], Some(d.clone()), [-110.0, -110.0], 1.5);
        let limit = opening().half_width - r;
        assert!(slant.iter().filter(|p| d.inside(**p, r)).count() > 10, "it was in the passage");
        assert!(slant.iter().filter(|p| p[1] > -d.back && p[1] < d.front).all(|p| p[0] >= -limit - 1e-3), "{slant:?}");
        assert!(slant.last().unwrap()[1] < -16.0 - r, "{:?}", slant.last());
    }
}
