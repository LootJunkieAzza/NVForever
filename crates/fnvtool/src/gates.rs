//! `fnvtool sim gates` (fnv.sim.gates/1): the load doors that are gates, for seamless doors
//! (docs/design/seamless-doors.md §12, #5771). Observational: per gate, its DOOR flags, its
//! model's sequences and what its Open sequence moves (each piece's swing, slide, lift, roll
//! or tip: `fnv_world::gate::piece_motion`), its opening, its link and its classify kind as
//! `sim seamless-doors` gives it; for a door whose own model moves nothing standing at a gate
//! model (the town gates' invisible doors: `fnv_world::gate::stands_at`), that model and what
//! its Open sequence moves.
//!
//! A load door is listed when it stands at a gate model, when its own Open sequence slides,
//! lifts, rolls or tips a piece or swings several leaves, when its opening is wider than a
//! double door's, or when its base's Editor ID or model names a gate (the last one by name
//! only, so the survey misses none the data calls gates; nvforever never goes by names).

use fnv_collide::anim::ModelAnim;
use fnv_collide::nif::Similarity;
use fnv_esm::{LoadOrder, Schema};
use fnv_nif::scene::{mesh_data, scene_objects, Decoded};
use fnv_sim::refs::PlacedRef;
use fnv_sim::{FormId, FormStore, RefTable};
use fnv_world::doorway::{classify, classify_played, door_frame, DoorFrame, DoorInputs, DOUBLE_WIDTH_RANGE};
use fnv_world::gate::{piece_motion, plays, stands_at, turn_of, PieceMotion, GATE_REACH, GATE_SIDE};
use fnv_world::placed::{base_object, door_flags, door_record};
use fnv_world::transform::{mul, transpose};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};

fn bump(m: &mut BTreeMap<String, u64>, k: impl Into<String>) {
    *m.entry(k.into()).or_default() += 1;
}

/// One piece a model's Open sequence moves: a node it moves none of whose ancestors moves.
struct Piece {
    node: String,
    motion: PieceMotion,
    turn_deg: f32,
    axis: [f32; 3],
    /// How far its shapes' centre moves from the sequence's start to its end (model space).
    travel: [f32; 3],
    /// Its shapes' extent at the start (model space).
    extent: [f32; 3],
}

/// A model's sequences and what its Open sequence moves.
#[derive(Default)]
struct Model {
    sequences: Vec<String>,
    open_close: bool,
    open_secs: f32,
    pieces: Vec<Piece>,
    error: Option<String>,
}

impl Model {
    /// The pieces' motions, e.g. `swing+swing`, `slide`, `none`.
    fn motion(&self) -> String {
        let moving: Vec<&str> = self.pieces.iter().map(|p| p.motion).filter(|m| *m != PieceMotion::Still).map(PieceMotion::name).collect();
        if moving.is_empty() {
            "none".to_string()
        } else {
            moving.join("+")
        }
    }

    fn moves(&self) -> bool {
        self.pieces.iter().any(|p| p.motion != PieceMotion::Still)
    }

    fn json(&self) -> Value {
        let r = |v: [f32; 3]| v.map(|x| (x * 10.0).round() / 10.0);
        json!({
            "sequences": self.sequences, "open_close": self.open_close, "open_secs": (self.open_secs * 100.0).round() / 100.0,
            "motion": self.motion(), "error": self.error,
            "pieces": self.pieces.iter().map(|p| json!({"node": p.node, "motion": p.motion.name(), "turn_deg": p.turn_deg.round(),
                "axis": r(p.axis), "travel": r(p.travel), "extent": r(p.extent)})).collect::<Vec<_>>(),
        })
    }
}

fn differs(a: Option<Similarity>, b: Option<Similarity>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => {
            a.iso.translation.iter().zip(b.iso.translation).any(|(x, y)| (x - y).abs() > 0.01) || a.iso.rotation.iter().zip(b.iso.rotation).any(|(x, y)| (x - y).abs() > 1e-3)
        }
        _ => false,
    }
}

