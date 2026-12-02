//! Opt-in CPU-side character plan timings. Each successful plan counts once,
//! including held plans that can skip individual collision queries.

use bevy::prelude::*;
use std::sync::{OnceLock, atomic::{AtomicU64, Ordering::Relaxed}};
use std::time::{Duration, Instant};

const ENV: &str = "NVF_PLAY_TEST_NPC_SWEEP_METRICS";
const PERIOD: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(super) struct Counters {
    fixed: AtomicU64,
    batched: AtomicU64,
    checks: AtomicU64,
    plan_ns: AtomicU64,
    check_ns: AtomicU64,
}

pub(super) enum Kind {
    Fixed,
    Batch,
    Check,
}

static COUNTERS: OnceLock<Option<Counters>> = OnceLock::new();

pub(super) fn install(app: &mut App) {
    if COUNTERS.get_or_init(|| {
        std::env::var(ENV).is_ok_and(|value| value.trim() == "1").then(Counters::default)
    }).is_some() {
        app.add_systems(Last, report);
    }
}

pub(super) fn get() -> Option<&'static Counters> {
    COUNTERS.get().and_then(Option::as_ref)
}

#[inline]
pub(super) fn measure<T>(counters: Option<&Counters>, plan: impl FnOnce() -> (T, Kind)) -> T {
    let Some(counters) = counters else { return plan().0 };
    let start = Instant::now();
    let (result, kind) = plan();
    let ns = start.elapsed().as_nanos() as u64;
    let (calls, time) = match kind {
        Kind::Fixed => (&counters.fixed, &counters.plan_ns),
        Kind::Batch => (&counters.batched, &counters.plan_ns),
        Kind::Check => (&counters.checks, &counters.check_ns),
    };
    calls.fetch_add(1, Relaxed);
    time.fetch_add(ns, Relaxed);
    result
}

fn report(mut previous: Local<Option<Instant>>) {
    let now = Instant::now();
    let since = now.duration_since(*previous.get_or_insert(now));
    if since < PERIOD {
        return;
    }
    *previous = Some(now);
    let Some(counters) = get() else { return };
    // Character planning joins the compute workers before this schedule.
    let fixed = counters.fixed.swap(0, Relaxed);
    let batched = counters.batched.swap(0, Relaxed);
    let checks = counters.checks.swap(0, Relaxed);
    let plan_ns = counters.plan_ns.swap(0, Relaxed);
    let check_ns = counters.check_ns.swap(0, Relaxed);
    info!("npc-sweeps: secs={:.6} total={} batched={batched} plan_ns={plan_ns} checks={checks} check_ns={check_ns}",
        since.as_secs_f64(), fixed + batched);
}
