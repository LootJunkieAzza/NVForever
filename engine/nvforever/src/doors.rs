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
//! that turns it about one of its vertical edges ([`pose_leaves`]), a double door's two
//! leaves each under one of their own, on its outer end. Both go by the same clock, as load
//! doors (`Doors::register_load_door`), on the generated swing's timing: a load door with
//! sequences does not play them but turns what its Open sequence moves a quarter turn about
//! the hinge its pair's swing names (a double door's each leaf about its own), its frame
//! standing ([`pose`]; nvf-assets `DoorLeaf`). A load door whose Open sequence slides, lifts,
//! rolls or tips a piece (nvf-assets `DoorLeaf::plays`, `fnv_world::doorway::DoorKind::
//! Played`: a vault's or a utility door) takes no swing and plays its own Open and Close on
//! their own timing, as a door that opens in place does [design, #5771].

use bevy::math::Affine3A;
use bevy::prelude::*;
use fnv_collide::anim::DoorMotion;
use fnv_collide::swing::{flush_hinge, half_swing, leaf_turn, swing_angle};
use fnv_world::doorway::{side_of, width_axis, DoorFrame};
use fnv_world::transform::ref_rotation;
use nvf_assets::anim_play::Playing;
use nvf_assets::model::{PreparedModel, RigNode};
use nvf_play::doors::{initial_open, DoorTiming, Doors, LEAF_SWING_SECS};
use nvf_play::seamless::{LeafSwing, PartsSwing, Staged};
use nvf_play::sim::SimState;
use std::collections::HashMap;
use std::f32::consts::FRAC_PI_2;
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
    /// A seamless door's load door, drawn with its rig while the row is on (#5771): its
    /// placement's rotation, which takes its opening's width axis into its model's space for
    /// its generated swing.
    load: Option<[f32; 3]>,
    /// The sequence (true: "Open") and time last shown.
    shown: Option<(bool, f32)>,
    /// A load door's generated swing as last taken (from its pair's, while it stood shut)
    /// and how it is drawn.
    swing: Option<(LeafSwing, RigSwing)>,
    /// What the swing last drew: the angle turned, or the time into "Open" played.
    swung: f32,
}

impl DoorRig {
    pub fn new(form_id: u32, model: Arc<PreparedModel>, source: &str, nodes: HashMap<String, Entity>, open_by_default: bool, load: Option<[f32; 3]>) -> DoorRig {
        DoorRig { form_id, model, source: source.to_string(), nodes, open_by_default, load, shown: None, swing: None, swung: f32::NAN }
    }

    fn timing(&self) -> Option<DoorTiming> {
        let d = self.model.rig.as_ref()?.door.as_ref()?;
        Some(DoorTiming::new((d.open.start, d.open.stop, &d.open.text_keys), (d.close.start, d.close.stop, &d.close.text_keys)))
    }

    /// [design, #5771] Its Open sequence slides, lifts, rolls or tips a piece (nvf-assets
    /// `DoorLeaf::plays`): as a seamless door's load door it plays its own Open and Close
    /// (`fnv_world::doorway::DoorKind::Played`), on their timing.
    fn plays(&self) -> bool {
        self.model.rig.as_ref().and_then(|r| r.door.as_ref()).and_then(|d| d.leaf.as_ref()).is_some_and(|l| l.plays)
    }

