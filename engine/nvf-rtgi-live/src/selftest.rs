//! A ray-query kernel's self-test (#8761): one dispatch against a fixed tiny room whose answer is known, run once on
//! each kernel the renderer makes, right after it is made, on the thread that made it.
//!
//! [observed 16-18 Dec 2026, RTX 5070 Ti, Vulkan, NVIDIA 621.40, #8761] About 1 in 65 cold compiles of the exterior
//! window's kernel gave a binary whose acceleration-structure queries meet nothing, with no error; the pipeline cache
//! then kept it for every later start. The point's own near list is tested by the solver's own triangle test, without
//! the structure (kernel.wgsl `gather`), and that still works in such a binary: the test's point has an empty list
//! ([`Points::alone`]), so only the structure can answer its rays.
//!
//! The room [design]: a closed box of twelve one-sided triangles (the default material, its back culled), their
//! fronts out, about one point near its centre, 64 rays. Every ray of a healthy kernel meets a wall from behind: 64
//! hits, 64 backs (the CPU reference, `nvf_rtgi::classified`, gives that: the test below). A kernel whose structure
//! queries meet nothing meets none: 0 hits, 0 backs. Moments and Reach are judged by the hits (more than half of the
//! rays), Texture, in the window's mode, by the point's word (2, inside; 0 where nothing was met: kernel.wgsl
//! `store_point`). The room is built by the same path the real scenes take ([`Room::new`], its structures recorded
//! in the same encoder as the dispatch, [`Live`] with the kernel's own pipeline and bindings).
//!
//! [hypothesis] Cost: twelve triangles' tables and structures (a few kilobytes), one workgroup of 64 invocations and
//! a readback of at most 64 bytes, on a thread of its own: well under a millisecond of GPU time and a frame or two of
//! waiting for the readback a kernel. Not measured.

use crate::accel::scoped;
use crate::live::{probe_row, reach_of, read_batch, Config, Gated, Kernel, Live, Poll, Room, Target, Until};
use crate::tables::{PackedLight, Points, Tables};
use nvf_rtgi::{directions, prepare, Instance, LightState, Material, Mesh, PreparedScene, SceneInput, SceneLimits, V3};
use std::sync::Arc;
use std::time::{Duration, Instant};
use wgpu::util::DeviceExt;

/// Rays of the test's point: a workgroup's lanes, a ray each.
const RAYS: usize = 64;
/// Half a side of the box, in world units.
const HALF: f32 = 64.0;
/// The test's point: near the box's centre, off its planes of symmetry [design].
const AT: V3 = V3([1.5, -2.5, 3.5]);
/// [design] The longest the test waits for its readback; past it the test was not run.
const WAIT: Duration = Duration::from_secs(10);
/// Outside every target's valid output. As a Moments float it is a NaN.
const UNWRITTEN: [u8; 4] = [0xff; 4];

/// What a kernel's self-test found; each with what the kernel wrote, for the log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SelfTest {
    /// Its rays met the room as they should.
    Passed(String),
    /// They did not: the kernel is not to be used.
    Wrong(String),
    /// The test could not be run (a device error, the wait, a kernel of no test): nothing is known of the kernel.
    NotRun(String),
}

/// The self-test of `kernel` (the module notes): the room made, one dispatch, the readback awaited on this thread with
/// `poll` (the renderer's polling thread, or short waits here), each driver call under `gate` (as
/// [`crate::WgpuWaves::with_gate`]'s). Moments, Reach and Texture are tested; another kernel is [`SelfTest::NotRun`].
pub fn self_test<G>(device: &wgpu::Device, queue: &wgpu::Queue, kernel: &Arc<Kernel>, poll: Poll, gate: &impl Fn() -> G) -> SelfTest {
    match run(device, queue, kernel, poll, gate) {
        Ok(bytes) => judge(kernel.target(), &bytes, RAYS as u32),
        Err(why) => SelfTest::NotRun(why),
    }
}