fn model(vfs: &fnv_vfs::Vfs, nif: &fnv_nif::Schema, path: &str) -> Model {
    let data = match vfs.read(path) {
        None => return Model { error: Some("not found".into()), ..Model::default() },
        Some(Err(e)) => return Model { error: Some(e.to_string()), ..Model::default() },
        Some(Ok(d)) => d,
    };
    let f = match fnv_nif::NifFile::parse(&data, Some(nif)) {
        Ok(f) => f,
        Err(e) => return Model { error: Some(e.to_string()), ..Model::default() },
    };
    let dec = Decoded::new(&f, &data, nif);
    let anim = ModelAnim::new(&f, &dec);
    let sequences = anim.sequences.iter().map(|s| s.name.clone()).collect();
    let Some((open, _)) = anim.door() else { return Model { sequences, ..Model::default() } };
    let len = open.length();
    let pose = |t: f32, b: usize| anim.node_to_root(Some(open), t, b);
    let objs = scene_objects(&f, &dec);
    let parent: HashMap<usize, Option<usize>> = objs.iter().map(|o| (o.block, o.parent)).collect();
    // A node moves when its pose at a quarter, half, three quarters or the end of the
    // sequence leaves its pose at the start.
    let moved: HashMap<usize, bool> =
        objs.iter().filter(|o| o.is_node).map(|o| (o.block, (1..=4).any(|i| differs(pose(0.0, o.block), pose(len * i as f32 / 4.0, o.block))))).collect();
    let under = |shape: usize, top: usize| {
        let mut at = parent.get(&shape).copied().flatten();
        for _ in 0..256 {
            match at {
                Some(b) if b == top => return true,
                Some(b) => at = parent.get(&b).copied().flatten(),
                None => return false,
            }
        }
        false
    };
    let mut pieces = Vec::new();
    for o in objs.iter().filter(|o| o.is_node && moved[&o.block]) {
        if o.parent.is_some_and(|p| moved.get(&p).copied().unwrap_or(false)) {
            continue;
        }
        // The bounds of its shapes at the start and at the end (its own origin if it has none).
        let mut boxes = [([f32::MAX; 3], [f32::MIN; 3]); 2];
        for s in objs.iter().filter(|s| !s.is_node && under(s.block, o.block)) {
            let Some(d) = dec.blocks[s.block].as_ref().ok().and_then(|x| x.block_ref("data")).and_then(|r| dec.get(r)) else { continue };
            let positions = mesh_data(d).positions;
            for (k, t) in [0.0, len].into_iter().enumerate() {
                let Some(x) = pose(t, s.block) else { continue };
                for p in &positions {
                    let q = x.apply(*p);
                    for a in 0..3 {
                        boxes[k].0[a] = boxes[k].0[a].min(q[a]);
                        boxes[k].1[a] = boxes[k].1[a].max(q[a]);
                    }
                }
            }
        }
        let (Some(start), Some(end)) = (pose(0.0, o.block), pose(len, o.block)) else { continue };
        let centre = |k: usize, at: &Similarity| if boxes[k].0[0] <= boxes[k].1[0] { [0, 1, 2].map(|a| (boxes[k].0[a] + boxes[k].1[a]) * 0.5) } else { at.iso.translation };
        let (c0, c1) = (centre(0, &start), centre(1, &end));
        let turn = mul(&end.iso.rotation, &transpose(&start.iso.rotation));
        let (angle, axis) = turn_of(&turn);
        let travel = [c1[0] - c0[0], c1[1] - c0[1], c1[2] - c0[2]];
        let extent = if boxes[0].0[0] <= boxes[0].1[0] { [0, 1, 2].map(|a| boxes[0].1[a] - boxes[0].0[a]) } else { [0.0; 3] };
        pieces.push(Piece { node: o.name.clone().unwrap_or_default(), motion: piece_motion(&turn, travel), turn_deg: angle.to_degrees(), axis, travel, extent });
    }
    Model { sequences, open_close: true, open_secs: len, pieces, error: None }
}

/// Whether the door model at `path` plays its own Open sequence as a seamless pair's motion
/// (`fnv_world::gate::plays`: a piece of it slides, lifts, rolls or tips).
pub fn model_plays(vfs: &fnv_vfs::Vfs, nif: &fnv_nif::Schema, path: &str) -> bool {
    plays(model(vfs, nif, path).pieces.iter().map(|p| p.motion))
}

