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

/// One seam gate's frame wall shape
/// (`nvf_play::seamless::seam::GATE_FRAME_SHAPE`): drawn with the original
/// mesh asset while the seamless-locations row is off, with a filtered
/// clone ([`gate_frame_mesh`]) while it is on.
pub struct FrameMesh {
    entity: Entity,
    original: Handle<Mesh>,
    /// The gate model's path, for the with-CPU prepare below.
    source: String,
    /// The frame shape's mesh from the model prepared with CPU meshes
    /// (`ModelCtx::model_with_cpu`), once resolved: placed mesh assets
    /// are extracted to the render world, so their vertex data is out of
    /// reach for [`gate_frame_mesh`].
    cpu: Option<Arc<Mesh>>,
    filtered: Option<Handle<Mesh>>,
}

impl FrameMesh {
    pub fn new(entity: Entity, original: Handle<Mesh>, source: String) -> FrameMesh {
        FrameMesh { entity, original, source, cpu: None, filtered: None }
    }
}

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
    /// The seam-gate leaf backing shapes' entities ([`GATE_BACKING_SHAPES`]
    /// in `nvf_play::seamless::seam`): hidden by [`seam_backings`] while the
    /// seamless-locations row is on, so an open leaf reads as chain-link
    /// alone. Empty for every ordinary door.
    backing: Vec<Entity>,
    /// The seam gate's frame wall shape ([`FrameMesh`]), switched by
    /// [`seam_backings`] with the seamless-locations row. None for every
    /// ordinary door.
    frame: Option<FrameMesh>,
    /// The sequence (true: "Open") and time last shown.
    shown: Option<(bool, f32)>,
}

impl DoorRig {
#[allow(clippy::too_many_arguments)]
    pub fn new(form_id: u32, model: Arc<PreparedModel>, source: &str, nodes: HashMap<String, Entity>, open_by_default: bool, mirrored: bool, backing: Vec<Entity>, frame: Option<FrameMesh>) -> DoorRig {
        DoorRig { form_id, model, source: source.to_string(), nodes, open_by_default, mirrored, backing, frame, shown: None }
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
        // A seam gate drawn this way: its backing shapes and its frame wall
        // shape are in the node map by their (unique) shape names, as
        // `spawn_nodes` keys every rig node; the frame's original mesh is
        // the rig shape's.
        let backing = if nvf_play::seamless::seam::is_seam_gate(d.reference) {
            nvf_play::seamless::seam::GATE_BACKING_SHAPES.iter().filter_map(|name| d.nodes.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, e)| *e)).collect()
        } else {
            Vec::new()
        };
        let frame = if nvf_play::seamless::seam::is_seam_gate(d.reference) {
            let entity = d.nodes.iter().find(|(n, _)| n.eq_ignore_ascii_case(nvf_play::seamless::seam::GATE_FRAME_SHAPE)).map(|(_, e)| *e);
            let original = model.rig.as_ref().and_then(|rig| rig.shapes.iter().find(|s| s.look.0.eq_ignore_ascii_case(nvf_play::seamless::seam::GATE_FRAME_SHAPE))).map(|s| s.mesh.clone());
            match (entity, original) {
                (Some(e), Some(m)) => Some(FrameMesh::new(e, m, d.path.clone())),
                _ => None,
            }
        } else {
            None
        };
        commands.entity(e).insert(DoorRig::new(d.reference, model, &d.path, d.nodes.clone(), d.open_by_default, nvf_play::seamless::seam::gate_opens_mirrored(d.reference), backing, frame));
        info!("door: 0x{:08X} drawn at run time, posed as a door", d.reference);
    }
}

/// Hide a seam gate's leaf backing shapes and filter its frame wall shape
/// while the seamless-locations row is on, and restore both when it goes
/// off (#8713): the gate model's leaves are double-skinned, chain-link
/// over a solid wall panel (`nvf_play::seamless::seam::GATE_BACKING_SHAPES`),
/// and the frame shape carries the same panels behind the fence beside the
/// passage (`GATE_FRAME_SHAPE`), which read as a sandwich once the leaves
/// stand open beside the player. Only the backing shapes' own entities are
/// hidden (each rig shape has its own), and the frame entity keeps its
/// material and collision: it draws [`gate_frame_mesh`]'s clone (built
/// once per rig) instead of the shared original while the row is on, so
/// the arch band and pillars stand and only the fence panels go. The
/// chain-link, the latch and all collision stay, and with the row off the
/// gate is drawn exactly as placed. Checked every frame, so switching the
/// row mid-game restores the backings at once.
pub fn seam_backings(settings: Option<Res<nvf_play::seamless::seam::SeamSettings>>, mut rigs: Query<&mut DoorRig>, mut vis: Query<&mut Visibility>, mut drawn: Query<&mut Mesh3d>, mut models: nvf_assets::model::ModelCtx) {
    let on = settings.is_some_and(|s| s.on);
    let want = if on { Visibility::Hidden } else { Visibility::Inherited };
    for mut rig in &mut rigs {
        for &e in &rig.backing {
            if let Ok(mut v) = vis.get_mut(e) {
                *v = want;
            }
        }
        if let Some(frame) = &mut rig.frame {
            if on && frame.filtered.is_none() {
                if frame.cpu.is_none() {
                    frame.cpu = models.model_with_cpu(&frame.source).and_then(|m| m.shapes.iter().find(|s| s.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(nvf_play::seamless::seam::GATE_FRAME_SHAPE))).and_then(|s| s.cpu.clone()));
                }
                if let Some(cpu) = &frame.cpu {
                    frame.filtered = Some(models.meshes.add(gate_frame_mesh(cpu)));
                }
            }
            let handle = if on { frame.filtered.clone() } else { Some(frame.original.clone()) };
            if let Some(handle) = handle {
                if let Ok(mut mesh) = drawn.get_mut(frame.entity) {
                    if mesh.0 != handle {
                        mesh.0 = handle;
                    }
                }
            }
        }
    }
}

