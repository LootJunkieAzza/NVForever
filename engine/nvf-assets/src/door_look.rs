//! Whether a door's model shows nothing but darkness, for the openings of seamless doors
//! (nvf-play `seamless::opening`, fnv-world `opening`, docs/design/seamless-doors.md §13,
//! #5771): NVForever's own design, not a fact about the original game.
//!
//! Read on the thread that asks, from the file alone (no meshes, materials or textures made
//! for the GPU): the NIF's blocks and, of a shape its material alpha does not already hide,
//! the texels of its base texture its texture coordinates reach. Once a model, kept for the
//! session.

use crate::data::GameData;
use crate::nif_spawn::{is_editor_marker, shaded_model, shape_props};
use fnv_nif::scene::{mesh_data, scene_objects, Decoded, SceneObject, SHAPE_TYPES};
use fnv_nif::NifFile;
use fnv_world::opening::{alpha_scales, ShapeLook};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

/// [design, #5771] Whether the model at `path` (an archive path, `meshes\…`) shows nothing
/// but darkness (`fnv_world::opening::shows_nothing`): each shape the renderer draws of it
/// (hidden shapes, editor markers and helper shapes left out, as `model_glow` leaves them)
/// read as `fnvtool sim seamless-doors` reads it, by its properties (`shape_props`: its alpha
/// property, material and base texture) and its base texture where its texture coordinates
/// reach (`fnv_dds::region::texel_max`). Read once a model; `false` for a model that draws
/// nothing or cannot be read.
pub fn shows_nothing(data: &GameData, path: &str) -> bool {
    static SEEN: LazyLock<Mutex<HashMap<String, bool>>> = LazyLock::new(Default::default);
    if let Some(v) = SEEN.lock().ok().and_then(|m| m.get(path).copied()) {
        return v;
    }
    let v = crate::guard::guarded(|| Ok::<_, String>(read(data, path))).unwrap_or(false);
    if let Ok(mut m) = SEEN.lock() {
        m.insert(path.to_string(), v);
    }
    v
}

fn read(data: &GameData, path: &str) -> bool {
    let Some(bytes) = data.read(path) else { return false };
    let schema = data.schema.clone();
    let Ok(file) = NifFile::parse(&bytes, Some(&schema)) else { return false };
    let dec = Decoded::new(&file, &bytes, &schema);
    let objects = scene_objects(&file, &dec);
    let by_block: HashMap<usize, &SceneObject> = objects.iter().map(|o| (o.block, o)).collect();
    let hidden = |b: usize| dec.blocks[b].as_ref().ok().and_then(|s| s.int("flags")).unwrap_or(0) & 1 != 0 || is_editor_marker(by_block.get(&b).and_then(|o| o.name.as_deref()));
    let shaded = shaded_model(&file, &dec);
    let mut looks = Vec::new();
    for o in objects.iter().filter(|o| !o.is_node && SHAPE_TYPES.contains(&o.type_name.as_str())) {
        let mut shown = !hidden(o.block);
        let (mut cur, mut depth) = (o.parent, 0);
        while let Some(p) = cur.filter(|_| depth < 512) {
            shown &= !hidden(p);
            cur = by_block.get(&p).and_then(|po| po.parent);
            depth += 1;
        }
        if !shown {
            continue;
        }
        let props = shape_props(&file, &dec, o, &by_block);
        if props.is_helper(shaded) {
            continue;
        }
        let (emissive, mult) = props.emissive_parts();
        let alpha_used = props.alpha.is_some_and(|(flags, threshold)| alpha_scales(flags, threshold));
        let mut look = ShapeLook { alpha_used, material_alpha: props.alpha_part(), texels: None, emits: emissive.into_iter().fold(0.0, f32::max) * mult };
        if !look.invisible() {
            let uvs = dec.blocks[o.block].as_ref().ok().and_then(|s| s.block_ref("data")).and_then(|r| dec.get(r)).map(|d| mesh_data(d).uv_sets.into_iter().next().unwrap_or_default()).unwrap_or_default();
            let rect = uvs.iter().fold(None, |acc: Option<([f32; 2], [f32; 2])>, uv| Some(acc.map_or((*uv, *uv), |(lo, hi)| ([lo[0].min(uv[0]), lo[1].min(uv[1])], [hi[0].max(uv[0]), hi[1].max(uv[1])]))));
            let texture = props.textures.first().filter(|t| !t.is_empty()).and_then(|t| data.read(&fnv_vfs::texture_path(t)));
            look.texels = texture.zip(rect).and_then(|(b, (lo, hi))| fnv_dds::region::texel_max(&b, lo, hi));
        }
        if !(look.invisible() || look.dark()) {
            return false;
        }
        looks.push(look);
    }
    fnv_world::opening::shows_nothing(&looks)
}