    /// How the rig draws a load door's `swing` in its opening `frame`; `None` for a door
    /// that is not a load door, or a swing that names no parts.
    fn swing_of(&self, swing: LeafSwing, frame: &DoorFrame) -> Option<RigSwing> {
        let rot = self.load?;
        let rig = self.model.rig.as_ref()?;
        match swing.parts? {
            PartsSwing::Played(quarter) => Some(RigSwing::Played { quarter }),
            PartsSwing::Turned(bounds) => {
                let (u_model, n_model) = frame_in_model(frame, rot);
                let leaf = rig.door.as_ref()?.leaf.as_ref()?;
                // A double door's leaves (`LeafSwing::two_leaves`): each node with the leaf on
                // its side of the middle (its own bounds, else where it stands at rest),
                // hinged on that leaf's outer end.
                let (w, mid) = width_axis(bounds);
                let hinge_of = |i: usize, k: usize| -> (Vec3, f32) {
                    if !swing.two_leaves {
                        return (Vec3::from_array(flush_hinge(bounds, u_model, n_model, swing.hinge, swing.opens)), leaf_turn(swing.hinge, swing.opens));
                    }
                    let side = match leaf.node_bounds.get(i).copied().flatten() {
                        Some((lo, hi)) => side_of(lo[w], hi[w], mid),
                        None => None,
                    }
                    .unwrap_or_else(|| if rest_in_model(&rig.nodes, Some(k)).translation[w] < mid { -1.0 } else { 1.0 });
                    let (pivot, turn) = half_swing(bounds, u_model, n_model, side, swing.opens);
                    (Vec3::from_array(pivot), turn)
                };
                let nodes = leaf.nodes.iter().enumerate()
                    .filter_map(|(i, &k)| {
                        let (hinge, turn) = hinge_of(i, k);
                        let (_, before, after) = node_turns(&rig.nodes, &[k], hinge).pop()?;
                        Some((*self.nodes.get(rig.nodes[k].name.as_deref()?)?, before, after, turn))
                    })
                    .collect();
                Some(RigSwing::Turned { nodes })
            }
        }
    }
}

/// [design, #5771] How a seamless load door's rig draws its generated swing.
#[derive(Debug, Clone, PartialEq)]
enum RigSwing {
    /// The nodes its "Open" sequence moves turn about their hinge (a double door's each
    /// about its own leaf's), each its own way (±1): each node's entity, the affines its local
    /// transform is made of, `before · Rz(angle · turn) · after` ([`node_turns`]), and `turn`.
    Turned { nodes: Vec<(Entity, Affine3A, Affine3A, f32)> },
    /// Its "Open" clip plays up to `quarter` seconds in, there and back on the swing's clock.
    Played { quarter: f32 },
}

/// [design, #5771] For each rig node of `leaf` (nodes no ancestor of which moves), the
/// affines its local transform turned `angle` about the vertical line through `hinge`
/// (model space) is made of, `before · Rz(angle) · after`: its stored local transform at 0,
/// and in the model's space `T(hinge) · Rz(angle) · T(-hinge)` of where it stood.
fn node_turns(nodes: &[RigNode], leaf: &[usize], hinge: Vec3) -> Vec<(usize, Affine3A, Affine3A)> {
    leaf.iter()
        .filter_map(|&k| {
            let node = nodes.get(k)?;
            let parent = rest_in_model(nodes, node.parent);
            Some((k, parent.inverse() * Affine3A::from_translation(hinge), Affine3A::from_translation(-hinge) * parent * node.local.compute_affine()))
        })
        .collect()
}

/// The width axis `u` and front normal `n` of a door's `frame` in the model's space of a
/// placement turned `rot`: the row-major rotation read as columns is its inverse.
fn frame_in_model(frame: &DoorFrame, rot: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let to_model = Mat3::from_cols_array(&ref_rotation(rot));
    let (u, n) = (frame.u(), frame.n);
    ((to_model * Vec3::new(u[0], u[1], 0.0)).to_array(), (to_model * Vec3::new(n[0], n[1], 0.0)).to_array())
}

/// Rig node `k`'s transform in the model's space as stored (the identity for `None`, the
/// root, whose transform a placement replaces).
fn rest_in_model(nodes: &[RigNode], mut k: Option<usize>) -> Affine3A {
    let mut m = Affine3A::IDENTITY;
    for _ in 0..nodes.len() {
        let Some(n) = k.and_then(|i| nodes.get(i)) else { break };
        m = n.local.compute_affine() * m;
        k = n.parent;
    }
    m
}

