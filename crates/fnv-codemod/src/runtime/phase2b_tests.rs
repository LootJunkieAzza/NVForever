//! Code-mod API 0.2 Phase 2B 2-way parity tests (`Rust == Luau`):
//! `physics-movement`, `input-camera`, `animations`, `spatial-query`, `events-v02`,
//! permission denials, validation upper bounds, clear-then-re-set order,
//! rollback on trap, `in_shutdown` guard, finished-handle reclamation, and full retirement.
use super::{gameplay_tests::WorldFixture, tests::host, *};
use crate::modifiers::{InstanceGeneration, OwnerScope, SessionEpoch, TierKind};
use crate::phase2b::{
    EventV02, GroundInfo, LedgeHit, Phase2bAction, Phase2bCommand, RayHit, RecordingPhase2bHost,
    SweepHit,
};
use fnv_game::functions::Ctx;
use fnv_sim::FormId;
use std::fs;
use std::path::Path;
use std::sync::Arc;

const P2B_WASM: &[u8] = include_bytes!("../../tests/fixtures/rust-sdk-v02-p2b/p2b_fixture.wasm");
const P2B_LUAU: &str = include_str!("../../tests/fixtures/rust-sdk-v02-p2b/p2b.luau");
const ID: &str = "p2b-parity";

#[derive(Clone, Copy, Debug)]
enum Guest {
    Rust,
    Luau,
}

fn p2b_package(dir: &Path, guest: Guest, permissions: &str) -> Package {
    let runtime = match guest {
        Guest::Rust => {
            fs::write(dir.join("mod.wasm"), P2B_WASM).unwrap();
            "component = \"mod.wasm\"".to_owned()
        }
        Guest::Luau => {
            fs::write(dir.join("main.luau"), P2B_LUAU).unwrap();
            "runtime = \"luau\"\nscripts = [\"main.luau\"]".to_owned()
        }
    };
    fs::write(
        dir.join("codemod.toml"),
        format!(
            r#"id = "{ID}"
name = "Phase 2B parity"
version = "1.0.0"
api = "0.2"
{runtime}
authors = ["Test"]
license = "MIT"
description = "Phase 2B 2-way parity fixture"
permissions = [{permissions}]
function-prefix = "P2b_"
"#
        ),
    )
    .unwrap();
    Package::open(dir).unwrap()
}

fn ctx() -> Ctx {
    Ctx {
        unit: "p2b parity".into(),
        opcode: 0,
        on: Some(FormId(0x14)),
        self_ref: None,
        action_ref: None,
        quest: None,
        inst: None,
        in_condition: false,
    }
}

fn full_permissions() -> &'static str {
    "\"script.functions\", \"save\", \"game.read\", \"events\", \"physics.write\", \"input.bind\", \"anim.play\""
}

fn seed_recording_host() -> Arc<RecordingPhase2bHost> {
    let p2b = Arc::new(RecordingPhase2bHost::default());
    p2b.set_velocity_fixture([10.0, 20.0, 30.0]);
    p2b.set_sweep_hit(Some(SweepHit {
        point: [0.0, 120.0, 64.0],
        normal: [0.0, -1.0, 0.0],
        distance: 120.0,
        hit_ref: Some(0x999),
        material: Some("Stone".into()),
    }));
    p2b.set_ledge_hit(Some(LedgeHit {
        target_point: [0.0, 48.0, 96.0],
        surface_normal: [0.0, 0.0, 1.0],
        ledge_height: 96.0,
    }));
    p2b.set_ground_info(GroundInfo {
        grounded: true,
        slope_angle_deg: 5.0,
        ground_distance: 0.0,
        surface_material: Some("Dirt".into()),
        wall_contact_normal: None,
    });
    p2b.set_radial_count(3);
    p2b.set_input_flags(true, true, false);
    p2b.set_axes(0.0, 0.5, 0.0, 0.0);
    p2b.set_actors_in_radius(vec![0x14, 0x100]);
    p2b.set_refs_in_radius(vec![0x200]);
    p2b.set_navmesh_path(vec![[0.0, 0.0, 0.0], [50.0, 0.0, 0.0], [100.0, 0.0, 0.0]]);
    p2b.set_terrain_height(Some(42.0));
    p2b.set_biome(Some("Goodsprings".into()));
    p2b.set_ray_hit(Some(RayHit {
        point: [0.0, 300.0, 300.0],
        normal: [0.0, -1.0, 0.0],
        distance: 360.0,
        hit_ref: Some(0x777),
        material: Some("Wood".into()),
    }));
    p2b
}