/// The shapes the model at `f` draws at rest, each with its chain of blocks up to the root (the
/// shape first), as nvforever's renderer keeps them (nvf-assets `PreparedModel`): a shape
/// hidden (flag bit 0) or named `EditorMarker…`, or under such a node, and a helper shape (no
/// shader property and no texturing on it or above it while some property is there, or while
/// the model has a shader anywhere: nvf-assets `Props::is_helper`) left out.
fn drawn_shapes(f: &fnv_nif::NifFile, dec: &Decoded, objs: &[fnv_nif::scene::SceneObject]) -> Vec<(usize, Vec<usize>)> {
    let by_block: HashMap<usize, &fnv_nif::scene::SceneObject> = objs.iter().map(|o| (o.block, o)).collect();
    let shaded = (0..f.blocks.len()).any(|i| dec.is_a(i, "BSShaderProperty"));
    let up = |b: usize| {
        let mut chain = vec![b];
        let mut cur = by_block.get(&b).and_then(|o| o.parent);
        while let Some(p) = cur.filter(|p| chain.len() < 256 && !chain.contains(p)) {
            chain.push(p);
            cur = by_block.get(&p).and_then(|o| o.parent);
        }
        chain
    };
    let hidden = |b: usize| {
        dec.blocks[b].as_ref().ok().and_then(|s| s.int("flags")).unwrap_or(0) & 1 != 0
            || by_block.get(&b).and_then(|o| o.name.as_deref()).is_some_and(|n| n.len() >= 12 && n[..12].eq_ignore_ascii_case("editormarker"))
    };
    let mut out = Vec::new();
    for o in objs.iter().filter(|o| !o.is_node) {
        let chain = up(o.block);
        if chain.iter().any(|&b| hidden(b)) {
            continue;
        }
        let props: Vec<i32> = chain.iter().filter_map(|&b| dec.blocks[b].as_ref().ok().and_then(|s| s.refs("properties"))).flatten().copied().collect();
        let shader = props.iter().any(|&r| usize::try_from(r).is_ok_and(|r| dec.is_a(r, "BSShaderProperty")));
        let textured = props.iter().any(|&r| usize::try_from(r).ok().and_then(|r| f.blocks.get(r)).is_some_and(|b| b.type_name == "NiTexturingProperty"));
        if !shader && !textured && (!props.is_empty() || shaded) {
            continue;
        }
        out.push((o.block, chain));
    }
    out
}

/// [design, #5771] The bounds of the shapes the model at `path` draws at rest (model space,
/// its root's own transform left out: the space of a record's OBND; [`drawn_shapes`]). `None`
/// for a model that draws nothing or does not read. `sim seamless-doors` frames by it a door
/// whose record's bounds are empty (`fnv_world::door_shape::door_bounds`) or that plays its
/// own sequences.
pub fn model_drawn_bounds(vfs: &fnv_vfs::Vfs, nif: &fnv_nif::Schema, path: &str) -> Option<([f32; 3], [f32; 3])> {
    let data = vfs.read(path)?.ok()?;
    let f = fnv_nif::NifFile::parse(&data, Some(nif)).ok()?;
    let dec = Decoded::new(&f, &data, nif);
    let anim = ModelAnim::new(&f, &dec);
    let objs = scene_objects(&f, &dec);
    let mut out: Option<([f32; 3], [f32; 3])> = None;
    for (block, _) in drawn_shapes(&f, &dec, &objs) {
        let (Some(d), Some(x)) = (dec.blocks[block].as_ref().ok().and_then(|s| s.block_ref("data")).and_then(|r| dec.get(r)), anim.node_to_root(None, 0.0, block)) else { continue };
        for p in mesh_data(d).positions {
            let q = x.apply(p);
            out = Some(match out {
                None => (q, q),
                Some((lo, hi)) => (std::array::from_fn(|k| lo[k].min(q[k])), std::array::from_fn(|k| hi[k].max(q[k]))),
            });
        }
    }
    out
}

