//! NVForever places (#5771, engine/vendor/README.md "NVForever places"): Bevy's fragment
//! entries with the placed view's mask, and `apply_pbr_lighting` with each place's lights,
//! ambient light and fog, composed through Bevy's shader cache with `NVF_PLACES` on and off
//! and validated by Naga, on every production patch chain of `pbr_functions` (the
//! display-value sum, the ambient occlusion's hook, the reflection gate, physical PBR, the
//! subsurface scattering hook: each panics here if a vendored anchor of it moved). Without
//! the def nothing of the places is compiled in. No render device is created.

mod support;
use support::{Compiled, Compiler};

fn has_fn(compiled: &Compiled, needle: &str) -> bool {
    compiled
        .module
        .functions
        .iter()
        .any(|(_, f)| f.name.as_deref().is_some_and(|n| n.contains(needle)))
}

fn fragment_entry(compiled: &Compiled) -> Option<&naga::EntryPoint> {
    compiled
        .module
        .entry_points
        .iter()
        .find(|e| e.stage == naga::ShaderStage::Fragment)
}

/// `defs` with `NVF_PLACES` added when `on`.
fn with_places(defs: &[&'static str], on: bool) -> Vec<&'static str> {
    let mut defs = defs.to_vec();
    if on {
        defs.push("NVF_PLACES");
    }
    defs
}

#[test]
fn bevy_fragment_entries_mask_only_with_the_def() {
    let mut compiler = Compiler::new(&[]);
    let normal = ["NORMAL_PREPASS", "NORMAL_PREPASS_OR_DEFERRED_PREPASS"];
    let motion = ["MOTION_VECTOR_PREPASS", "MOTION_VECTOR_PREPASS_OR_DEFERRED_PREPASS"];
    let pbr_prepass_targets = [&["PREPASS_PIPELINE", "PREPASS_FRAGMENT"][..], &normal, &motion].concat();
    let prepass_targets = [&["PREPASS_FRAGMENT"][..], &normal, &motion].concat();
    for (shader, defs) in [
        // The main pass: StandardMaterial and the extensions that keep its fragment.
        ("bevy_pbr/render/pbr.wesl", &[][..]),
        ("bevy_pbr/render/pbr.wesl", &["MAY_DISCARD", "VISIBILITY_RANGE_DITHER"][..]),
        // A forward decal masks at the surface it lies on.
        ("bevy_pbr/render/pbr.wesl", &["FORWARD_DECAL", "DEPTH_PREPASS"][..]),
        // StandardMaterial's prepass: the no-target form a depth-only prepass gets under the
        // def (its alpha test kept), and the form with targets.
        ("bevy_pbr/render/pbr_prepass.wesl", &["PREPASS_PIPELINE"][..]),
        ("bevy_pbr/render/pbr_prepass.wesl", &["PREPASS_PIPELINE", "MAY_DISCARD"][..]),
        ("bevy_pbr/render/pbr_prepass.wesl", &pbr_prepass_targets[..]),
        // Bevy's own prepass shader, with targets.
        ("bevy_pbr/prepass/prepass.wesl", &prepass_targets[..]),
    ] {
        for on in [false, true] {
            let compiled = compiler.compile(shader, &with_places(defs, on));
            let case = format!("{shader} {defs:?}, places {on}");
            assert!(fragment_entry(&compiled).is_some(), "{case}: a fragment entry");
            assert_eq!(has_fn(&compiled, "nvf_drawn"), on, "{case}: the mask");
        }
    }
}

#[test]
fn a_depth_only_prepass_gets_a_mask_only_fragment_with_the_def() {
    let mut compiler = Compiler::new(&[]);
    // Without the def Bevy's depth-only prepass has no fragment stage (prepass/mod.rs
    // `fragment_required`), so its shader need not have one.
    let plain = compiler.compile("bevy_pbr/prepass/prepass.wesl", &[]);
    assert!(fragment_entry(&plain).is_none());
    let masked = compiler.compile("bevy_pbr/prepass/prepass.wesl", &["NVF_PLACES"]);
    let entry = fragment_entry(&masked).expect("the mask-only fragment");
    assert!(entry.function.result.is_none(), "no targets: it writes nothing");
    assert!(has_fn(&masked, "nvf_drawn"));
}

#[test]
fn lights_ambient_and_fog_take_the_fragments_place_only_with_the_def() {
    for (what, mut compiler) in [
        ("display-value sum", Compiler::new(&[])),
        ("ambient occlusion hook", Compiler::with_ambient_occlusion_hook()),
        ("reflection gate", Compiler::with_reflection_gate()),
        ("physical PBR", Compiler::with_physical_pbr()),
        ("physical PBR and gate", Compiler::with_physical_pbr_and_gate()),
        ("subsurface scattering", Compiler::with_sss(false)),
        ("physical subsurface scattering", Compiler::with_sss(true)),
    ] {
        for fog in [false, true] {
            for on in [false, true] {
                let defs: &[&'static str] = if fog { &["DISTANCE_FOG"] } else { &[] };
                let compiled = compiler.compile("bevy_pbr/render/pbr.wesl", &with_places(defs, on));
                let case = format!("{what}, fog {fog}, places {on}");
                assert_eq!(has_fn(&compiled, "nvf_lit_through"), on, "{case}: the lights");
                assert_eq!(has_fn(&compiled, "nvf_lighting_place"), on, "{case}: the lighting place of what has none of its own");
                assert_eq!(has_fn(&compiled, "nvf_ambient_of"), on, "{case}: the ambient light");
                assert_eq!(has_fn(&compiled, "nvf_fog_of"), on && fog, "{case}: the fog");
            }
        }
    }
}
