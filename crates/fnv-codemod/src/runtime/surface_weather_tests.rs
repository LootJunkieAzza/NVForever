use super::{
    gameplay_tests::WorldFixture,
    ownership::{NullScopeAdapter, RetireReason, ScopeState},
    tests::host,
};
use crate::{
    Package,
    modifiers::{InstanceGeneration, OwnerScope, SessionEpoch, TierKind},
    surface_weather::{SurfaceWeather, SurfaceWeatherSample},
};
use std::fs;

#[test]
fn surface_weather_luau_round_trip() {
    for api in ["0.3", "0.3.1"] {
        exercise_surface_weather(api);
    }
}

fn exercise_surface_weather(api: &str) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("codemod.toml"),
        format!(
            r#"id = "surface-test"
name = "Surface test"
version = "1.0.0"
api = "{api}"
runtime = "luau"
scripts = ["main.luau"]
authors = ["Test"]
license = "MIT"
description = "Surface test"
permissions = ["weather.write", "interop.call", "interop.export"]
script-permissions = ["weather.write", "interop.call", "interop.export"]
function-prefix = "Surf_"
"#
        ),
    )
    .unwrap();
    fs::write(dir.path().join("main.luau"),r#"
function on_init()
    assert(type(mod_interop.call_mod) == "function")
    assert(mod_interop.call_mod(":surface-weather", "available", "") == "ok")
    assert(surface_weather.available())
    assert(mod_interop.export_function("try_change", "test rollback"))
    local s = surface_weather.sample({x = 109, y = 210})
    assert(s and s.pool == 0.5 and s.wind.x == 1 and s.wind.y == -2)
    assert(s.rain == 0.25 and s.flood == 0.75 and s.track == 1)
    assert(surface_weather.sample({x = 500, y = 0}) == nil)
    assert(surface_weather.set_layer("front", {rain = 0.75, center = {x = 2, y = 0}, velocity = {x = 3, y = 0}, radius = 20, flood = true}))
    assert(not surface_weather.set_layer("front", {rain = 2}))
    assert(surface_weather.impulse({x = 1, y = 2, z = 3}, 10, 0.5))
end

function on_interop_call(caller, name, payload)
    assert(name == "try_change")
    assert(surface_weather.clear_layer("front"))
    assert(surface_weather.set_layer("replacement", {rain = 0.25}))
    assert(surface_weather.impulse({x = 4, y = 5, z = 6}, 8, 0.75))
    if payload == "fail" then return nil, "intentional weather rollback" end
    return "committed"
end
"#).unwrap();
    let pkg = Package::open(dir.path()).unwrap();
    let weather = SurfaceWeather::default();
    let mut samples = vec![SurfaceWeatherSample::default(); 4];
    samples[3].pool = 0.5;
    samples[3].rain = 0.25;
    samples[3].flood = 0.75;
    samples[3].track = 1.;
    samples[3].wind = [1., -2.];
    assert!(!weather.set_samples([100., 200.], 10., 3, samples.clone()));
    assert!(weather.set_samples([100., 200.], 10., 2, samples));
    let world = WorldFixture::combat();
    let mut game = world.game();
    let mut h = host();
    h.set_surface_weather(weather.clone()).unwrap();
    h.load_package_in_game(&pkg, dir.path(), None, &mut game)
        .unwrap();
    weather.advance(2.);
    let layers = weather.layers();
    assert_eq!(layers.len(), 1);
    assert_eq!(layers[0].center, Some([8., 0.]));
    assert_eq!(layers[0].rain, Some(0.75));
    assert_eq!(layers[0].owner, "surface-test");
    assert_eq!(layers[0].name, "front");
    assert_eq!(layers[0].flood, Some(true));
    assert_eq!(weather.drain_impulses()[0].position, [1., 2., 3.]);
    assert!(weather.drain_impulses().is_empty());
    // A guest error must discard all staged writes without retiring the owner.
    let mut invoke = |payload: &[u8]| {
        h.invoke_interop_call(
            "test-caller".into(),
            "surface-test".into(),
            "try_change".into(),
            payload.to_vec(),
            super::FRAME_FUEL,
            Some(&mut game),
        )
        .0
    };
    let err = invoke(b"fail").unwrap_err();
    assert_eq!(err.message, "intentional weather rollback");
    assert_eq!(weather.layers(), layers);
    assert!(weather.drain_impulses().is_empty());
    assert_eq!(invoke(b"ok").unwrap(), b"committed");
    let replacement = weather.layers();
    assert_eq!(replacement.len(), 1);
    assert_eq!(replacement[0].name, "replacement");
    assert_eq!(replacement[0].rain, Some(0.25));
    let impulses = weather.drain_impulses();
    assert_eq!(impulses.len(), 1);
    assert_eq!(impulses[0].position, [4., 5., 6.]);
    assert_eq!(impulses[0].strength, 0.75);
    assert_eq!(impulses[0].radius, 8.);
    h.shutdown_in_game(&mut game);
    assert!(weather.layers().is_empty());
}

