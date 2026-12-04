//! Drawing doors that open in place: a DOOR reference without XTEL whose model has
//! "Open" and "Close" sequences is spawned with its node hierarchy (world.rs) and posed
//! every frame its state changes from `nvf_play::doors::Doors`, the clock the physics
//! and waiting actors follow too (docs/design/navmesh.md §6.1, docs/spec-notes/doors.md).
//! At rest a door holds the end of "Open" when open, and its stored pose when closed,
//! which is the end of "Close" for 606 of 610 keyframed door bodies [observed, doors.md
//! §1]; the Lucky 38's outer door's "Close" holds it open (`DoorMotion::closed`, #1541).
//!
//! Seamless doors (#5771, docs/design/seamless-doors.md): with the `seamless-doors` row on,
//! a seamless door's load door is drawn so too when its model has the two sequences
//! (world.rs `drawn_with_door_rig`), and a single leaf with no sequence under a [`LeafRig`]
//! that turns it about one of its vertical edges ([`pose_leaves`]). Both go by the same
//! clock, as load doors (`Doors::register_load_door`) [design, #5771].

use bevy::prelude::*;
use fnv_collide::swing::{leaf_hinges, leaf_turn, swing_angle};
use fnv_world::doorway::DoorFrame;
use fnv_world::transform::ref_rotation;
use nvf_assets::anim_play::Playing;
use nvf_assets::model::PreparedModel;
use nvf_play::doors::{initial_open, DoorTiming, Doors, LEAF_SWING_SECS};
use nvf_play::seamless::{LeafSwing, Staged};
use nvf_play::sim::SimState;
use std::collections::HashMap;
use std::sync::Arc;

/// On the root of a drawn door that opens in place.
#[derive(Component)]
pub struct DoorRig {
    pub form_id: u32,
    model: Arc<PreparedModel>,
    source: String,
    /// The rig's node entities by name.
    nodes: HashMap<String, Entity>,
    /// ONAM "Open by Default" of the placement.
    open_by_default: bool,
    /// A seamless door's load door, drawn with its rig while the row is on (#5771).
    load: bool,
    /// The sequence (true: "Open") and time last shown.
    shown: Option<(bool, f32)>,
}

impl DoorRig {
    pub fn new(form_id: u32, model: Arc<PreparedModel>, source: &str, nodes: HashMap<String, Entity>, open_by_default: bool, load: bool) -> DoorRig {
        DoorRig { form_id, model, source: source.to_string(), nodes, open_by_default, load, shown: None }
    }

    fn timing(&self) -> Option<DoorTiming> {
        let d = self.model.rig.as_ref()?.door.as_ref()?;
        Some(DoorTiming::new((d.open.start, d.open.stop, &d.open.text_keys), (d.close.start, d.close.stop, &d.close.text_keys)))
    }
}

/// [design, #5771] A seamless door's single leaf (a load door whose model has no sequence,
/// `fnv_world::doorway::DoorKind::Leaf`), drawn while the `seamless-doors` row is on: on the
/// entity its shapes hang from (world.rs), which [`pose_leaves`] turns about the hinge of
/// the swing staging chose for it, `base · T(hinge) · Rz(angle · sign) · T(-hinge)` in the
/// model's space.
#[derive(Component, Debug, Clone, PartialEq)]
pub struct LeafRig {
    pub form_id: u32,
    /// Its transform closed: the reference's, in its cell.
    pub base: Transform,
    /// The vertical line it turns about, in the model's space.
    pub hinge: Vec3,
    /// Which way it turns about the model's up axis (`fnv_collide::swing::leaf_turn`); 0
    /// while no swing is known, when it stays closed.
    pub sign: f32,
    /// The hinges a swing picks from: the frame's `-u` end and its `+u` end
    /// (`fnv_collide::swing::leaf_hinges`).
    ends: [Vec3; 2],
    /// The turn last shown (radians, signed).
    shown: f32,
}

impl LeafRig {
    /// The leaf of door `form_id` drawn at `base`, from its model's bounds (OBND, model
    /// space), its placement's rotation and its frame (`fnv_world::doorway::door_frame`):
    /// closed, with no swing yet.
    pub fn new(form_id: u32, base: Transform, bounds: ([f32; 3], [f32; 3]), rot: [f32; 3], frame: &DoorFrame) -> LeafRig {
        // The frame's width axis in the model's space: the row-major rotation read as
        // columns is its inverse.
        let u = frame.u();
        let u_model = Mat3::from_cols_array(&ref_rotation(rot)) * Vec3::new(u[0], u[1], 0.0);
        let ends = leaf_hinges(bounds, u_model.to_array()).map(Vec3::from_array);
        LeafRig { form_id, base, hinge: Vec3::ZERO, sign: 0.0, ends, shown: 0.0 }
    }