/// What the kernel wrote of the test's point.
fn run<G>(device: &wgpu::Device, queue: &wgpu::Queue, kernel: &Arc<Kernel>, poll: Poll, gate: &impl Fn() -> G) -> Result<Vec<u8>, String> {
    let target = kernel.target();
    if !matches!(target, Target::Moments | Target::Reach | Target::Texture) {
        return Err(format!("no self-test for the {target:?} kernel"));
    }
    let (_, tables, points) = test_room()?;
    let light = PackedLight::of(&LightState::default())?;
    // The window's mode: Texture then says whether the point is inside. Nothing emits; nothing is lit.
    let config = Config { points: 1, emission: 0.0, emission_gain: 0.0, window: true, ..Config::default() };
    let room = {
        let _gate = gate();
        Gated::new(Arc::new(Room::new(device, &tables)?), gate)
    };
    let atlas = if target == Target::Texture {
        let (_, [width, height, depth_or_array_layers]) = points.layout();
        let _gate = gate();
        let made = scoped(device, "the self-test's texture", || {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("rtgi_live_self_test"),
                size: wgpu::Extent3d { width, height, depth_or_array_layers },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D3,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::STORAGE_BINDING,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            (texture, view)
        })?;
        Some(Gated::new(made, gate))
    } else {
        None
    };
    let live = Live::packed_gated(device, kernel.clone(), Arc::clone(&room), &points, &light, &config, atlas.as_ref().map(|a| &a.1), gate)?;
    let live = Gated::new(live, gate);
    let sentinel = {
        let _guard = gate();
        let contents = UNWRITTEN.repeat(live.out().size() as usize / UNWRITTEN.len());
        scoped(device, "the self-test's output sentinel", || {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("rtgi_live_self_test_sentinel"),
                contents: &contents,
                usage: wgpu::BufferUsages::COPY_SRC,
            })
        })?
    };
    let sentinel = Gated::new(sentinel, gate);
    let until = Until { deadline: Instant::now() + WAIT, cancel: &|| false, poll };
    let encode = |encoder: &mut wgpu::CommandEncoder| {
        room.record_build(encoder);
        // Keep initialization, dispatch and readback in one submission. Live::encode leaves the output intact.
        encoder.copy_buffer_to_buffer(&sentinel, 0, live.out(), 0, live.out().size());
        live.encode(encoder, 0, None);
    };
    let (bytes, _) = read_batch(device, queue, live.out(), || None::<&wgpu::Buffer>, until, gate, encode, || ()).map_err(|r| r.to_string())?;
    Ok(bytes)
}

/// The test's scene, its tables and its point (the module notes).
fn test_room() -> Result<(PreparedScene, Tables, Points), String> {
    let axis = |k: usize| -> [f32; 3] { std::array::from_fn(|i| if i == k % 3 { HALF } else { 0.0 }) };
    let (mut positions, mut indices) = (Vec::new(), Vec::new());
    for k in 0..3 {
        let (a, b) = (axis(k + 1), axis(k + 2));
        for out in [1.0f32, -1.0] {
            // The side at out x HALF along axis k; u x v along the outward normal (a x b is along +k).
            let (u, v) = if out > 0.0 { (a, b) } else { (b, a) };
            let centre = axis(k).map(|c| out * c);
            let corner = |su: f32, sv: f32| -> [f32; 3] { std::array::from_fn(|i| centre[i] + su * u[i] + sv * v[i]) };
            let first = positions.len() as u32;
            positions.extend([corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0)]);
            indices.extend([0, 1, 2, 0, 2, 3].map(|i| first + i));
        }
    }
    let mesh = Mesh { positions, indices, ..Mesh::default() };
    let placed = Instance { mesh: 0, material: 0, world_from_local: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]] };
    let input = SceneInput { meshes: vec![mesh], instances: vec![placed], materials: vec![Material::default()], textures: Vec::new() };
    let scene = prepare(input, &SceneLimits::default(), 1, &|| false).map_err(|e| format!("the self-test's room: {e}"))?;
    let tables = Tables::new(&scene, &directions(RAYS))?;
    Ok((scene, tables, Points::alone(AT)))
}

