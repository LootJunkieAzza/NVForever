//! The live kernel held against nvf-rtgi on scenes made in code (#3009), on a GPU with ray queries; no game data.
//!
//!     cargo run --release -p nvf-rtgi-live --example rtgi-live-check -- [--entry | --texture | --sky | --physical] [--soak [N]] [--self-test-stress [N]] [--validation] [--adapter <part of a name>]
//!
//! Each fixture's rays are held against the CPU's (`nvf_rtgi::bounces`) one by one: what they meet, the light they
//! bring and their lamps and shadow rays. Each point's hits, backs, lamps and shadow rays from the solve are held
//! against the sums of those answers, its reach (hits and backs) against `nvf_rtgi::classified`, and the triangle
//! test against `nvf_rtgi::meet`, all bit for bit but the light (within 5e-4). A difference that is known is
//! reported as KNOWN with its reason and decides nothing. Exit 0 when all the rest pass, 1 on a FAIL or an error,
//! 2 when no Vulkan adapter has ray queries. `--validation` turns the Vulkan validation layer on; any error it or
//! wgpu reports is a FAIL, and so is a layer that is not installed. `--entry` checks a room's entry, `--texture` the
//! live updates' writes into the volume's texture after one (texture.rs), `--sky` the exterior window's sky moments
//! and sampled emitters (sky.rs, sampled_emission.rs), `--physical` the physical source's light against its closed
//! form and the CPU's (physical.rs). The default run also holds the kernels' self-test (#8761) on this device
//! (self_test.rs). `--self-test-stress [N]` runs the Moments test alongside room builds and Reach submissions.

mod corpus;
mod emission;
mod entry;
mod fixtures;
mod gpu;
mod physical;
mod sampled_emission;
mod self_test;
mod sky;
mod texture;
mod validation;

use std::process::ExitCode;

fn main() -> ExitCode {
    validation::listen();
    let (mut validate, mut entry, mut texture, mut sky, mut physical, mut soak, mut name) = (false, false, false, false, false, None, String::new());
    let mut self_test_stress = None;
    let mut args = std::env::args().skip(1).peekable();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--validation" => validate = true,
            "--entry" => entry = true,
            "--texture" => texture = true,
            "--sky" => sky = true,
            "--physical" => physical = true,
            "--soak" => {
                let visits = args.next_if(|v| !v.starts_with("--"));
                let Ok(n @ 1..) = visits.as_deref().unwrap_or("100").parse::<usize>() else {
                    eprintln!("--soak needs a positive visit count");
                    return ExitCode::FAILURE;
                };
                entry = true;
                soak = Some(n);
            }
            "--self-test-stress" => {
                let rounds = args.next_if(|v| !v.starts_with("--"));
                let Ok(rounds @ 1..=1000) = rounds.as_deref().unwrap_or("200").parse::<usize>() else {
                    eprintln!("--self-test-stress needs a round count from 1 to 1000");
                    return ExitCode::FAILURE;
                };
                self_test_stress = Some(rounds);
            }
            "--adapter" if args.peek().is_some_and(|v| !v.starts_with("--")) => name = args.next().unwrap(),
            _ => {
                eprintln!("rtgi-live-check [--entry | --texture | --sky | --physical] [--soak [N]] [--self-test-stress [N]] [--validation] [--adapter <part of a name>]");
                return ExitCode::FAILURE;
            }
        }
    }
    let gpu = match gpu::Gpu::open(&name, validate, &gpu::FIXTURE_TARGETS) {
        Ok(gpu) => gpu,
        Err(gpu::Refused::Unsupported(why)) => {
            println!("{why}");
            return ExitCode::from(2);
        }
        Err(gpu::Refused::Failed(why)) => {
            println!("FAIL: {why}");
            return ExitCode::FAILURE;
        }
    };
    println!("{}", gpu.describe());
    let check = if let Some(rounds) = self_test_stress {
        self_test::stress(&gpu, rounds)
    } else if physical {
        physical::run(&gpu)
    } else if sky {
        sky::run(&gpu)
    } else if texture {
        texture::run(&gpu)
    } else if entry {
        std::thread::scope(|s| s.spawn(|| entry::run(&gpu, soak)).join()).unwrap_or_else(|_| Err("entry thread panicked".into()))
    } else {
        fixtures::run(&gpu)
            .and_then(|existing| emission::run(&gpu).map(|emitters| existing && emitters))
            .and_then(|existing| self_test::run(&gpu).map(|tested| existing && tested))
    };
    let passed = check.unwrap_or_else(|e| {
        println!("FAIL: {e}");
        false
    });
    let sound = gpu.sound().map_err(|e| println!("FAIL: {e}")).is_ok();
    drop(gpu);
    let quiet = validation::quiet(validate);
    let all = passed && sound && quiet;
    println!("check: {}", if all { "PASS" } else { "FAIL" });
    if all {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