    /// The hinge and turn of `swing`.
    fn hinged(&self, swing: LeafSwing) -> (Vec3, f32) {
        (self.ends[usize::from(swing.hinge > 0.0)], leaf_turn(swing.hinge, swing.opens))
    }

    /// Its transform turned `angle` radians open (`fnv_collide::swing::swing_angle`).
    pub fn posed(&self, angle: f32) -> Transform {
        self.base * Transform::from_translation(self.hinge) * Transform::from_rotation(Quat::from_rotation_z(angle * self.sign)) * Transform::from_translation(-self.hinge)
    }
}

/// A door a script enabled at run time (`nvf_play::script_draw`) gets a [`DoorRig`] as
/// render streaming's do (world.rs), so it is posed open and shut (#2420).
pub fn script_drawn(mut commands: Commands, mut models: nvf_assets::model::ModelCtx, added: Query<(Entity, &nvf_play::script_draw::ScriptDrawnDoor), Added<nvf_play::script_draw::ScriptDrawnDoor>>) {
    for (e, d) in &added {
        let Some(model) = models.model(&d.path) else { continue };
        commands.entity(e).insert(DoorRig::new(d.reference, model, &d.path, d.nodes.clone(), d.open_by_default, false));
        info!("door: 0x{:08X} drawn at run time, posed as a door", d.reference);
    }
}

/// Know newly drawn doors in [`Doors`] (as the simulation has them, else as placed): a
/// seamless door's load door as one (`Doors::register_load_door`), a leaf with its
/// generated swing's timing (`DoorTiming::leaf`; a leaf is drawn only with the game).
pub fn register(rigs: Query<&DoorRig, Added<DoorRig>>, leaves: Query<&LeafRig, Added<LeafRig>>, mut doors: ResMut<Doors>, sim: Option<Res<SimState>>) {
    for rig in &rigs {
        if let Some(t) = rig.timing() {
            let open = initial_open(sim.as_deref(), rig.form_id, rig.open_by_default);
            if rig.load {
                doors.register_load_door(rig.form_id, open, t);
            } else {
                doors.register(rig.form_id, open, t);
            }
        }
    }
    for leaf in &leaves {
        doors.register_load_door(leaf.form_id, initial_open(sim.as_deref(), leaf.form_id, false), DoorTiming::leaf());
    }
}

/// Test aid `--open-doors`: open each door that opens in place once, when it is first
/// drawn (a seamless door's load doors open with their staged place, #5771).
pub fn open_all(rigs: Query<&DoorRig, Added<DoorRig>>, mut doors: ResMut<Doors>) {
    for rig in rigs.iter().filter(|r| !r.load) {
        doors.set_open(rig.form_id, true);
    }
}

/// Pose each drawn door whose state changed since it was last shown.
pub fn pose(doors: Res<Doors>, mut rigs: Query<&mut DoorRig>, mut transforms: Query<&mut Transform>) {
    for mut rig in &mut rigs {
        let Some(want) = doors.get(rig.form_id).map(|d| d.motion.pose()) else { continue };
        if rig.shown == Some(want) {
            continue;
        }
        let Some(clips) = rig.model.rig.as_ref().and_then(|r| r.door.as_ref()) else { continue };
        if doors.get(rig.form_id).is_some_and(|d| d.motion.closed()) {
            // Closed: the nodes the sequences move go back to their stored pose.
            let stored = rig.model.rig.as_ref().map(|r| r.nodes.as_slice()).unwrap_or_default();
            for (name, &e) in &rig.nodes {
                let moved = [&clips.open, &clips.close].iter().any(|c| c.tracks.iter().any(|(n, _)| n == name));
                let Some(node) = stored.iter().find(|n| n.name.as_deref() == Some(name.as_str())).filter(|_| moved) else { continue };
                if let Ok(mut t) = transforms.get_mut(e) {
                    *t = node.local;
                }
            }
            rig.shown = Some(want);
            continue;
        }
        let clip = if want.0 { &clips.open } else { &clips.close };
        let mut p = Playing::new(&rig.source, clip, |n| rig.nodes.get(n).copied());
        p.time = clip.start + want.1;
        p.step(0.0, true, &mut transforms);
        rig.shown = Some(want);
    }
}