/// What `target`'s words of the test's point say, of `rays` rays (the module notes).
fn judge(target: Target, bytes: &[u8], rays: u32) -> SelfTest {
    let met = |hits: u32, backs: u32| {
        // More hits than rays is no answer (a garbage word; the moments' hits are a float cast); `rays / 2` as
        // `2 * hits` would overflow on such a word.
        if hits > rays {
            SelfTest::Wrong(format!("{hits} hits of {rays} rays, more than were cast ({backs} from behind)"))
        } else if backs > hits {
            SelfTest::Wrong(format!("{backs} back hits exceed {hits} hits"))
        } else if hits > rays / 2 {
            SelfTest::Passed(format!("{hits} of {rays} rays met the test room, {backs} from behind"))
        } else {
            SelfTest::Wrong(format!("{hits} of {rays} rays met the test room's closed walls ({backs} from behind), more than half expected"))
        }
    };
    let row_size = match target {
        Target::Reach => 8,
        Target::Moments => 64,
        Target::Texture => 4,
        other => return SelfTest::NotRun(format!("no self-test for the {other:?} kernel")),
    };
    let Some(bytes) = bytes.get(..row_size) else {
        return SelfTest::NotRun("nothing was read back".into());
    };
    if bytes.as_chunks::<4>().0.contains(&UNWRITTEN) {
        return SelfTest::Wrong("the self-test's output retained an unwritten word".into());
    }
    match target {
        Target::Reach => {
            let [hits, backs] = reach_of(bytes)[0];
            met(hits, backs)
        }
        Target::Moments => {
            let (probe, raw) = probe_row(bytes.try_into().expect("a 64-byte Moments row"));
            let whole = raw.into_iter().all(|n| n >= 0.0 && f64::from(n) <= f64::from(u32::MAX) && n.fract() == 0.0);
            if !whole || probe.shadow_rays > probe.lamps {
                return SelfTest::Wrong(format!("invalid Moments counters [hits, backs, lamps, shadow rays]: {raw:?}"));
            }
            met(probe.hits, probe.backs)
        }
        Target::Texture => match bytes.first_chunk::<4>().map(|w| u32::from_le_bytes(*w)) {
            Some(2) => SelfTest::Passed("the test point inside the closed room".into()),
            Some(word) => SelfTest::Wrong(format!("the test point's word {word}, 2 (inside the closed room) expected; 0 is a point whose rays met nothing")),
            None => unreachable!("a 4-byte Texture word"),
        },
        _ => unreachable!("only self-test targets have a row size"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made-up words: a kernel's answers judged.
    #[test]
    fn the_answers_are_judged_by_the_rays_that_met_the_room() {
        let words = |w: &[u32]| bytemuck::cast_slice::<u32, u8>(w).to_vec();
        let passed = |s: SelfTest| matches!(s, SelfTest::Passed(_));
        let wrong = |s: SelfTest| matches!(s, SelfTest::Wrong(_));
        // Reach: more than half of 40 rays met the walls.
        assert!(passed(judge(Target::Reach, &words(&[40, 40]), 40)));
        assert!(passed(judge(Target::Reach, &words(&[21, 3]), 40)));
        assert!(wrong(judge(Target::Reach, &words(&[20, 20]), 40)), "half is not enough");
        assert!(wrong(judge(Target::Reach, &words(&[0, 0]), 40)), "the faulty binary: nothing met");
        assert!(wrong(judge(Target::Reach, &words(&[40, 41]), 40)));
        // Moments: the hits are the fourth word of sixteen, as a float.
        let probe = |hits: f32, backs: f32| {
            let mut w = [0u32; 16];
            (w[3], w[7]) = (hits.to_bits(), backs.to_bits());
            words(&w)
        };
        assert!(passed(judge(Target::Moments, &probe(40.0, 40.0), 40)));
        assert!(wrong(judge(Target::Moments, &probe(0.0, 0.0), 40)));
        assert!(wrong(judge(Target::Moments, &probe(7.0, 7.0), 40)));
        // More hits than rays, or a garbage word (a huge float casts to u32::MAX): wrong, never a pass by overflow.
        assert!(wrong(judge(Target::Reach, &words(&[41, 41]), 40)), "more hits than rays");
        assert!(wrong(judge(Target::Reach, &words(&[u32::MAX, 0]), 40)));
        assert!(wrong(judge(Target::Reach, &words(&[0x8000_0015, 0]), 40)), "2 * hits would wrap to 42, a pass");
        assert!(wrong(judge(Target::Moments, &probe(41.0, 41.0), 40)));
        assert!(wrong(judge(Target::Moments, &probe(1.0e30, 0.0), 40)));
        assert!(wrong(judge(Target::Moments, &probe(39.5, 39.0), 40)));
        assert!(wrong(judge(Target::Moments, &probe(40.0, f32::NAN), 40)));
        assert!(wrong(judge(Target::Moments, &probe(40.0, -1.0), 40)));
        assert!(wrong(judge(Target::Moments, &probe(39.0, 40.0), 40)));
        for (target, words) in [(Target::Reach, 2), (Target::Moments, 16), (Target::Texture, 1)] {
            let missing = judge(target, &UNWRITTEN.repeat(words), 40);
            assert!(matches!(missing, SelfTest::Wrong(ref why) if why.contains("unwritten")), "{target:?}: {missing:?}");
            let missed = judge(target, &vec![0; words * 4], 40);
            assert!(matches!(missed, SelfTest::Wrong(ref why) if !why.contains("unwritten")), "{target:?}: {missed:?}");
        }
        // Texture, in the window's mode: 2 inside; 0 written (nothing met), 1 not held.
        assert!(passed(judge(Target::Texture, &words(&[2]), 40)));
        assert!(wrong(judge(Target::Texture, &words(&[0]), 40)));
        assert!(wrong(judge(Target::Texture, &words(&[1]), 40)));
        // Nothing read back, or a kernel of no test: not run, neither passed nor wrong.
        for (target, bytes) in [(Target::Reach, vec![]), (Target::Moments, vec![0; 8]), (Target::Texture, vec![]), (Target::Replay, words(&[1; 40])), (Target::Guard, words(&[2]))] {
            assert!(matches!(judge(target, &bytes, 40), SelfTest::NotRun(_)), "{target:?}");
        }
    }

    /// The room as the CPU solver sees it: every ray of the point meets a wall from behind, so a healthy kernel has
    /// all its hits and all of them backs, and a kernel whose structure meets nothing has none. Its point lists no
    /// triangle near it.
    #[test]
    fn every_ray_of_the_test_point_meets_a_wall_from_behind() {
        let (scene, tables, points) = test_room().unwrap();
        assert_eq!((tables.triangles(), tables.rays()), (12, RAYS as u32));
        assert_eq!(points.positions(), [AT]);
        assert_eq!(points.near(), [0, 0, 0]);
        assert_eq!(points.layout(), (3, [3, 3, 12]));
        let counted = nvf_rtgi::classified(&scene, &[AT], &directions(RAYS), 1, &|| false).unwrap();
        assert_eq!(counted, [[RAYS as u32; 2]]);
        let [hits, backs] = counted[0];
        assert!(matches!(judge(Target::Reach, bytemuck::cast_slice(&[hits, backs]), RAYS as u32), SelfTest::Passed(_)));
        // The window's rule (kernel.wgsl `store_point`): inside.
        assert!(backs > hits / 4);
    }
}