fn run_scenario(guest: Guest) -> (Vec<String>, Vec<Phase2bAction>, Vec<u8>, Vec<u8>) {
    let dir = tempfile::tempdir().unwrap();
    let package = p2b_package(dir.path(), guest, full_permissions());
    let world = WorldFixture::combat();
    let mut game = world.game();

    let p2b = seed_recording_host();
    let mut h = host();
    h.set_phase2b_host(Arc::clone(&p2b) as Arc<dyn crate::phase2b::Phase2bHost>)
        .unwrap();
    h.load_package_in_game(&package, dir.path(), None, &mut game)
        .unwrap_or_else(|e| panic!("{guest:?} load failed: {e:#}"));

    let mut out = Vec::new();
    for func in ["P2b_RunAll", "P2b_BadInputs"] {
        let val = h
            .call_function(&mut game, func, &ctx(), Vec::new())
            .unwrap_or_else(|e| panic!("{guest:?} {func}: {e:#}"));
        let XVal::Str(text) = val else {
            panic!("{guest:?} {func}: expected string, got {val:?}");
        };
        out.push(text);
    }

    // Deliver a Phase 2B `events-v02` Jump event and verify guest receives it!
    p2b.push_event(EventV02::Jump {
        actor: 0x14,
        feet: [1.0, 2.0, 77.0],
    });
    h.drain_phase2b_events(Some(&mut game));
    let ev_val = h.snapshot()[ID].storage["event_v02"].clone();

    // Test ClearAndReset chronological order + handle releases
    let val = h
        .call_function(&mut game, "P2b_ClearAndReset", &ctx(), Vec::new())
        .unwrap();
    let XVal::Str(text) = val else {
        panic!("{guest:?} clear");
    };
    out.push(text);

    // Hot-reload retirement
    h.reload_in_game(&package, &mut game).unwrap();

    // Generation 2: populate and trap mid-call to verify rollback
    let val = h
        .call_function(&mut game, "P2b_RunAll", &ctx(), Vec::new())
        .unwrap();
    let XVal::Str(text) = val else {
        panic!("{guest:?} trap seed");
    };
    out.push(text);
    let trapped = h.call_function(&mut game, "P2b_TrapAfterAlloc", &ctx(), Vec::new());
    assert!(trapped.is_err(), "{guest:?} expected trap");
    assert!(!h.gameplay_active(ID));
    out.push("trap:true".into());

    // Reload generation 3, allocate, then unload explicitly (on_shutdown guard + retirement)
    h.reload_in_game(&package, &mut game).unwrap();
    let _ = h
        .call_function(&mut game, "P2b_RunAll", &ctx(), Vec::new())
        .unwrap();
    assert!(h.unload_in_game(ID, &mut game).unwrap());
    assert!(!h.gameplay_active(ID));
    assert!(h.with_scope(|s| s.handles().is_empty() && s.layers().is_empty()));

    let shutdown_guard = h.snapshot()[ID].storage["shutdown_guard"].clone();
    let actions = p2b.take_actions();
    (out, actions, ev_val, shutdown_guard)
}

#[test]
fn phase2b_two_way_rust_luau_parity() {
    let (rust_out, rust_actions, rust_ev, rust_guard) = run_scenario(Guest::Rust);
    let (luau_out, luau_actions, luau_ev, luau_guard) = run_scenario(Guest::Luau);

    assert_eq!(rust_out, luau_out, "Rust vs Luau outputs diverged");
    assert_eq!(rust_actions, luau_actions, "Rust vs Luau actions diverged");
    assert_eq!(rust_ev, b"jump:20:77");
    assert_eq!(rust_ev, luau_ev);
    assert_eq!(rust_guard, b"err:wrong-stage");
    assert_eq!(rust_guard, luau_guard);

    // Verify all 7 bad-input probes returned invalid-arg
    assert_eq!(
        rust_out[1],
        "err:invalid-arg|err:invalid-arg|err:invalid-arg|err:invalid-arg|err:invalid-arg|err:invalid-arg|err:invalid-arg"
    );

    // Verify TrapAfterAlloc rolled back: trap-cam NEVER appeared in committed actions!
    assert!(
        !rust_actions.iter().any(|a| matches!(
            a,
            Phase2bAction::Command(Phase2bCommand::SetCameraLayer { spec, .. })
                if spec.name.as_str() == "trap-cam"
        )),
        "rolled-back trap-cam must never be committed"
    );

    // Verify ClearCameraLayer("swing") immediately precedes SetCameraLayer("swing", fov_offset=6.0)
    let clear_pos = rust_actions
        .iter()
        .position(|a| {
            matches!(
                a,
                Phase2bAction::Command(Phase2bCommand::ClearCameraLayer { name, .. })
                    if name.as_str() == "swing"
            )
        })
        .expect("ClearCameraLayer('swing') recorded");
    assert!(
        matches!(
            &rust_actions[clear_pos + 1],
            Phase2bAction::Command(Phase2bCommand::SetCameraLayer { spec, patch, .. })
                if spec.name.as_str() == "swing" && patch.fov_offset == Some(6.0)
        ),
        "ClearCameraLayer must precede SetCameraLayer in exact chronological order"
    );

    // Verify ReleaseGrab precedes its HandlesReleased so throw_impulse is never dropped.
    let (rel_pos, rel_tok) = rust_actions
        .iter()
        .enumerate()
        .find_map(|(i, a)| match a {
            Phase2bAction::Command(Phase2bCommand::ReleaseGrab {
                token,
                throw_impulse: Some(imp),
                ..
            }) if (imp[1] - 300.0).abs() < 1e-4 && (imp[2] - 100.0).abs() < 1e-4 => Some((i, *token)),
            _ => None,
        })
        .expect("ReleaseGrab with throw_impulse recorded");
    assert!(
        matches!(
            &rust_actions[rel_pos + 1],
            Phase2bAction::Scope(crate::ScopeEvent::HandlesReleased { released, .. })
                if released.iter().any(|(t, _)| *t == rel_tok)
        ),
        "ReleaseGrab must immediately precede its HandlesReleased event"
    );

    // Verify StopAnim precedes its HandlesReleased so blend_out > 0 is never dropped.
    let (stop_pos, stop_tok) = rust_actions
        .iter()
        .enumerate()
        .find_map(|(i, a)| match a {
            Phase2bAction::Command(Phase2bCommand::StopAnim {
                token, blend_out, ..
            }) if (*blend_out - 0.25).abs() < 1e-4 => Some((i, *token)),
            _ => None,
        })
        .expect("StopAnim with blend_out recorded");
    assert!(
        matches!(
            &rust_actions[stop_pos + 1],
            Phase2bAction::Scope(crate::ScopeEvent::HandlesReleased { released, .. })
                if released.iter().any(|(t, _)| *t == stop_tok)
        ),
        "StopAnim must immediately precede its HandlesReleased event"
    );
}