/// [design, #5771] Whether the model at `path` shows nothing but darkness
/// (`fnv_world::opening::shows_nothing`), each shape it draws at rest ([`drawn_shapes`]) read
/// as nvf-assets `door_look` reads it: its properties applied from the root down as
/// nvf-assets `shape_props` applies them (the base texture: a texture set's first, an unlit
/// shader's own file, else an NiTexturingProperty's, which an unlit shader's own file
/// outranks), its base texture read where its texture coordinates reach
/// (`fnv_dds::region::texel_max`) unless its material alpha already hides it. `false` for a
/// model that draws nothing or does not read.
pub fn model_shows_nothing(vfs: &fnv_vfs::Vfs, nif: &fnv_nif::Schema, path: &str) -> bool {
    use fnv_world::opening::{alpha_scales, shows_nothing, ShapeLook};
    let Some(Ok(data)) = vfs.read(path) else { return false };
    let Ok(f) = fnv_nif::NifFile::parse(&data, Some(nif)) else { return false };
    let dec = Decoded::new(&f, &data, nif);
    let objs = scene_objects(&f, &dec);
    let mut looks = Vec::new();
    for (block, chain) in drawn_shapes(&f, &dec, &objs) {
        let (mut texture, mut own_texture, mut alpha, mut material_alpha, mut emissive, mut mult) = (None::<String>, false, None, 1.0f32, [0.0f32; 3], 1.0f32);
        for &b in chain.iter().rev() {
            for &r in dec.blocks[b].as_ref().ok().and_then(|s| s.refs("properties")).unwrap_or_default() {
                let (Some(s), Some(raw)) = (dec.get(r), usize::try_from(r).ok().and_then(|r| f.blocks.get(r))) else { continue };
                if let Some(ts) = s.block_ref("texture_set").and_then(|t| dec.get(t)) {
                    texture = ts.list("textures").and_then(|l| l.first()).and_then(|v| match v {
                        fnv_nif::value::Value::Str { text: Some(t), .. } => Some(t.clone()),
                        _ => None,
                    });
                }
                match raw.type_name.as_str() {
                    "BSShaderNoLightingProperty" => {
                        if let Some(name) = s.text("file_name") {
                            texture = Some(name.to_string());
                            own_texture = !name.is_empty();
                        }
                    }
                    "NiTexturingProperty" if !own_texture => {
                        if let Some(name) = s.strukt("base_texture").and_then(|t| t.block_ref("source")).and_then(|t| dec.get(t)).and_then(|t| t.text("file_name")) {
                            texture = Some(name.to_string());
                        }
                    }
                    "NiAlphaProperty" => alpha = Some((s.int("flags").unwrap_or(0), s.int("threshold").unwrap_or(128))),
                    "NiMaterialProperty" => {
                        material_alpha = s.float("alpha").unwrap_or(1.0);
                        emissive = s.floats("emissive_color").and_then(|e| e.try_into().ok()).unwrap_or([0.0; 3]);
                        mult = s.float("emissive_mult").unwrap_or(1.0).max(0.0);
                    }
                    _ => {}
                }
            }
        }
        let alpha_used = alpha.is_some_and(|(flags, threshold)| alpha_scales(flags, threshold));
        let mut look = ShapeLook { alpha_used, material_alpha, texels: None, emits: emissive.into_iter().fold(0.0, f32::max) * mult };
        if !look.invisible() {
            let uvs = dec.blocks[block].as_ref().ok().and_then(|s| s.block_ref("data")).and_then(|r| dec.get(r)).map(|d| mesh_data(d).uv_sets.into_iter().next().unwrap_or_default()).unwrap_or_default();
            let rect = uvs.iter().fold(None, |acc: Option<([f32; 2], [f32; 2])>, uv| Some(acc.map_or((*uv, *uv), |(lo, hi)| ([lo[0].min(uv[0]), lo[1].min(uv[1])], [hi[0].max(uv[0]), hi[1].max(uv[1])]))));
            let bytes = texture.filter(|t| !t.is_empty()).and_then(|t| vfs.read(&fnv_vfs::texture_path(&t))).and_then(Result::ok);
            look.texels = bytes.zip(rect).and_then(|(b, (lo, hi))| fnv_dds::region::texel_max(&b, lo, hi));
        }
        if !(look.invisible() || look.dark()) {
            return false;
        }
        looks.push(look);
    }
    shows_nothing(&looks)
}