/// [design, #5771] A seamless door's single leaf (a load door whose model has no sequence,
/// `fnv_world::doorway::DoorKind::Leaf`), or one of a double door's two
/// (`DoorKind::Double`, its drawing split by nvf-assets `ModelCtx::door_halves`), drawn while
/// the `seamless-doors` row is on: on the entity its shapes hang from (world.rs), which
/// [`pose_leaves`] turns about the hinge of the swing staging chose for it
/// (`fnv_collide::swing::flush_hinge`, a double door's leaf `half_swing` on its own outer
/// end: open, it stands beside its opening), `base · T(hinge) · Rz(angle · sign) · T(-hinge)`
/// in the model's space.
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
    /// Where its hinges stand (model space: `fnv_world::doorway::hinge_bounds`, its handles
    /// left out), and its frame's width axis and front normal in the model's space.
    bounds: ([f32; 3], [f32; 3]),
    axes: ([f32; 3], [f32; 3]),
    /// A double door's leaf: the side of the middle it stands on (-1 below, +1 above along
    /// the bounds' width axis, `fnv_world::doorway::width_axis`); 0 for a single leaf.
    half: f32,
    /// The turn last shown (radians, signed).
    shown: f32,
}

impl LeafRig {
    /// The leaf of door `form_id` drawn at `base`, hinged on `bounds` (model space: its
    /// drawing's `fnv_world::doorway::hinge_bounds`, else its record's), its placement's
    /// rotation and its frame (`fnv_world::doorway::door_frame`): closed, with no swing yet.
    pub fn new(form_id: u32, base: Transform, bounds: ([f32; 3], [f32; 3]), rot: [f32; 3], frame: &DoorFrame) -> LeafRig {
        LeafRig { form_id, base, hinge: Vec3::ZERO, sign: 0.0, bounds, axes: frame_in_model(frame, rot), half: 0.0, shown: 0.0 }
    }

    /// The leaf of a double door on side `half` (±1) of its middle.
    pub fn half(self, half: f32) -> LeafRig {
        LeafRig { half, ..self }
    }

    /// The hinge and turn of `swing`: a double door's leaf on its own outer end.
    fn hinged(&self, swing: LeafSwing) -> (Vec3, f32) {
        if self.half != 0.0 {
            let (pivot, turn) = half_swing(self.bounds, self.axes.0, self.axes.1, self.half, swing.opens);
            return (Vec3::from_array(pivot), turn);
        }
        (Vec3::from_array(flush_hinge(self.bounds, self.axes.0, self.axes.1, swing.hinge, swing.opens)), leaf_turn(swing.hinge, swing.opens))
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
        commands.entity(e).insert(DoorRig::new(d.reference, model, &d.path, d.nodes.clone(), d.open_by_default, None));
        info!("door: 0x{:08X} drawn at run time, posed as a door", d.reference);
    }
}

