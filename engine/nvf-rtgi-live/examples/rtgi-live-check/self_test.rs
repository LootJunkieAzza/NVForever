//! The kernels' self-test (#8761, `nvf_rtgi_live::self_test`) on this device: each kernel the renderer makes (Moments,
//! Reach, and Texture where live updates can write) passes it, as first made and as compiled again for one that failed
//! it (`Kernel::recompiled`: no pipeline cache, no zeroing of workgroup memory). A FAIL here is a self-test that would
//! refuse a healthy kernel, or a second compile that does not trace.

use super::fixtures::rooms;
use super::gpu::Gpu;
use nvf_rtgi::{prepare, SceneLimits};
use nvf_rtgi_live::{self_test, Config, Kernel, Points, Poll, SelfTest, Tables, Target};
use std::sync::{mpsc, Arc};

pub fn run(gpu: &Gpu) -> Result<bool, String> {
    let mut targets = vec![Target::Moments, Target::Reach];
    if gpu.writes.is_ok() {
        targets.push(Target::Texture);
    }
    let mut passed = true;
    for target in targets {
        let kernels = [("made", Kernel::new(&gpu.device, target)?), ("compiled again", Kernel::recompiled(&gpu.device, target)?)];
        for (how, kernel) in kernels {
            let answer = self_test(&gpu.device, &gpu.queue, &Arc::new(kernel), Poll::Wait, &|| ());
            let ok = matches!(answer, SelfTest::Passed(_));
            println!("{} self-test, the {target:?} kernel {how}: {answer:?}", if ok { "PASS" } else { "FAIL" });
            passed &= ok;
        }
    }
    gpu.sound()?;
    Ok(passed)
}

/// Pair each test of one warmed pipeline with a room build and a Reach dispatch on the same queue.
pub fn stress(gpu: &Gpu, rounds: usize) -> Result<bool, String> {
    let mut fixtures = Vec::new();
    rooms(&mut fixtures);
    let fixture = fixtures.first().ok_or("no stress fixture")?;
    let scene = prepare(fixture.scene(&fixture.parts), &SceneLimits::default(), 1, &|| false)
        .map_err(|e| e.to_string())?;
    let tables = Tables::new(&scene, &fixture.along)?;
    let points = Points::at(fixture.from.clone(), &scene, &tables)?;
    let config = Config::default();

    let kernel = gpu.kernel(Target::Moments)?;
    let test = |kernel: &Arc<Kernel>| self_test(&gpu.device, &gpu.queue, kernel, Poll::Wait, &|| ());
    let baseline = test(&kernel);
    println!("Moments stress serial baseline: {baseline:?}");

    let (test_failures, room_failures, tested) = std::thread::scope(|scope| {
        // A rendezvous starts each pair. The room worker can finish its current call before the
        // next pair starts, and dropping the sender lets it exit if the test thread unwinds.
        let (start, next) = mpsc::sync_channel(0);
        let room_worker = scope.spawn(move || {
            let mut failed = 0;
            while let Ok(round) = next.recv() {
                let work = gpu.room(&tables)
                    .and_then(|room| gpu.run(Target::Reach, &room, &points, &fixture.light, &config));
                if let Err(why) = work {
                    failed += 1;
                    if failed <= 3 {
                        println!("FAIL stress round {round}, room work: {why}");
                    }
                }
            }
            failed
        });
        let (mut failed, mut tested) = (0, 0);
        for round in 1..=rounds {
            if start.send(round).is_err() {
                break;
            }
            let answer = test(&kernel);
            tested += 1;
            if !matches!(answer, SelfTest::Passed(_)) {
                failed += 1;
                if failed <= 3 {
                    println!("FAIL stress round {round}, Moments self-test: {answer:?}");
                }
            }
        }
        drop(start);
        room_worker.join().map(|room_failed| (failed, room_failed, tested))
    }).map_err(|_| "stress room worker panicked")?;

    println!("Moments stress: {tested}/{rounds} rounds, {test_failures} self-test failures, {room_failures} room failures");
    let same = test(&kernel);
    println!("Moments stress serial retest of same kernel: {same:?}");
    let recompiled = test(&Arc::new(Kernel::recompiled(&gpu.device, Target::Moments)?));
    println!("Moments stress serial retest of recompiled kernel: {recompiled:?}");
    gpu.sound()?;
    Ok(tested == rounds
        && test_failures == 0
        && room_failures == 0
        && [baseline, same, recompiled].iter().all(|answer| matches!(answer, SelfTest::Passed(_))))
}