#[test]
fn phase2b_permission_denials_in_luau() {
    let dir = tempfile::tempdir().unwrap();
    let package = p2b_package(dir.path(), Guest::Luau, "\"script.functions\", \"save\"");
    let world = WorldFixture::combat();
    let mut game = world.game();
    let mut h = host();
    h.load_package_in_game(&package, dir.path(), None, &mut game)
        .unwrap();
    for which in ["physics", "input", "anim", "spatial", "events"] {
        let val = h
            .call_function(&mut game, "P2b_ProbePerm", &ctx(), vec![XVal::Str(which.into())])
            .unwrap();
        assert_eq!(
            val,
            XVal::Str("err:denied".into()),
            "Luau expected denied for {which}"
        );
    }
}

#[test]
fn phase2b_finished_handle_reclamation_frees_quota() {
    let dir = tempfile::tempdir().unwrap();
    let package = p2b_package(dir.path(), Guest::Luau, full_permissions());
    let world = WorldFixture::combat();
    let mut game = world.game();
    let p2b = seed_recording_host();
    let mut h = host();
    h.set_phase2b_host(Arc::clone(&p2b) as Arc<dyn crate::phase2b::Phase2bHost>)
        .unwrap();
    h.load_package_in_game(&package, dir.path(), None, &mut game)
        .unwrap();
    let _ = h
        .call_function(&mut game, "P2b_RunAll", &ctx(), Vec::new())
        .unwrap();

    let before = h.with_scope(|s| s.handles().len());
    assert!(before >= 5, "expected minted Phase 2B handles, got {before}");

    // Extract one minted handle token and report it finished from the engine adapter.
    let (owner, token) = p2b
        .commands()
        .into_iter()
        .find_map(|c| match c {
            Phase2bCommand::PlayAnim { owner, token, .. } => Some((owner, token)),
            _ => None,
        })
        .expect("PlayAnim command");
    assert_eq!(
        owner,
        OwnerScope::new(
            SessionEpoch::FIRST,
            ID,
            InstanceGeneration(1),
            TierKind::Gameplay
        )
    );
    p2b.push_finished_handle(owner, token);
    let reclaimed = h.drain_finished_phase2a_handles();
    assert_eq!(reclaimed, 1);
    assert_eq!(h.with_scope(|s| s.handles().len()), before - 1);
}

/// `third-person-camera` (API 0.4, #9752): the state as the engine gives it, the spot as a
/// command, bad spots refused, and each function behind its own permission.
#[test]
fn third_person_camera_reads_the_view_and_sets_a_spot() {
    use crate::phase2b::{CameraOrbit, CameraSpot, CameraState};
    let run = |permissions: &str| {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("codemod.toml"),
            format!(
                r#"id = "camera-spot"
name = "Camera spot"
version = "1.0.0"
api = "0.4"
runtime = "luau"
scripts = ["main.luau"]
authors = ["Test"]
license = "MIT"
description = "third-person-camera fixture"
permissions = ["script.functions", {permissions}]
function-prefix = "Cam_"
"#
            ),
        )
        .unwrap();
        fs::write(
            dir.path().join("main.luau"),
            r#"
local cam = nvf.third_person_camera
local ids = {}
function on_init()
    for _, name in { "State", "Set", "Bad", "Clear", "Orbit", "BadOrbit", "Stop" } do
        ids[script.register_function("Cam_" .. name, {}, "text")] = name
    end
end
local function said(ok, err) return if ok then "ok" else err.code end
function on_call(id)
    local name = ids[id]
    if name == "State" then
        local s, err = cam.state()
        if err then return err.code end
        if s == nil then return "none" end
        return `{s.third_person} {s.aiming} {s.weapon_out} {s.wheel_distance} {s.orbit_yaw} {s.orbiting}`
    elseif name == "Set" then
        return said(cam.set_spot({ right = 35, up = 5, max_distance = 70 }))
    elseif name == "Bad" then
        return said(cam.set_spot({ right = 1000, up = 5 })) .. " " .. said(cam.set_spot({ right = 0, up = 0, max_distance = 0 }))
    elseif name == "Orbit" then
        return said(cam.start_orbit({ turn_across = 5, turn_up_down = 3, max_distance = 300 }))
    elseif name == "BadOrbit" then
        return said(cam.start_orbit({ turn_across = 0, turn_up_down = 3 }))
    elseif name == "Stop" then
        return said(cam.stop_orbit())
    end
    return said(cam.set_spot(nil))
end
"#,
        )
        .unwrap();
        let world = WorldFixture::combat();
        let mut game = world.game();
        let p2b = Arc::new(RecordingPhase2bHost::default());
        let mut h = host();
        h.set_phase2b_host(Arc::clone(&p2b) as Arc<dyn crate::phase2b::Phase2bHost>).unwrap();
        h.load_package_in_game(&Package::open(dir.path()).unwrap(), dir.path(), None, &mut game).unwrap();
        let mut ask = |name: &str| match h.call_function(&mut game, name, &ctx(), Vec::new()).unwrap() {
            XVal::Str(s) => s.to_string(),
            other => panic!("{name}: {other:?}"),
        };
        let mut said = vec![ask("Cam_State")];
        p2b.set_camera_state(Some(CameraState { third_person: true, aiming: true, weapon_out: true, wheel_distance: 170.0, orbit_yaw: 0.5, orbiting: true }));
        said.extend(["Cam_State", "Cam_Set", "Cam_Bad", "Cam_Clear", "Cam_Orbit", "Cam_BadOrbit", "Cam_Stop"].map(&mut ask));
        let spots: Vec<_> = p2b
            .commands()
            .into_iter()
            .filter_map(|c| match c {
                Phase2bCommand::SetCameraSpot { owner, spot } => Some((owner.mod_id.to_string(), spot)),
                _ => None,
            })
            .collect();
        let orbits = p2b
            .commands()
            .into_iter()
            .filter_map(|c| match c {
                Phase2bCommand::SetCameraOrbit { orbit, .. } => Some(orbit),
                _ => None,
            })
            .collect::<Vec<_>>();
        (said, spots, orbits)
    };
    let (said, spots, orbits) = run("\"game.read\", \"input.bind\"");
    assert_eq!(
        said,
        [
            "none",
            "true true true 170 0.5 true",
            "ok",
            "invalid-arg invalid-arg",
            "ok",
            "ok",
            "invalid-arg",
            "ok"
        ]
    );
    assert_eq!(orbits, [Some(CameraOrbit { turn: [5.0, 3.0], max_distance: Some(300.0) }), None]);
    let id = "camera-spot".to_owned();
    assert_eq!(spots, [(id.clone(), Some(CameraSpot { right: 35.0, up: 5.0, max_distance: Some(70.0) })), (id, None)]);

    let (said, spots, orbits) = run("\"game.read\"");
    assert_eq!(
        (said[1].as_str(), said[2].as_str(), said[5].as_str()),
        ("true true true 170 0.5 true", "denied", "denied")
    );
    assert!(spots.is_empty() && orbits.is_empty());
    let (said, spots, orbits) = run("\"input.bind\"");
    assert_eq!(
        (said[1].as_str(), said[2].as_str(), spots.len(), orbits.len()),
        ("denied", "ok", 2, 2)
    );
}