/// A seam gate frame wall shape with its fence backing triangles removed
/// (the `GATE_FRAME_*` measures in `nvf_play::seamless::seam`): a triangle
/// goes when any vertex stands in the side backing band behind the side
/// chain-link, outside the pillars below the fence top, or when every
/// vertex stands outside the pillars (the fence wall's far pilasters).
/// The shape's own transforms are the identity, so the mesh's positions
/// are the gate model's local units the rules were measured in. The mesh
/// read here is the model's CPU copy ([`FrameMesh`]): placed mesh assets
/// are extracted to the render world, their vertex data moved out of
/// reach. A mesh without indexed triangles (the builder always indexes)
/// clones unchanged.
fn gate_frame_mesh(mesh: &Mesh) -> Mesh {
    use bevy::mesh::{Indices, VertexAttributeValues};
    use nvf_play::seamless::seam::{GATE_FRAME_CENTRE_X, GATE_FRAME_PANEL_OUT_X, GATE_FRAME_PANEL_TOP_Z, GATE_FRAME_SIDE_MAX_X, GATE_FRAME_SIDE_MIN_X, GATE_FRAME_SIDE_TOP_Z};
    let mut mesh = mesh.clone();
    mesh.asset_usage = bevy::asset::RenderAssetUsages::all();
    let Some(VertexAttributeValues::Float32x3(positions)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else {
        return mesh;
    };
    let outside = |p: &[f32; 3]| (p[0] - GATE_FRAME_CENTRE_X).abs() > GATE_FRAME_PANEL_OUT_X;
    let panel = |p: &[f32; 3]| outside(p) && p[2] < GATE_FRAME_PANEL_TOP_Z;
    let side = |p: &[f32; 3]| {
        let dx = (p[0] - GATE_FRAME_CENTRE_X).abs();
        dx > GATE_FRAME_SIDE_MIN_X && dx <= GATE_FRAME_SIDE_MAX_X && p[2] < GATE_FRAME_SIDE_TOP_Z
    };
    let indices: Vec<u32> = match mesh.indices() {
        Some(Indices::U16(i)) => i.iter().map(|&x| x as u32).collect(),
        Some(Indices::U32(i)) => i.clone(),
        None => return mesh,
    };
    let mut kept = Vec::with_capacity(indices.len());
    for tri in indices.as_chunks::<3>().0 {
        let (Some(a), Some(b), Some(c)) = (positions.get(tri[0] as usize), positions.get(tri[1] as usize), positions.get(tri[2] as usize)) else {
            continue;
        };
        let vs = [a, b, c];
        if vs.iter().any(|p| panel(p) || side(p)) || vs.iter().all(|p| outside(p)) {
            continue;
        }
        kept.extend_from_slice(tri);
    }
    mesh.insert_indices(Indices::U32(kept));
    mesh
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
    /// The frame filter (#8713): a pure fence panel, a panel diagonal
    /// anchored at the pillar, a far pilaster top and a side backing
    /// panel go; the pillar, a jamb face and an arch triangle with one
    /// high far vertex stay.
    #[test]
    fn gate_frame_mesh_drops_only_the_fence_panels() {
        let positions = [
            [500.0, 0.0, 100.0], [600.0, 0.0, 100.0], [550.0, 0.0, 300.0], // panel
            [-362.0, 0.0, 0.0], [-355.0, 0.0, 150.0], [-358.0, 0.0, 300.0], // pillar outer
            [-350.0, 0.0, 0.0], [600.0, 0.0, 100.0], [700.0, 0.0, 350.0], // panel diagonal
            [0.0, 0.0, 600.0], [-300.0, 0.0, 650.0], [700.0, 0.0, 700.0], // arch, far vertex high
            [500.0, 0.0, 500.0], [600.0, 0.0, 600.0], [550.0, 0.0, 700.0], // pilaster top
            [307.0, 0.0, 100.0], [320.0, 0.0, 250.0], [310.0, 0.0, 300.0], // side backing
            [290.0, 0.0, 100.0], [285.0, 0.0, 300.0], [280.0, 0.0, 200.0], // jamb face
        ];
        let mut mesh = Mesh::new(bevy::mesh::PrimitiveTopology::TriangleList, bevy::asset::RenderAssetUsages::default());
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions.to_vec());
        mesh.insert_indices(bevy::mesh::Indices::U32((0..21).collect()));
        let filtered = gate_frame_mesh(&mesh);
        assert_eq!(filtered.indices(), Some(&bevy::mesh::Indices::U32(vec![3, 4, 5, 9, 10, 11, 18, 19, 20])));
    }
}