/// Know newly drawn doors in [`Doors`] (as the simulation has them, else as placed): a
/// seamless door's load door as one (`Doors::register_load_door`) on the generated swing's
/// timing (`DoorTiming::leaf`: it does not play its sequences, and its DOOR record's sounds
/// play), as a leaf is (a leaf is drawn only with the game); one that plays its own Open and
/// Close ([`DoorRig::plays`]) on theirs, with their sound keys.
pub fn register(rigs: Query<&DoorRig, Added<DoorRig>>, leaves: Query<&LeafRig, Added<LeafRig>>, mut doors: ResMut<Doors>, sim: Option<Res<SimState>>) {
    for rig in &rigs {
        if let Some(t) = rig.timing() {
            let open = initial_open(sim.as_deref(), rig.form_id, rig.open_by_default);
            if rig.load.is_some() {
                doors.register_load_door(rig.form_id, open, if rig.plays() { t } else { DoorTiming::leaf() });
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
    for rig in rigs.iter().filter(|r| r.load.is_none()) {
        doors.set_open(rig.form_id, true);
    }
}

/// Pose each drawn door whose state changed since it was last shown. A seamless door's load
/// door takes its swing from its staged pair's (`nvf_play::seamless::StagedPlace::swing`:
/// the near one for the staged link's door, the far one for its partner) while it stands
/// shut, and from then on is drawn by it ([`swing_rig`]), as a [`LeafRig`] is; one with no
/// swing (a door that plays its own Open and Close) plays them as any door here does.
pub fn pose(doors: Res<Doors>, staged: Option<Res<Staged>>, mut rigs: Query<&mut DoorRig>, mut transforms: Query<&mut Transform>) {
    let pair = staged.as_deref().and_then(|s| s.0.as_ref()).map(|s| (s.link, s.swing));
    for mut rig in &mut rigs {
        let Some(motion) = doors.get(rig.form_id).map(|d| d.motion) else { continue };
        if rig.load.is_some() {
            if motion.closed() {
                let swing = pair.and_then(|(link, swing)| match rig.form_id {
                    id if id == link.door => swing.near.map(|s| (s, link.near)),
                    id if id == link.partner => swing.far.map(|s| (s, link.far)),
                    _ => None,
                });
                if let Some((s, drawn)) = swing.filter(|(s, _)| rig.swing.as_ref().is_none_or(|(had, _)| had != s)).and_then(|(s, frame)| Some((s, rig.swing_of(s, &frame)?))) {
                    (rig.swing, rig.swung) = (Some((s, drawn)), f32::NAN);
                }
            }
            if rig.swing.is_some() {
                swing_rig(&mut rig, &motion, &mut transforms);
                continue;
            }
        }
        let want = motion.pose();
        if rig.shown == Some(want) {
            continue;
        }
        let Some(clips) = rig.model.rig.as_ref().and_then(|r| r.door.as_ref()) else { continue };
        if motion.closed() {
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

/// [design, #5771] Draw a seamless load door's generated swing as its clock `motion` stands
/// (`fnv_collide::swing::swing_angle`): its moving nodes turned that far, or its "Open" clip
/// played that far towards its quarter turn.
fn swing_rig(rig: &mut DoorRig, motion: &DoorMotion, transforms: &mut Query<&mut Transform>) {
    let open = swing_angle(motion, LEAF_SWING_SECS);
    let Some((_, drawn)) = &rig.swing else { return };
    match drawn {
        RigSwing::Turned { nodes } => {
            if open == rig.swung {
                return;
            }
            for &(e, before, after, turn) in nodes {
                if let Ok(mut t) = transforms.get_mut(e) {
                    *t = Transform::from_matrix(Mat4::from(before * Affine3A::from_rotation_z(open * turn) * after));
                }
            }
            rig.swung = open;
        }
        RigSwing::Played { quarter } => {
            let time = quarter * open / FRAC_PI_2;
            if time == rig.swung {
                return;
            }
            let Some(clips) = rig.model.rig.as_ref().and_then(|r| r.door.as_ref()) else { return };
            let mut p = Playing::new(&rig.source, &clips.open, |n| rig.nodes.get(n).copied());
            p.time = clips.open.start + time;
            p.step(0.0, true, transforms);
            rig.swung = time;
        }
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
    /// a quarter turn, its hinge stays at the end of the opening the swing names, on the face
    /// towards the side it opens to, and the whole leaf stands on that side of its closed face,
    /// out a leaf's width, none of it beyond the opening's side (in its jamb, through the
    /// frame's trim): it narrows the opening by its thickness on the hinge side, for every hinge
    /// and side, with the door turned on its placement.
    #[test]
    fn a_leaf_turns_about_its_hinge_to_stand_clear_of_its_jamb() {
        // nvgoodspringshomeextdoor.nif-like bounds (thin along x, 9.9 thick), turned 30 degrees.
        let bounds: ([f32; 3], [f32; 3]) = ([-7.1, -45.3, -71.6], [2.8, 45.3, 71.6]);
        let thick = bounds.1[0] - bounds.0[0];
        let (pos, rot) = ([1000.0, -2000.0, 50.0], [0.0, 0.0, 30f32.to_radians()]);
        let place = nvf_play::moved::ref_affine(pos, rot, 1.0);
        let base = Transform::from_matrix(Mat4::from(place));
        let front = place.transform_point3(Vec3::new(100.0, 0.0, 0.0)).to_array();
        let frame = fnv_world::doorway::door_frame(pos, rot, 1.0, bounds, front).expect("upright");
        let (hw, width) = (frame.half_width, 2.0 * frame.half_width);
        let corners: Vec<Vec3> = (0..8).map(|i| Vec3::new([bounds.0[0], bounds.1[0]][i & 1], [bounds.0[1], bounds.1[1]][(i >> 1) & 1], [bounds.0[2], bounds.1[2]][i >> 2])).collect();
        for hinge in [1.0f32, -1.0] {
            for opens in [1.0f32, -1.0] {
                let mut rig = LeafRig::new(7, base, bounds, rot, &frame);
                assert!(rig.posed(FRAC_PI_2).to_matrix().abs_diff_eq(base.to_matrix(), 1e-4), "no swing yet: closed");
                (rig.hinge, rig.sign) = rig.hinged(LeafSwing { hinge, opens, ..LeafSwing::default() });
                assert!(rig.posed(0.0).to_matrix().abs_diff_eq(base.to_matrix(), 1e-4), "at rest: the reference's place");
                let at = |t: Transform, p: Vec3| t.transform_point(p);
                let pivot = at(base, rig.hinge);
                let local = frame.local(pivot.to_array());
                assert!((local[0] - hinge * hw).abs() < 1e-2 && (local[1] - opens * thick * 0.5).abs() < 1e-2, "hinge {hinge} opens {opens}: {local:?}");
                let open = rig.posed(FRAC_PI_2);
                assert!(at(open, rig.hinge).abs_diff_eq(pivot, 1e-2), "the hinge stays");
                for &c in &corners {
                    let [u, n, _] = frame.local(at(open, c).to_array());
                    assert!(u * hinge >= hw - thick - 1e-2 && u * hinge <= hw + 1e-2, "hinge {hinge} opens {opens}: {c} at u {u}, in the jamb or across the opening");
                    assert!(n * opens >= thick * 0.5 - 1e-2 && n * opens <= width + thick * 0.5 + 1e-2, "hinge {hinge} opens {opens}: {c} at n {n}, back across its closed face");
                }
            }
        }
    }

    /// #5771: a seamless door with sequences turns only the node its Open sequence moves:
    /// at rest the node keeps its stored local transform; turned, every point under it stands
    /// where `T(hinge) · Rz(angle) · T(-hinge)` takes it in the model's space (the hinge
    /// itself stays), whatever the transforms of the nodes above it.
    #[test]
    fn a_door_with_sequences_turns_the_node_its_open_sequence_moves() {
        let node = |parent: Option<usize>, local: Transform| RigNode { name: None, parent, local, hidden: false, billboard: None };
        // Root → NonAccum (turned and moved) → leaf node at its hinge corner → leaf shape.
        let nodes = vec![
            node(None, Transform::IDENTITY),
            node(Some(0), Transform::from_xyz(5.0, -3.0, 2.0).with_rotation(Quat::from_rotation_z(0.4))),
            node(Some(1), Transform::from_xyz(3.0, 60.0, 0.0)),
            node(Some(2), Transform::from_xyz(1.0, 0.0, 0.0)),
        ];
        let hinge = Vec3::new(4.0, 70.0, 0.0);
        let turns = node_turns(&nodes, &[2], hinge);
        let &[(2, before, after)] = turns.as_slice() else { panic!("{turns:?}") };
        assert!((before * after).abs_diff_eq(nodes[2].local.compute_affine(), 1e-4), "at rest: its stored transform");
        let angle = 1.2;
        let parent = rest_in_model(&nodes, Some(1));
        let shape = rest_in_model(&nodes, Some(3));
        let turned = parent * before * Affine3A::from_rotation_z(angle) * after * nodes[3].local.compute_affine();
        for p in [Vec3::ZERO, Vec3::new(-2.0, 30.0, 150.0)] {
            let want = hinge + Quat::from_rotation_z(angle) * (shape.transform_point3(p) - hinge);
            assert!(turned.transform_point3(p).abs_diff_eq(want, 1e-3), "{p}: {} against {want}", turned.transform_point3(p));
        }
    }
}