/// `third-person-body` (API 0.4, #9744): the body's movement as the engine gives it, the
/// offset as a command within its bounds, and each function behind its own permission.
#[test]
fn third_person_body_reads_the_movement_and_sets_an_offset() {
    use crate::phase2b::{BodyOffset, BodyState, MAX_BODY_ANGLE, MAX_BODY_SHIFT};
    let run = |permissions: &str| {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("codemod.toml"),
            format!(
                r#"id = "body-offset"
name = "Body offset"
version = "1.0.0"
api = "0.4"
runtime = "luau"
scripts = ["main.luau"]
authors = ["Test"]
license = "MIT"
description = "third-person-body fixture"
permissions = ["script.functions", {permissions}]
function-prefix = "Body_"
"#
            ),
        )
        .unwrap();
        fs::write(
            dir.path().join("main.luau"),
            r#"
local body = nvf.third_person_body
local ids = {}
function on_init()
    for _, name in { "State", "Set", "Far", "Bad", "Clear" } do
        ids[script.register_function("Body_" .. name, {}, "text")] = name
    end
end
local function said(ok, err) return if ok then "ok" else err.code end
function on_call(id)
    local name = ids[id]
    if name == "State" then
        local s, err = body.state()
        if err then return err.code end
        if s == nil then return "none" end
        return `{s.ready} {s.speed_ahead} {s.footsteps} {s.interior}`
    elseif name == "Set" then
        return said(body.set_offset({ lean_ahead = 0.25, camera_up = -8 }))
    elseif name == "Far" then
        return said(body.set_offset({ turn = -9, shift_ahead = 1000 }))
    elseif name == "Bad" then
        return if pcall(body.set_offset, { turn = 0 / 0 }) then "ok" else "refused"
    end
    return said(body.set_offset(nil))
end
"#,
        )
        .unwrap();
        let world = WorldFixture::combat();
        let mut game = world.game();
        let p2b = Arc::new(RecordingPhase2bHost::default());
        let mut h = host();
        h.set_phase2b_host(Arc::clone(&p2b) as Arc<dyn crate::phase2b::Phase2bHost>).unwrap();
        h.load_package_in_game(&Package::open(dir.path()).unwrap(), dir.path(), None, &mut game)
            .unwrap();
        let mut ask =
            |name: &str| match h.call_function(&mut game, name, &ctx(), Vec::new()).unwrap() {
                XVal::Str(s) => s.to_string(),
                other => panic!("{name}: {other:?}"),
            };
        let mut said = vec![ask("Body_State")];
        p2b.set_body_state(Some(BodyState {
            ready: true,
            speed_ahead: 344.0,
            footsteps: 3,
            ..Default::default()
        }));
        said.extend(
            ["Body_State", "Body_Set", "Body_Far", "Body_Bad", "Body_Clear"].map(&mut ask),
        );
        let offsets: Vec<_> = p2b
            .commands()
            .into_iter()
            .filter_map(|c| match c {
                Phase2bCommand::SetBodyOffset { offset, .. } => Some(offset),
                _ => None,
            })
            .collect();
        (said, offsets)
    };
    let (said, offsets) = run("\"game.read\", \"input.bind\"");
    assert_eq!(said, ["none", "true 344 3 false", "ok", "ok", "refused", "ok"]);
    assert_eq!(
        offsets,
        [
            Some(BodyOffset { lean_ahead: 0.25, camera_up: -8.0, ..Default::default() }),
            Some(BodyOffset {
                turn: -MAX_BODY_ANGLE,
                shift_ahead: MAX_BODY_SHIFT,
                ..Default::default()
            }),
            None
        ]
    );
    let (said, offsets) = run("\"game.read\"");
    assert_eq!((said[1].as_str(), said[2].as_str()), ("true 344 3 false", "denied"));
    assert!(offsets.is_empty());
    let (said, offsets) = run("\"input.bind\"");
    assert_eq!((said[1].as_str(), said[2].as_str(), offsets.len()), ("denied", "ok", 3));
}

