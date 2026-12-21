//! The bounce light's ray-query kernels, each tested once as it is made (#8761; docs/design/rtgi-entry.md "The
//! kernels' self-test"): the exterior window's (rtgi_window/render.rs), the entry's reach and moments kernels and the
//! live lane's (rtgi_volume/entry/device.rs). Each is its own pipeline object, so each is tested: the live lane's is
//! made from the same source and target as the window's and may be answered by the window's compile through the
//! pipeline cache [observed, #8761: 8-11 ms after the window's], so a bad window binary may be the lane's too.
//!
//! [observed 16-18 Dec 2026, RTX 5070 Ti, NVIDIA 621.40, #8761] The driver sometimes compiles the window's kernel
//! into a binary whose structure queries meet nothing, with no error, and the saved pipeline cache keeps it for every
//! later start; the entry's two kernels have a second binary in a few saved caches too [hypothesis: the same fault].
//! A wrong answer is checked on the same pipeline with fresh resources. A repeatable failure or an
//! inconclusive recheck means the kernel is made once more in a way no
//! cached binary can answer ([`Kernel::recompiled`]) and tested again; wrong again, it is an error, which refuses its
//! row through the path of a kernel not made (the stock light). After a confirmed failure this run's driver cache is not
//! saved, and its file is removed (pipeline_disk_cache.rs [`kernel_failed_self_test`]).
//!
//! [`kernel_failed_self_test`]: crate::pipeline_disk_cache::kernel_failed_self_test

use bevy::prelude::*;
use bevy::render::render_resource::RENDER_DEVICE_API_GATE;
use nvf_rtgi_live::{self_test, Kernel, Poll, SelfTest, Target};
use std::sync::{Arc, PoisonError, RwLockReadGuard};
use std::time::Instant;

/// The read side of the gate that pipeline creation and the poll thread hold, around each driver call.
fn gate() -> RwLockReadGuard<'static, ()> {
    RENDER_DEVICE_API_GATE.read().unwrap_or_else(PoisonError::into_inner)
}

/// `target`'s kernel made through `cache` (the renderer's driver cache, kept on disk), then tested on this thread (a
/// thread of its own, never a frame's). Poll here because the render poller starts at first cleanup
/// (gpu_poll.rs). `who` and `kernel` name it in the lines: `"<who>: <kernel>'s self-test passed (…)"`.
pub(crate) fn made(device: &wgpu::Device, queue: &wgpu::Queue, target: Target, cache: Option<&wgpu::PipelineCache>, who: &str, kernel: &str) -> Result<Arc<Kernel>, String> {
    let make = |again: bool| {
        let start = Instant::now();
        let kernel = {
            let _gate = gate();
            if again { Kernel::recompiled(device, target) } else { Kernel::cached(device, target, cache) }
        };
        info!("{who}: {target:?} pipeline made in {:.1} ms (retry {again})", start.elapsed().as_secs_f64() * 1e3);
        kernel.map(Arc::new)
    };
    let test = |k: &Arc<Kernel>| {
        let start = Instant::now();
        let result = self_test(device, queue, k, Poll::Wait, &gate);
        info!("{who}: {target:?} self-test took {:.1} ms", start.elapsed().as_secs_f64() * 1e3);
        result
    };
    let given_up = |k: Arc<Kernel>| {
        let _gate = gate();
        drop(k);
    };
    tested(make, test, given_up, crate::pipeline_disk_cache::kernel_failed_self_test, who, kernel)
}