/// [design, #5771] Turn each seamless leaf ([`LeafRig`]) as its door's clock has it
/// (`fnv_collide::swing::swing_angle`), about the hinge of the swing staging chose
/// (`nvf_play::seamless::StagedPlace::swing`: the near one for the staged link's door, the
/// far one for its partner). A leaf takes a new swing only while it stands closed, so one
/// swinging or open goes on the way it went (a crossing turns the link round, and with it
/// the side each door would open to); until it has one, it stays closed. After [`pose`].
pub fn pose_leaves(doors: Res<Doors>, staged: Option<Res<Staged>>, mut leaves: Query<(&mut LeafRig, &mut Transform)>) {
    let pair = staged.as_deref().and_then(|s| s.0.as_ref()).map(|s| (s.link.door, s.link.partner, s.swing));
    for (mut rig, mut t) in &mut leaves {
        let Some(motion) = doors.get(rig.form_id).map(|d| d.motion) else { continue };
        if motion.closed() {
            let swing = pair.and_then(|(near, far, swing)| match rig.form_id {
                id if id == near => swing.near,
                id if id == far => swing.far,
                _ => None,
            });
            if let Some((hinge, sign)) = swing.map(|s| rig.hinged(s)).filter(|&h| h != (rig.hinge, rig.sign)) {
                rig.hinge = hinge;
                rig.sign = sign;
            }
        }
        let angle = swing_angle(&motion, LEAF_SWING_SECS);
        let turn = angle * rig.sign;
        if turn != rig.shown {
            *t = rig.posed(angle);
            rig.shown = turn;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::FRAC_PI_2;

    /// #5771: a leaf at rest is drawn where its reference stands, whatever its swing; turned
    /// a quarter turn, its hinge stays at the end of the opening the swing names and its free
    /// edge stands a leaf's width out on the side it opens to (moved from across the
    /// opening), for every hinge and side, with the door turned on its placement.
    #[test]
    fn a_leaf_turns_about_its_hinge_to_the_side_it_opens_to() {
        // nvgoodspringshomeextdoor.nif-like bounds (thin along x), turned 30 degrees.
        let bounds = ([-7.1, -45.3, -71.6], [2.8, 45.3, 71.6]);
        let (pos, rot) = ([1000.0, -2000.0, 50.0], [0.0, 0.0, 30f32.to_radians()]);
        let place = nvf_play::moved::ref_affine(pos, rot, 1.0);
        let base = Transform::from_matrix(Mat4::from(place));
        let front = place.transform_point3(Vec3::new(100.0, 0.0, 0.0)).to_array();
        let frame = fnv_world::doorway::door_frame(pos, rot, 1.0, bounds, front).expect("upright");
        let (n, u) = (Vec3::new(frame.n[0], frame.n[1], 0.0), Vec3::new(frame.u()[0], frame.u()[1], 0.0));
        let width = 2.0 * frame.half_width;
        for hinge in [1.0f32, -1.0] {
            for opens in [1.0f32, -1.0] {
                let mut rig = LeafRig::new(7, base, bounds, rot, &frame);
                assert!(rig.posed(FRAC_PI_2).to_matrix().abs_diff_eq(base.to_matrix(), 1e-4), "no swing yet: closed");
                (rig.hinge, rig.sign) = rig.hinged(LeafSwing { hinge, opens });
                assert!(rig.posed(0.0).to_matrix().abs_diff_eq(base.to_matrix(), 1e-4), "at rest: the reference's place");
                let free = rig.ends[usize::from(hinge < 0.0)];
                let at = |t: Transform, p: Vec3| t.transform_point(p);
                let pivot = at(base, rig.hinge);
                let local = frame.local(pivot.to_array());
                assert!((local[0] - hinge * frame.half_width).abs() < 1e-2 && local[1].abs() < 1e-2, "hinge {hinge}: {local:?}");
                let open = rig.posed(FRAC_PI_2);
                assert!(at(open, rig.hinge).abs_diff_eq(pivot, 1e-2), "the hinge stays");
                let (closed_edge, open_edge) = (at(base, free) - pivot, at(open, free) - pivot);
                assert!((closed_edge.dot(u) + hinge * width).abs() < 1e-2, "closed: across the opening, {closed_edge:?}");
                let d = open_edge;
                assert!((d.dot(n) - opens * width).abs() < 1e-2 && d.dot(u).abs() < 1e-2 && d.z.abs() < 1e-2, "hinge {hinge} opens {opens}: {d:?}");
            }
        }
    }
}