/// `player-gait` (API 0.4, #9744): the keys as the engine gives them, the sprint and the
/// ground's weight as commands within their bounds, each behind its own permission.
#[test]
fn player_gait_reads_the_keys_and_sets_a_sprint() {
    use crate::phase2b::{GaitSprint, GaitState, SprintHeartbeat};
    let run = |permissions: &str| {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("codemod.toml"),
            format!(
                r#"id = "gait"
name = "Gait"
version = "1.0.0"
api = "0.4"
runtime = "luau"
scripts = ["main.luau"]
authors = ["Test"]
license = "MIT"
description = "player-gait fixture"
permissions = ["script.functions", {permissions}]
function-prefix = "Gait_"
"#
            ),
        )
        .unwrap();
        fs::write(
            dir.path().join("main.luau"),
            r#"
local gait = nvf.player_gait
local ids = {}
function on_init()
    for _, name in { "State", "Sprint", "Far", "Bad", "Beat", "Clear", "Weight", "Light" } do
        ids[script.register_function("Gait_" .. name, {}, "text")] = name
    end
end
local function said(ok, err) return if ok then "ok" else err.code end
function on_call(id)
    local name = ids[id]
    if name == "State" then
        local s, err = gait.state()
        if err then return err.code end
        return if s == nil then "none" else `{s.ahead} {s.sneaking} {s.action_points}`
    elseif name == "Sprint" then
        return said(gait.set_sprint({ share = 0.5, speed = 1.5, heartbeat = "slow" }))
    elseif name == "Far" then
        return said(gait.set_sprint({ share = 9, speed = 50, winded = -1 }))
    elseif name == "Bad" then
        return if pcall(gait.set_sprint, { share = 0 / 0 }) then "ok" else "refused"
    elseif name == "Beat" then
        return if pcall(gait.set_sprint, { heartbeat = "loud" }) then "ok" else "refused"
    elseif name == "Weight" then
        return said(gait.set_ground_weight(0.5))
    elseif name == "Light" then
        return said(gait.set_ground_weight(0))
    end
    return said(gait.set_sprint(nil))
end
"#,
        )
        .unwrap();
        let world = WorldFixture::combat();
        let mut game = world.game();
        let p2b = Arc::new(RecordingPhase2bHost::default());
        let mut h = host();
        h.set_phase2b_host(Arc::clone(&p2b) as Arc<dyn crate::phase2b::Phase2bHost>).unwrap();
        h.load_package_in_game(&Package::open(dir.path()).unwrap(), dir.path(), None, &mut game)
            .unwrap();
        let mut ask =
            |name: &str| match h.call_function(&mut game, name, &ctx(), Vec::new()).unwrap() {
                XVal::Str(s) => s.to_string(),
                other => panic!("{name}: {other:?}"),
            };
        let mut said = vec![ask("Gait_State")];
        p2b.set_gait_state(Some(GaitState {
            ahead: 1.0,
            sneaking: true,
            action_points: 42.0,
            ..Default::default()
        }));
        for name in ["State", "Sprint", "Far", "Bad", "Beat", "Clear", "Weight", "Light"] {
            said.push(ask(&format!("Gait_{name}")));
        }
        let mut sprints = Vec::new();
        let mut weights = Vec::new();
        for c in p2b.commands() {
            match c {
                Phase2bCommand::SetGaitSprint { sprint, .. } => sprints.push(sprint),
                Phase2bCommand::SetGroundWeight { weight, .. } => weights.push(weight),
                _ => {}
            }
        }
        (said, sprints, weights)
    };
    let (said, sprints, weights) = run("\"game.read\", \"physics.write\"");
    assert_eq!(
        said,
        ["none", "1 true 42", "ok", "ok", "refused", "refused", "ok", "ok", "ok"]
    );
    assert_eq!(
        sprints,
        [
            Some(GaitSprint {
                share: 0.5,
                speed: 1.5,
                heartbeat: SprintHeartbeat::Slow,
                ..Default::default()
            }),
            Some(GaitSprint { share: 1.0, speed: 3.0, ..Default::default() }),
            None
        ]
    );
    assert_eq!(weights, [Some(0.5), Some(0.25)]);
    let (said, sprints, weights) = run("\"game.read\"");
    assert_eq!((said[1].as_str(), said[2].as_str(), said[7].as_str()), ("1 true 42", "denied", "denied"));
    assert!(sprints.is_empty() && weights.is_empty());
    let (said, sprints, _) = run("\"physics.write\"");
    assert_eq!((said[1].as_str(), said[2].as_str(), sprints.len()), ("denied", "ok", 3));
}