/// The kernel `make` gives (`false`: as before; `true`: compiled again, no cached binary answering), judged by `test`.
/// Passed, or a test that could not run (nothing known: the kernel is used, as before the test): the kernel. Wrong:
/// check the same pipeline once more with a new room and readback. Only a pass clears it. Otherwise
/// call `failed` once, discard the suspect pipeline, and require a verified replacement.
fn tested<K>(mut make: impl FnMut(bool) -> Result<K, String>, mut test: impl FnMut(&K) -> SelfTest, mut given_up: impl FnMut(K), failed: impl FnOnce(), who: &str, kernel: &str) -> Result<K, String> {
    let first = make(false)?;
    let why = match test(&first) {
        SelfTest::Passed(what) => {
            info!("{who}: {kernel}'s self-test passed ({what})");
            return Ok(first);
        }
        SelfTest::NotRun(why) => {
            warn!("{who}: {kernel}'s self-test could not run, {why}; the kernel is used untested");
            return Ok(first);
        }
        SelfTest::Wrong(why) => why,
    };
    warn!("{who}: {kernel}'s self-test failed: {why}; checking the same pipeline with a fresh room (#8761)");
    match test(&first) {
        SelfTest::Passed(what) => {
            warn!("{who}: {kernel}'s self-test passed on the same pipeline ({what})");
            return Ok(first);
        }
        SelfTest::Wrong(detail) => warn!("{who}: {kernel}'s self-test failed again on the same pipeline: {detail}"),
        SelfTest::NotRun(detail) => warn!("{who}: {kernel}'s self-test could not run again on the same pipeline: {detail}"),
    }
    failed();
    given_up(first);
    let second = make(true).map_err(|e| format!("its self-test failed ({why}) and it could not be made again: {e}"))?;
    match test(&second) {
        SelfTest::Passed(what) => {
            info!("{who}: {kernel}'s self-test passed on its second compile ({what})");
            Ok(second)
        }
        SelfTest::NotRun(again) => {
            given_up(second);
            Err(format!("{who}: {kernel}'s self-test failed ({why}) and the replacement could not be verified ({again})"))
        }
        SelfTest::Wrong(again) => {
            given_up(second);
            warn!("{who}: {kernel} failed its self-test again on its second compile: {again}; refused for this launch, the stock light (#8761)");
            Err(format!("its self-test failed twice ({again})"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    /// Made-up answers in turn: what is made, how often, and whether the cache is told.
    fn run(answers: &[SelfTest]) -> (Result<u32, String>, Vec<bool>, bool, Vec<u32>) {
        let (asked, failed, dropped, answer) = (RefCell::new(Vec::new()), Cell::new(false), RefCell::new(Vec::new()), Cell::new(0));
        let make = |again: bool| {
            asked.borrow_mut().push(again);
            Ok(if again { 2 } else { 1 })
        };
        let test = |_: &u32| {
            answer.set(answer.get() + 1);
            answers[answer.get() - 1].clone()
        };
        let out = tested(make, test, |k| dropped.borrow_mut().push(k), || failed.set(true), "test", "the kernel");
        (out, asked.into_inner(), failed.get(), dropped.into_inner())
    }

    #[test]
    fn a_kernel_that_fails_its_self_test_is_made_again_and_refused_if_it_fails_again() {
        let (passed, wrong, not_run) = (SelfTest::Passed("p".into()), SelfTest::Wrong("w".into()), SelfTest::NotRun("n".into()));
        // Passed: the first compile, made once, the cache left alone.
        assert_eq!(run(std::slice::from_ref(&passed)), (Ok(1), vec![false], false, vec![]));
        // Not run: nothing known, the kernel used as before the test.
        assert_eq!(run(std::slice::from_ref(&not_run)), (Ok(1), vec![false], false, vec![]));
        // A transient miss: the same pipeline succeeds, the cache stays.
        assert_eq!(run(&[wrong.clone(), passed.clone()]), (Ok(1), vec![false], false, vec![]));
        for recheck in [wrong.clone(), not_run.clone()] {
            assert_eq!(run(&[wrong.clone(), recheck.clone(), passed.clone()]), (Ok(2), vec![false, true], true, vec![1]));
            let (out, asked, failed, dropped) = run(&[wrong.clone(), recheck, not_run.clone()]);
            assert!(out.unwrap_err().contains("could not be verified"));
            assert_eq!((asked, failed, dropped), (vec![false, true], true, vec![1, 2]));
        }
        // Wrong on both pipelines: refused, both let go.
        let (out, asked, failed, dropped) = run(&[wrong.clone(), wrong.clone(), wrong]);
        assert!(out.unwrap_err().contains("self-test failed twice"));
        assert_eq!((asked, failed, dropped), (vec![false, true], true, vec![1, 2]));
    }
}