/// `p`'s place: its worldspace outdoors, its cell indoors.
fn space(refs: &RefTable, p: &PlacedRef) -> Option<FormId> {
    p.cell.map(|c| refs.world_of(c).unwrap_or(c))
}

fn flag_names(flags: u8) -> Vec<&'static str> {
    [(door_flags::AUTOMATIC, "automatic"), (door_flags::HIDDEN, "hidden"), (door_flags::MINIMAL_USE, "minimal use"), (door_flags::SLIDING, "sliding")]
        .into_iter()
        .filter(|(b, _)| flags & b != 0)
        .map(|(_, n)| n)
        .collect()
}

/// Each model read once.
struct Models<'a> {
    vfs: &'a fnv_vfs::Vfs,
    nif: &'a fnv_nif::Schema,
    read: HashMap<String, Model>,
}

impl Models<'_> {
    fn get(&mut self, path: &str) -> &Model {
        if !self.read.contains_key(path) {
            let m = model(self.vfs, self.nif, path);
            self.read.insert(path.to_string(), m);
        }
        &self.read[path]
    }
}

pub fn gates(lo: &LoadOrder, schema: &Schema, forms: &FormStore, refs: &RefTable, ix: &fnv_world::WorldIndex, vfs: &fnv_vfs::Vfs, nif: &fnv_nif::Schema) -> Value {
    let mut models = Models { vfs, nif, read: HashMap::new() };
    let name = |s: FormId| -> String {
        ix.worldspaces.get(&s.0).and_then(|w| w.edid.clone()).or_else(|| ix.cells.get(&s.0).and_then(|c| c.edid.clone())).unwrap_or_else(|| s.to_string())
    };
    let base_edid = |b: FormId| forms.bases.get(&b).and_then(|b| b.edid.clone());
    // The other references of each place, for the gate models doors stand at.
    let mut by_space: HashMap<FormId, Vec<&PlacedRef>> = HashMap::new();
    for p in refs.refs.values().filter(|p| p.teleport.is_none()) {
        if let Some(s) = space(refs, p) {
            by_space.entry(s).or_default().push(p);
        }
    }
    let mut bases: HashMap<FormId, Option<fnv_world::BaseObject>> = HashMap::new();
    let mut rows = Vec::new();
    let (mut by_reason, mut by_link, mut by_motion) = (BTreeMap::new(), BTreeMap::new(), BTreeMap::new());
    for p in refs.refs.values().filter(|p| p.teleport.is_some() && forms.sig(p.base) == Some(*b"DOOR")) {
        let Some(d) = door_record(lo, schema, p.base.0) else { continue };
        let Some(link) = refs.door_link(p.id) else { continue };
        let marker = p.teleport.and_then(|tp| refs.get(tp.door)).and_then(|q| q.teleport).filter(|t| t.door == p.id).map(|t| t.pos);
        let scale = p.scale.unwrap_or(1.0);
        let frame: Option<DoorFrame> = d.bounds.and_then(|b| door_frame(p.pos, p.rot, scale, b, marker.unwrap_or(p.pos)));
        let thickness = d.bounds.map_or(0.0, |(lo, hi)| (hi[0] - lo[0]).min(hi[1] - lo[1]) * scale);
        let own_path = d.model.as_deref().and_then(fnv_world::placed::archive_path);
        let (own, open_close, other_sequences, several, played, own_motion) = match &own_path {
            Some(path) => {
                let m = models.get(path);
                let moving = m.pieces.iter().filter(|x| x.motion != PieceMotion::Still).count();
                let other = m.sequences.iter().any(|s| !s.eq_ignore_ascii_case("open") && !s.eq_ignore_ascii_case("close"));
                (Some(m.json()), m.open_close, other, moving > 1, plays(m.pieces.iter().map(|x| x.motion)), m.motion())
            }
            None => (None, false, false, false, false, "none".to_string()),
        };
        let inputs = DoorInputs { frame, flags: d.flags, open_close, other_sequences, thickness, marker, two_leaves: false, model_fade: d.model.as_deref().and_then(fnv_world::door_shape::model_fade_exception) };
        let (kind, why) = if played { classify_played(&inputs) } else { classify(&inputs) };
        // The gate model this door stands at, when its own model moves nothing (an invisible
        // door): the nearest other reference whose model's Open sequence moves something and
        // whose opening stands at the door's (`fnv_world::gate::stands_at`).
        let mut at: Option<(f32, &PlacedRef, DoorFrame, String)> = None;
        if let (Some(f), Some(s), "none") = (frame, space(refs, p), own_motion.as_str()) {
            let front = marker.unwrap_or_else(|| f.world([0.0, 100.0, 0.0]));
            let reach = f.half_width + GATE_SIDE + GATE_REACH + 1024.0;
            for q in by_space.get(&s).into_iter().flatten() {
                let dist = ((q.pos[0] - p.pos[0]).powi(2) + (q.pos[1] - p.pos[1]).powi(2) + (q.pos[2] - p.pos[2]).powi(2)).sqrt();
                if dist > reach || at.as_ref().is_some_and(|a| a.0 <= dist) {
                    continue;
                }
                let Some(b) = bases.entry(q.base).or_insert_with(|| base_object(lo, schema, q.base.0)) else { continue };
                let (Some(path), Some(bounds)) = (b.model_path(), b.bounds) else { continue };
                let Some(g) = door_frame(q.pos, q.rot, q.scale.unwrap_or(1.0), bounds, front) else { continue };
                if stands_at(&f, &g) && models.get(&path).moves() {
                    at = Some((dist, *q, g, path));
                }
            }
        }
        let base = base_edid(p.base).unwrap_or_default();
        let model = own_path.clone().unwrap_or_default();
        let mut reasons = Vec::new();
        if at.is_some() {
            reasons.push("stands at a gate model");
        }
        if played {
            reasons.push("its Open sequence slides, lifts, rolls or tips a piece");
        } else if several {
            reasons.push("its Open sequence swings several leaves");
        }
        if frame.is_some_and(|f| 2.0 * f.half_width > *DOUBLE_WIDTH_RANGE.end()) {
            reasons.push("wider than a double door");
        }
        if base.to_ascii_lowercase().contains("gate") || model.contains("gate") {
            reasons.push("named a gate");
        }
        if reasons.is_empty() {
            continue;
        }
        for r in &reasons {
            bump(&mut by_reason, *r);
        }
        bump(&mut by_link, format!("{:?}", link.kind));
        let gate = at.map(|(dist, q, g, path)| {
            let m = models.get(&path);
            bump(&mut by_motion, format!("gate model: {}", m.motion()));
            let bottom = frame.map(|f| f.local(g.origin).map(|x| x.round()));
            json!({"ref": q.id.to_string(), "base": base_edid(q.base), "type": forms.sig(q.base).map(|s| String::from_utf8_lossy(&s).into_owned()),
                "model": path, "distance": dist.round(), "bottom_in_door_frame": bottom,
                "frame": {"width": (2.0 * g.half_width).round(), "height": g.height.round()}, "model_info": m.json()})
        });
        if gate.is_none() {
            bump(&mut by_motion, format!("own model: {own_motion}"));
        }
        rows.push(json!({
            "door": p.id.to_string(), "edid": p.edid, "base": base, "model": model, "space": space(refs, p).map(name),
            "reasons": reasons, "flags": flag_names(d.flags), "kind": format!("{kind:?}").to_lowercase(), "reason": (!why.is_empty()).then_some(why),
            "frame": frame.map(|f| json!({"width": (2.0 * f.half_width).round(), "height": f.height.round(), "thickness": thickness.round()})),
            "link": format!("{:?}", link.kind), "mutual": link.mutual,
            "partner": link.to_door.to_string(), "partner_base": refs.get(link.to_door).and_then(|q| base_edid(q.base)),
            "partner_space": refs.get(link.to_door).and_then(|q| space(refs, q)).map(name),
            "own_model": own, "gate_model": gate,
        }));
    }
    json!({
        "schema": "fnv.sim.gates/1",
        "summary": {"gates": rows.len(), "by_reason": by_reason, "by_link": by_link, "by_motion": by_motion},
        "gates": rows,
    })
}