/// `first-person-feel` (API 0.4, #9797): the weapon in hand as the engine gives it, and the
/// three orders within their bounds, each behind its own permission.
#[test]
fn first_person_feel_reads_the_weapon_and_sets_its_pace() {
    use crate::phase2b::{WeaponFeel, WeaponPace};
    let run = |permissions: &str| {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("codemod.toml"),
            format!(
                r#"id = "feel"
name = "Feel"
version = "1.0.0"
api = "0.4"
runtime = "luau"
scripts = ["main.luau"]
authors = ["Test"]
license = "MIT"
description = "first-person-feel fixture"
permissions = ["script.functions", {permissions}]
function-prefix = "Feel_"
"#
            ),
        )
        .unwrap();
        fs::write(
            dir.path().join("main.luau"),
            r#"
local feel = nvf.first_person_feel
local ids = {}
function on_init()
    for _, name in { "State", "Pace", "Far", "Bad", "Short", "Clear", "Motion", "Smooth" } do
        ids[script.register_function("Feel_" .. name, {}, "text")] = name
    end
end
local function said(ok, err) return if ok then "ok" else err.code end
function on_call(id)
    local name = ids[id]
    if name == "State" then
        local s, err = feel.state()
        if err then return err.code end
        return if s == nil then "none" else `{s.weapon_weight} {s.agility} {s.strength}`
    elseif name == "Pace" then
        return said(feel.set_weapon_pace({ draw = 0.5, aim_up = 0.75, aim_down = 0.5, hands = 1.5 }))
    elseif name == "Far" then
        return said(feel.set_weapon_pace({ draw = 0, aim_up = 99, aim_down = -1 }))
    elseif name == "Bad" then
        return if pcall(feel.set_weapon_pace, { draw = 0 / 0, aim_up = 1, aim_down = 1 }) then "ok" else "refused"
    elseif name == "Short" then
        return if pcall(feel.set_weapon_pace, { draw = 1 }) then "ok" else "refused"
    elseif name == "Motion" then
        return said(feel.set_camera_motion(true))
    elseif name == "Smooth" then
        return said(feel.set_clip_smoothing(false))
    end
    return said(feel.set_weapon_pace(nil))
end
"#,
        )
        .unwrap();
        let world = WorldFixture::combat();
        let mut game = world.game();
        let p2b = Arc::new(RecordingPhase2bHost::default());
        let mut h = host();
        h.set_phase2b_host(Arc::clone(&p2b) as Arc<dyn crate::phase2b::Phase2bHost>).unwrap();
        h.load_package_in_game(&Package::open(dir.path()).unwrap(), dir.path(), None, &mut game)
            .unwrap();
        let mut ask =
            |name: &str| match h.call_function(&mut game, name, &ctx(), Vec::new()).unwrap() {
                XVal::Str(s) => s.to_string(),
                other => panic!("{name}: {other:?}"),
            };
        let mut said = vec![ask("Feel_State")];
        p2b.set_weapon_feel(Some(WeaponFeel {
            weapon_weight: Some(3.5),
            agility: 6.0,
            strength: 4.0,
            ..Default::default()
        }));
        for name in ["State", "Pace", "Far", "Bad", "Short", "Clear", "Motion", "Smooth"] {
            said.push(ask(&format!("Feel_{name}")));
        }
        let mut paces = Vec::new();
        let mut switches = Vec::new();
        for c in p2b.commands() {
            match c {
                Phase2bCommand::SetWeaponPace { pace, .. } => paces.push(pace),
                Phase2bCommand::SetCameraMotion { on, .. } => switches.push(("motion", on)),
                Phase2bCommand::SetClipSmoothing { on, .. } => switches.push(("smoothing", on)),
                _ => {}
            }
        }
        (said, paces, switches)
    };
    let (said, paces, switches) = run("\"game.read\", \"physics.write\", \"input.bind\"");
    assert_eq!(
        said,
        ["none", "3.5 6 4", "ok", "ok", "refused", "refused", "ok", "ok", "ok"]
    );
    assert_eq!(
        paces,
        [
            Some(WeaponPace { draw: 0.5, aim_up: 0.75, aim_down: 0.5, hands: 1.5 }),
            Some(WeaponPace { draw: 0.1, aim_up: 3.0, aim_down: 0.05, hands: 1.0 }),
            None
        ]
    );
    assert_eq!(switches, [("motion", true), ("smoothing", false)]);
    let (said, paces, switches) = run("\"game.read\"");
    assert_eq!((said[1].as_str(), said[2].as_str(), said[7].as_str()), ("3.5 6 4", "denied", "denied"));
    assert!(paces.is_empty() && switches.is_empty());
    let (said, paces, switches) = run("\"physics.write\"");
    assert_eq!((said[1].as_str(), said[2].as_str(), said[7].as_str()), ("denied", "ok", "denied"));
    assert_eq!((paces.len(), switches.len()), (3, 0));
}

