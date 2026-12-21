//! Drawing doors that open in place: a DOOR reference without XTEL whose model has
//! "Open" and "Close" sequences is spawned with its node hierarchy (world.rs) and posed
//! every frame its state changes from `nvf_play::doors::Doors`, the clock the physics
//! and waiting actors follow too (docs/design/navmesh.md §6.1, docs/spec-notes/doors.md).
//! At rest a door holds the end of "Open" when open, and its stored pose when closed,
//! which is the end of "Close" for 606 of 610 keyframed door bodies [observed, doors.md
//! §1]; the Lucky 38's outer door's "Close" holds it open (`DoorMotion::closed`, #1541).

use bevy::prelude::*;
use nvf_assets::anim_play::Playing;
use nvf_assets::model::PreparedModel;
use nvf_play::doors::{initial_open, DoorTiming, Doors};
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
    /// Mirror each animated local against its stored local (across the
    /// node's local xz-plane, `fnv_collide::anim::mirrored_local`) so the
    /// leaves open outward: the Freeside-side seam gates only
    /// (`nvf_play::seamless::seam::gate_opens_mirrored`, #8713). Physics
    /// mirrors the same locals the same way, so collision matches this.
    mirrored: bool,
    /// The sequence (true: "Open") and time last shown.
    shown: Option<(bool, f32)>,
}

impl DoorRig {
    pub fn new(form_id: u32, model: Arc<PreparedModel>, source: &str, nodes: HashMap<String, Entity>, open_by_default: bool, mirrored: bool) -> DoorRig {
        DoorRig { form_id, model, source: source.to_string(), nodes, open_by_default, mirrored, shown: None }
    }

    fn timing(&self) -> Option<DoorTiming> {
        let d = self.model.rig.as_ref()?.door.as_ref()?;
        Some(DoorTiming::new((d.open.start, d.open.stop, &d.open.text_keys), (d.close.start, d.close.stop, &d.close.text_keys)))
    }
}

/// A door a script enabled at run time (`nvf_play::script_draw`) gets a [`DoorRig`] as
/// render streaming's do (world.rs), so it is posed open and shut (#2420).
pub fn script_drawn(mut commands: Commands, mut models: nvf_assets::model::ModelCtx, added: Query<(Entity, &nvf_play::script_draw::ScriptDrawnDoor), Added<nvf_play::script_draw::ScriptDrawnDoor>>) {
    for (e, d) in &added {
        let Some(model) = models.model(&d.path) else { continue };
        commands.entity(e).insert(DoorRig::new(d.reference, model, &d.path, d.nodes.clone(), d.open_by_default, nvf_play::seamless::seam::gate_opens_mirrored(d.reference)));
        info!("door: 0x{:08X} drawn at run time, posed as a door", d.reference);
    }
}

/// Know newly drawn doors in [`Doors`] (as the simulation has them, else as placed).
pub fn register(rigs: Query<&DoorRig, Added<DoorRig>>, mut doors: ResMut<Doors>, sim: Option<Res<SimState>>) {
    for rig in &rigs {
        if let Some(t) = rig.timing() {
            doors.register(rig.form_id, initial_open(sim.as_deref(), rig.form_id, rig.open_by_default), t);
        }
    }
}

/// Test aid `--open-doors`: open each door once, when it is first drawn.
pub fn open_all(rigs: Query<&DoorRig, Added<DoorRig>>, mut doors: ResMut<Doors>) {
    for rig in &rigs {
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
        if rig.mirrored {
            // Seam gate opening outward (#8713): mirror each node this
            // sequence moved against its stored local, the same mirror
            // physics applies to its keyframed bodies. The closed rest
            // pose above is never mirrored.
            let stored = rig.model.rig.as_ref().map(|r| r.nodes.as_slice()).unwrap_or_default();
            for (name, _) in &clip.tracks {
                let Some(node) = stored.iter().find(|n| n.name.as_deref() == Some(name.as_str())) else { continue };
                let Some(&e) = rig.nodes.get(name) else { continue };
                if let Ok(mut t) = transforms.get_mut(e) {
                    *t = mirror_transform(&node.local, &t);
                }
            }
        }
        rig.shown = Some(want);
    }
}
// Seam gates (#8713): a staged seam's far gate rig is NOT hidden. Its leaves
// are the faces seen through the opening (chain-link from outside, solid
// backs from inside); hiding the rig bare-edged the passage [observed:
// exe-b4 vs a50e83e frames, both Freeside gates, 2026-12-19]. Keyed to the
// passage, far and near hinges coincide, so both leaf pairs read as one
// gateway's two faces.


/// `animated` mirrored against the stored local `rest`
/// (`fnv_collide::anim::mirrored_local`, the mirror physics uses): only
/// translation and rotation change; the sampled scale stands. Node scales
/// here are uniform (a track's `[s]` splat), as `Similarity` requires.
fn mirror_transform(rest: &Transform, animated: &Transform) -> Transform {
    let similarity = |t: &Transform| {
        let m = Mat3::from_quat(t.rotation);
        let (x, y, z) = (m.x_axis, m.y_axis, m.z_axis);
        fnv_collide::nif::Similarity {
            iso: fnv_collide::Iso { translation: t.translation.to_array(), rotation: [x.x, y.x, z.x, x.y, y.y, z.y, x.z, y.z, z.z] },
            scale: t.scale.x,
        }
    };
    let m = fnv_collide::anim::mirrored_local(&similarity(rest), &similarity(animated));
    let [w, x, y, z] = fnv_collide::anim::rows_to_quat(m.iso.rotation);
    Transform { translation: Vec3::from_array(m.iso.translation), rotation: Quat::from_xyzw(x, y, z, w).normalize(), scale: animated.scale }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #8713: the left gate leaf at rest (hinge (-268, 71), yaw 0) swung to
    /// +1.569 rad mirrors to -1.569: its tip points to local -y, outward.
    #[test]
    fn a_mirrored_leaf_pose_swings_outward() {
        let rest = Transform::from_translation(Vec3::new(-268.0, 71.0, 0.0));
        let animated = Transform { translation: Vec3::new(-268.0, 71.0, 0.0), rotation: Quat::from_rotation_z(1.569), scale: Vec3::ONE };
        let m = mirror_transform(&rest, &animated);
        assert_eq!(m.translation, Vec3::new(-268.0, 71.0, 0.0));
        let tip = m.transform_point(Vec3::new(237.0, 0.0, 0.0));
        assert!((tip.x + 268.0).abs() < 0.5 && (tip.y + 166.0).abs() < 0.5, "{tip:?}");
        // Rest mirrored is rest.
        assert_eq!(mirror_transform(&rest, &rest), rest);
    }
}