#[test]
fn surface_weather_transport_requires_both_permissions() {
    check_denied("interop.call", "weather.write");
    check_denied("weather.write", "interop.call");
}

fn check_denied(granted: &str, missing: &str) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("codemod.toml"),
        format!(
            r#"id = "surface-denied"
name = "Surface denied"
version = "1.0.0"
api = "0.3"
runtime = "luau"
scripts = ["main.luau"]
authors = ["Test"]
license = "MIT"
description = "Permission test"
permissions = ["{granted}"]
function-prefix = "Deny_"
"#
        ),
    )
    .unwrap();
    fs::write(
        dir.path().join("main.luau"),
        r#"
function on_init()
    assert(surface_weather == nil)
    local result, err = mod_interop.call_mod(":surface-weather", "set", '{"name":"storm","rain":1}')
    assert(result == nil and err and string.find(err.message, "MISSING", 1, true))
end
"#
        .replace("MISSING", missing),
    )
    .unwrap();
    let pkg = Package::open(dir.path()).unwrap();
    let weather = SurfaceWeather::default();
    let world = WorldFixture::combat();
    let mut game = world.game();
    let mut h = host();
    h.set_surface_weather(weather.clone()).unwrap();
    h.load_package_in_game(&pkg, dir.path(), None, &mut game)
        .unwrap();
    assert!(weather.layers().is_empty());
}

#[test]
fn surface_weather_isolated_transactions_and_limits() {
    let mut scope = ScopeState::new(Box::new(NullScopeAdapter));
    let weather = SurfaceWeather::default();
    let owner = |id: &'static str| {
        OwnerScope::new(
            SessionEpoch::FIRST,
            id,
            InstanceGeneration(1),
            TierKind::Gameplay,
        )
    };
    let a = owner("one");
    let b = owner("two");
    scope.register(&a);
    scope.begin(&a);
    assert!(scope.surface_request(&a, "available", b"").is_err());
    scope.weather = Some(weather.clone());
    scope.register(&b);
    for o in [&a, &b] {
        scope.begin(o);
        scope
            .surface_request(o, "set", br#"{"name":"storm","wetness":1}"#)
            .unwrap();
        scope.commit(o);
    }
    assert_eq!(weather.layers().len(), 2);
    scope.begin(&a);
    scope.surface_request(&a, "clear", b"storm").unwrap();
    scope.rollback(&a);
    assert_eq!(weather.layers().len(), 2);
    scope.begin(&a);
    for bad in [
        r#"{"name":"storm","radius":1}"#,
        r#"{"name":"storm","owner":"two"}"#,
        r#"{"name":"storm","velocity":[0,1]}"#,
        r#"{"name":"storm","rain":-1}"#,
        r#"{"name":"storm","center":[0,0],"radius":2,"mask":"ffff"}"#,
        r#"{"name":"storm","mask":"ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"}"#,
    ] {
        assert!(scope.surface_request(&a, "set", bad.as_bytes()).is_err());
    }
    for i in 1..=16 {
        let json = format!(r#"{{"name":"l{i}"}}"#);
        assert_eq!(
            scope.surface_request(&a, "set", json.as_bytes()).is_ok(),
            i < 16
        );
    }
    let impulse = br#"{"position":[0,0,0],"radius":1,"strength":1}"#;
    for i in 0..65 {
        assert_eq!(
            scope.surface_request(&a, "impulse", impulse).is_ok(),
            i < 64
        );
    }
    scope.commit(&a);
    assert!(scope.retire_owner(&a, RetireReason::Unload));
    assert!(weather.drain_impulses().is_empty());
    assert_eq!(weather.layers()[0].owner, "two");
    scope.begin(&b);
    scope.surface_request(&b, "clear", b"storm").unwrap();
    scope.commit(&b);
    assert!(weather.layers().is_empty());
}