/// `third-person-camera`'s detached camera (API 0.4, #9799): the posture as the engine gives
/// it, the camera as commands within their bounds, each behind its own permission.
#[test]
fn free_camera_reads_the_posture_and_sets_what_the_body_does() {
    use crate::phase2b::{BodyTurn, FreeCamera, Posture};
    let run = |permissions: &str| {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("codemod.toml"),
            format!(
                r#"id = "free-camera"
name = "Free camera"
version = "1.0.0"
api = "0.4"
runtime = "luau"
scripts = ["main.luau"]
authors = ["Test"]
license = "MIT"
description = "free camera fixture"
permissions = ["script.functions", {permissions}]
function-prefix = "Free_"
"#
            ),
        )
        .unwrap();
        fs::write(
            dir.path().join("main.luau"),
            r#"
local cam = nvf.third_person_camera
local ids = {}
function on_init()
    for _, name in { "Posture", "Travel", "Far", "Bad", "Which", "Clear" } do
        ids[script.register_function("Free_" .. name, {}, "text")] = name
    end
end
local function said(ok, err) return if ok then "ok" else err.code end
function on_call(id)
    local name = ids[id]
    if name == "Posture" then
        local p, err = cam.posture()
        if err then return err.code end
        return if p == nil then "none" else `{p.sneaking} {p.weapon_out} {p.aiming} {p.firing} {p.idling}`
    elseif name == "Travel" then
        return said(cam.set_free({ body = "travel", lean = true }))
    elseif name == "Far" then
        return said(cam.set_free({ body = "face", travel_share = 0, face_share = 9 }))
    elseif name == "Bad" then
        return if pcall(cam.set_free, { body = "hold", face_share = 0 / 0 }) then "ok" else "refused"
    elseif name == "Which" then
        return if pcall(cam.set_free, { travel_share = 0.5 }) then "ok" else "refused"
    end
    return said(cam.set_free(nil))
end
"#,
        )
        .unwrap();
        let world = WorldFixture::combat();
        let mut game = world.game();
        let p2b = Arc::new(RecordingPhase2bHost::default());
        let mut h = host();
        h.set_phase2b_host(Arc::clone(&p2b) as Arc<dyn crate::phase2b::Phase2bHost>).unwrap();
        h.load_package_in_game(&Package::open(dir.path()).unwrap(), dir.path(), None, &mut game)
            .unwrap();
        let mut ask =
            |name: &str| match h.call_function(&mut game, name, &ctx(), Vec::new()).unwrap() {
                XVal::Str(s) => s.to_string(),
                other => panic!("{name}: {other:?}"),
            };
        let mut said = vec![ask("Free_Posture")];
        p2b.set_posture(Some(Posture { weapon_out: true, firing: true, ..Default::default() }));
        for name in ["Posture", "Travel", "Far", "Bad", "Which", "Clear"] {
            said.push(ask(&format!("Free_{name}")));
        }
        let cameras: Vec<_> = p2b
            .commands()
            .into_iter()
            .filter_map(|c| match c {
                Phase2bCommand::SetFreeCamera { camera, .. } => Some(camera),
                _ => None,
            })
            .collect();
        (said, cameras)
    };
    let (said, cameras) = run("\"game.read\", \"input.bind\"");
    let posture = "false true false true false";
    assert_eq!(said, ["none", posture, "ok", "ok", "refused", "refused", "ok"]);
    let free = |body, travel_share, face_share, lean| {
        Some(FreeCamera { body, travel_share, face_share, lean })
    };
    assert_eq!(
        cameras,
        [free(BodyTurn::Travel, 0.1, 0.2, true), free(BodyTurn::Face, 0.02, 1.0, false), None]
    );
    let (said, cameras) = run("\"game.read\"");
    assert_eq!((said[1].as_str(), said[2].as_str(), cameras.len()), (posture, "denied", 0));
    let (said, cameras) = run("\"input.bind\"");
    assert_eq!((said[1].as_str(), said[2].as_str(), cameras.len()), ("denied", "ok", 3));
}

/// The Luau side of `box-queries` and `greybox` (#8443), and the mod of the smoke scenario
/// `codemod-player-orders`: every order it takes is the engine's to end, when the mod is
/// reloaded, stopped by a fault or unloaded.
#[test]
fn the_player_orders_mod_takes_its_orders_and_retires_with_each_instance() {
    use crate::phase4a::{Phase4aAction, Phase4aCommand, Phase4aHost};
    use crate::{RetireReason, ScopeEvent};
    #[derive(Default)]
    struct Solids(std::sync::Mutex<Vec<Phase4aAction>>);
    impl Phase4aHost for Solids {
        fn apply_actions(&self, actions: &[Phase4aAction]) {
            self.0.lock().unwrap().extend_from_slice(actions);
        }
    }
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/smoke/fixtures/codemod-player-orders");
    let package = Package::open(&folder).unwrap();
    let world = WorldFixture::combat();
    let mut game = world.game();
    let p2b = Arc::new(RecordingPhase2bHost::default());
    let p4a = Arc::new(Solids::default());
    let mut h = host();
    h.set_phase2b_host(Arc::clone(&p2b) as Arc<dyn crate::phase2b::Phase2bHost>).unwrap();
    h.set_phase4a_host(Arc::clone(&p4a) as Arc<dyn Phase4aHost>).unwrap();
    h.load_package_in_game(&package, &folder, None, &mut game).unwrap();
    // The owners the nine orders went out under, one name each.
    let orders = |p2b: &RecordingPhase2bHost| {
        p2b.commands()
            .into_iter()
            .filter_map(|c| match c {
                Phase2bCommand::SetCameraSpot { owner, spot: Some(_) } => Some(("spot", owner)),
                Phase2bCommand::SetCameraOrbit { owner, orbit: Some(_) } => Some(("orbit", owner)),
                Phase2bCommand::SetFreeCamera { owner, camera: Some(_) } => Some(("free", owner)),
                Phase2bCommand::SetBodyOffset { owner, offset: Some(_) } => Some(("body", owner)),
                Phase2bCommand::SetGaitSprint { owner, sprint: Some(_) } => Some(("sprint", owner)),
                Phase2bCommand::SetGroundWeight { owner, weight: Some(_) } => Some(("ground", owner)),
                Phase2bCommand::SetWeaponPace { owner, pace: Some(_) } => Some(("pace", owner)),
                Phase2bCommand::SetCameraMotion { owner, on: true } => Some(("motion", owner)),
                Phase2bCommand::SetClipSmoothing { owner, on: true } => Some(("smoothing", owner)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let retired = |p2b: &RecordingPhase2bHost| {
        p2b.actions()
            .into_iter()
            .filter_map(|a| match a {
                Phase2bAction::Scope(ScopeEvent::OwnerRetired { owner, reason, .. }) => Some((owner, reason)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let solids = |p4a: &Solids| {
        let all = p4a.0.lock().unwrap();
        all.iter()
            .filter(|a| matches!(a, Phase4aAction::Command { command: Phase4aCommand::AddSolid { .. }, .. }))
            .count()
    };
    let take = |h: &mut Host, game: &mut Game<'_>| {
        h.call_function(game, "PlayerOrders_Take", &ctx(), Vec::new()).unwrap()
    };
    assert!(orders(&p2b).is_empty(), "nothing by itself");

    // Taken, then reloaded: the old instance is retired under the owner its orders have.
    take(&mut h, &mut game);
    let first = orders(&p2b);
    let names: std::collections::BTreeSet<_> = first.iter().map(|(n, _)| *n).collect();
    assert_eq!((first.len(), names.len(), solids(&p4a)), (9, 9, 1), "{names:?}");
    h.reload_in_game(&package, &mut game).unwrap();
    assert!(first.iter().all(|(_, o)| retired(&p2b).contains(&(o.clone(), RetireReason::Reload))));
    assert_eq!(orders(&p2b).len(), 9, "the new instance took nothing by itself");

    // Taken again, then stopped: it loops until its budget is out.
    take(&mut h, &mut game);
    let second = orders(&p2b).split_off(9);
    assert!(second.len() == 9 && second[0].1 != first[0].1, "an instance of its own");
    let _ = h.call_function(&mut game, "PlayerOrders_Fail", &ctx(), Vec::new());
    assert!(second.iter().all(|(_, o)| retired(&p2b).contains(&(o.clone(), RetireReason::GameplayTrap))));

    // Back in by a reload, taken, then unloaded.
    h.reload_in_game(&package, &mut game).unwrap();
    take(&mut h, &mut game);
    let third = orders(&p2b).split_off(18);
    assert_eq!(third.len(), 9);
    h.unload_in_game("player-orders", &mut game).unwrap();
    assert!(third.iter().all(|(_, o)| retired(&p2b).contains(&(o.clone(), RetireReason::Unload))));
}

/// `nvf.box_queries` and `nvf.greybox`: answers, bad arguments and permissions.
#[test]
fn box_queries_and_greybox_are_open_to_luau() {
    let run = |permissions: &str| {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("codemod.toml"),
            format!(
                r#"id = "boxes"
name = "Boxes"
version = "1.0.0"
api = "0.4"
runtime = "luau"
scripts = ["main.luau"]
authors = ["Test"]
license = "MIT"
description = "box-queries and greybox fixture"
permissions = ["script.functions", {permissions}]
function-prefix = "Box_"
"#
            ),
        )
        .unwrap();
        fs::write(
            dir.path().join("main.luau"),
            r#"
local boxes, grey = nvf.box_queries, nvf.greybox
local ids = {}
function on_init()
    for _, name in { "Sweep", "BadSweep", "Overlap", "Build", "BadBuild", "Remove" } do
        ids[script.register_function("Box_" .. name, {}, "text")] = name
    end
end
local function v(x, y, z) return { x = x, y = y, z = z } end
local solid
function on_call(id)
    local name = ids[id]
    local ok, err
    if name == "Sweep" then
        ok, err = boxes.sweep_box(v(0, 0, 60), v(15, 15, 55), v(0, 0, -100))
        if ok then return `{ok.distance} {ok.point.z} {ok.normal.z} {ok.hit_ref}` end
        if not err then return "nothing" end
    elseif name == "BadSweep" then
        ok, err = boxes.sweep_box(v(0, 0, 60), v(0, 15, 55), v(0, 0, -100))
    elseif name == "Overlap" then
        ok, err = boxes.overlap_box(v(0, 0, 60), v(15, 15, 55))
        if not err then return tostring(ok) end
    elseif name == "Build" then
        solid, err = grey.add_solid(v(0, 0, 0), v(10, 20, 30), { r = 1, g = 0.5, b = 0 })
        ok = solid
    elseif name == "BadBuild" then
        ok, err = grey.add_solid(v(0, 0, 0), v(0, 20, 30), { r = 1, g = 0.5, b = 0 })
    else
        ok, err = grey.remove_solid(solid)
    end
    return if ok then "ok" else err.code
end
"#,
        )
        .unwrap();
        let world = WorldFixture::combat();
        let mut game = world.game();
        let p2b = Arc::new(RecordingPhase2bHost::default());
        let mut h = host();
        h.set_phase2b_host(Arc::clone(&p2b) as Arc<dyn crate::phase2b::Phase2bHost>).unwrap();
        h.load_package_in_game(&Package::open(dir.path()).unwrap(), dir.path(), None, &mut game).unwrap();
        let mut ask = |name: &str| match h.call_function(&mut game, name, &ctx(), Vec::new()).unwrap() {
            XVal::Str(s) => s.to_string(),
            other => panic!("{name}: {other:?}"),
        };
        let mut said = vec![ask("Box_Sweep")];
        p2b.set_sweep_hit(Some(SweepHit {
            point: [0.0, 0.0, 2.5],
            normal: [0.0, 0.0, 1.0],
            distance: 2.5,
            hit_ref: Some(7),
            material: None,
        }));
        said.push(ask("Box_Sweep"));
        said.extend(["Box_BadSweep", "Box_Overlap"].map(&mut ask));
        (said, ["Box_Build", "Box_BadBuild"].map(&mut ask).to_vec(), permissions.contains("world.build").then(|| ask("Box_Remove")))
    };
    let (boxes, build, removed) = run("\"physics.write\", \"world.build\"");
    assert_eq!(boxes, ["nothing", "2.5 2.5 1 7", "invalid-arg", "true"]);
    assert_eq!((build, removed.as_deref()), (vec!["ok".to_owned(), "invalid-arg".to_owned()], Some("ok")));
    let (boxes, build, _) = run("\"game.read\"");
    assert!(boxes.iter().chain(&build).all(|s| s == "denied"), "{boxes:?} {build:?}");
}
