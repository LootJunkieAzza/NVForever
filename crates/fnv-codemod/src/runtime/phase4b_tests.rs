use super::*;
use crate::modifiers::{InstanceGeneration, OwnerScope, SessionEpoch, TierKind};
use crate::owned_handles::{HandleKind, HandleToken};
use crate::phase2b::BodyVisibility;
use crate::phase4b::{
    self, ActorCue, CameraKeyframe, CutsceneSpec, CutsceneState, DebrisSpec, DestructTarget,
    DestructibleSpec, EventV04, EventV04Kind, FractureStage, MusicStem, MusicStemsSpec,
    Phase4bCommand, Phase4bHost, RadioStationSpec, RadioTrack, RadioTransmitter,
    RecordingPhase4bHost, SubtitleCue, VatsPartSpec, VatsTarget,
};

fn test_owner(mod_id: &str) -> OwnerScope {
    OwnerScope::new(
        SessionEpoch(1),
        mod_id,
        InstanceGeneration(1),
        TierKind::Gameplay,
    )
}

#[test]
fn v04_luau_allows_non_motion_and_rejects_motion_tokens() {
    let ok_manifest = r#"
id = "test-v04-radio"
name = "V04 Radio Luau"
version = "1.0.0"
authors = ["NVForever"]
license = "MIT"
description = "Cut 4A test"
function-prefix = "t4a"
api = "0.4"
runtime = "luau"
scripts = ["main.luau"]
permissions = ["audio.radio", "combat.vats", "camera.cinematic", "world.destruct", "assets.preload", "audio.control", "events"]
"#;
    let parsed = Manifest::parse(ok_manifest).expect("non-motion 0.4 Luau manifest should parse");
    assert_eq!(parsed.api_version().unwrap(), ApiVersion::V04);

    let bad_manifest = r#"
id = "test-v04-motion-luau"
name = "V04 Motion Luau"
version = "1.0.0"
authors = ["NVForever"]
license = "MIT"
description = "Cut 4A test"
function-prefix = "t4a"
api = "0.4"
runtime = "luau"
scripts = ["main.luau"]
permissions = ["anim.pose"]
"#;
    let err = Manifest::parse(bad_manifest).unwrap_err().to_string();
    assert!(
        err.contains("requires runtime = \"wasm\""),
        "unexpected error: {err}"
    );
}

#[test]
fn validate_radio_station_and_stems_bounds() {
    let valid_station = RadioStationSpec {
        key: "mojave_indie".into(),
        name: "Mojave Indie Radio".into(),
        transmitter: Some(RadioTransmitter {
            world_id: 0x000DA726,
            position: [100.0, 200.0, 50.0],
            radius: 15000.0,
            static_falloff: 0.35,
        }),
        tracks: vec![RadioTrack {
            id: "track_01".into(),
            asset: "audio/song1.ogg".into(),
            title: "Wasteland Blues".into(),
            artist: Some("The Drifters".into()),
            duration_secs: Some(185.0),
        }],
        shuffle: true,
        loop_playlist: true,
        initial_enabled: true,
    };
    phase4b::validate_radio_station(&valid_station).unwrap();

    let mut bad_path = valid_station.clone();
    bad_path.tracks[0].asset = "../escape.ogg".into();
    assert!(phase4b::validate_radio_station(&bad_path).is_err());

    let mut bad_ext = valid_station;
    bad_ext.tracks[0].asset = "audio/song1.mp3".into();
    assert!(phase4b::validate_radio_station(&bad_ext).is_err());

    let valid_stems = MusicStemsSpec {
        key: "boss_theme".into(),
        stems: vec![
            MusicStem {
                name: "ambient".into(),
                asset: "audio/ambient.ogg".into(),
                weight: 1.0,
            },
            MusicStem {
                name: "combat".into(),
                asset: "audio/combat.ogg".into(),
                weight: 0.0,
            },
        ],
        crossfade_ms: 1200,
        volume: 0.9,
    };
    phase4b::validate_music_stems(&valid_stems).unwrap();

    let mut dup_stems = valid_stems;
    dup_stems.stems[1].name = "ambient".into();
    assert!(phase4b::validate_music_stems(&dup_stems).is_err());
}

#[test]
fn validate_vats_cutscene_and_destructible_bounds() {
    let valid_vats = VatsPartSpec {
        part_id: "left_tire".into(),
        display_name: "Left Front Tire".into(),
        bone_or_node: "Wheel_FL".into(),
        local_offset: [0.0, 0.0, 12.0],
        hit_radius: 28.0,
        hit_chance_mod: -10.0,
        damage_mult: 1.5,
        max_hp: 120.0,
        destructible: true,
    };
    phase4b::validate_vats_part(&valid_vats).unwrap();

    let mut nan_vats = valid_vats;
    nan_vats.hit_radius = f32::NAN;
    assert!(phase4b::validate_vats_part(&nan_vats).is_err());

    let valid_cutscene = CutsceneSpec {
        key: "intro_pan".into(),
        duration_secs: 6.0,
        camera_track: vec![
            CameraKeyframe {
                time_secs: 0.0,
                position: [0.0, 0.0, 100.0],
                look_at: [100.0, 0.0, 100.0],
                fov_deg: 65.0,
                roll_deg: 0.0,
            },
            CameraKeyframe {
                time_secs: 6.0,
                position: [50.0, 50.0, 110.0],
                look_at: [100.0, 0.0, 100.0],
                fov_deg: 55.0,
                roll_deg: 2.0,
            },
        ],
        actor_cues: vec![ActorCue {
            time_secs: 1.0,
            actor: 0x14,
            move_to: Some([10.0, 20.0, 0.0]),
            anim_group: Some("Idle".into()),
            look_at: None,
        }],
        subtitles: vec![SubtitleCue {
            time_secs: 0.5,
            duration_secs: 3.0,
            speaker: "Doc Mitchell".into(),
            text: "Welcome back to Goodsprings.".into(),
            voice_asset: Some("voice/doc.wav".into()),
        }],
        letterbox: true,
        body_visibility: BodyVisibility::HideAll,
        skippable: true,
        lock_movement: true,
        priority: 100,
    };
    phase4b::validate_cutscene(&valid_cutscene).unwrap();

    let mut non_monotonic = valid_cutscene;
    non_monotonic.camera_track[1].time_secs = 0.0;
    non_monotonic.camera_track[0].time_secs = 2.0;
    assert!(phase4b::validate_cutscene(&non_monotonic).is_err());

    let valid_destruct = DestructibleSpec {
        max_hp: 200.0,
        stages: vec![
            FractureStage {
                hp_threshold: 100.0,
                replacement_asset: Some("meshes/barricade_cracked.glb".into()),
                sound_asset: Some("audio/wood_crack.wav".into()),
                vfx_id: Some("dust_puff".into()),
            },
            FractureStage {
                hp_threshold: 0.0,
                replacement_asset: Some("meshes/barricade_ruined.glb".into()),
                sound_asset: Some("audio/wood_break.wav".into()),
                vfx_id: Some("splinters".into()),
            },
        ],
        debris: Some(DebrisSpec {
            chunk_count: 8,
            chunk_asset: Some("meshes/plank_chunk.glb".into()),
            impulse_scale: 1.2,
            lifetime_secs: 10.0,
        }),
        invalidate_navmesh: true,
        disable_collision_on_breach: true,
    };
    phase4b::validate_destructible(&valid_destruct).unwrap();

    let mut unsorted_stages = valid_destruct;
    unsorted_stages.stages.reverse();
    assert!(phase4b::validate_destructible(&unsorted_stages).is_err());
}

#[test]
fn recording_phase4b_host_tracks_state_and_events() {
    let rec = RecordingPhase4bHost::default();
    let owner = test_owner("mod.alpha");
    let tok_vats = HandleToken::new(10).unwrap();
    let tok_cut = HandleToken::new(11).unwrap();
    let tok_dest = HandleToken::new(12).unwrap();

    rec.execute(Phase4bCommand::RegisterVatsPart {
        owner: owner.clone(),
        token: tok_vats,
        target: VatsTarget::ActorRef(0x14),
        spec: VatsPartSpec {
            part_id: "core".into(),
            display_name: "Reactor Core".into(),
            bone_or_node: "Bip01 Spine2".into(),
            local_offset: [0.0; 3],
            hit_radius: 15.0,
            hit_chance_mod: 0.0,
            damage_mult: 2.0,
            max_hp: 150.0,
            destructible: true,
        },
    })
    .unwrap();
    assert_eq!(rec.get_vats_part_hp(&owner, tok_vats), Some(150.0));

    rec.execute(Phase4bCommand::PlayCutscene {
        owner: owner.clone(),
        token: tok_cut,
        spec: CutsceneSpec {
            key: "boss_intro".into(),
            duration_secs: 3.0,
            camera_track: vec![CameraKeyframe {
                time_secs: 0.0,
                position: [0.0; 3],
                look_at: [1.0, 0.0, 0.0],
                fov_deg: 70.0,
                roll_deg: 0.0,
            }],
            actor_cues: vec![],
            subtitles: vec![],
            letterbox: true,
            body_visibility: BodyVisibility::HideAll,
            skippable: true,
            lock_movement: true,
            priority: 50,
        },
    })
    .unwrap();
    assert_eq!(rec.cutscene_status(&owner, tok_cut), Some(CutsceneState::Playing));

    rec.execute(Phase4bCommand::RegisterDestructible {
        owner: owner.clone(),
        token: tok_dest,
        target: DestructTarget::WorldRef(0x1234),
        spec: DestructibleSpec {
            max_hp: 100.0,
            stages: vec![],
            debris: None,
            invalidate_navmesh: true,
            disable_collision_on_breach: true,
        },
    })
    .unwrap();
    rec.execute(Phase4bCommand::FractureProp {
        owner: owner.clone(),
        token: tok_dest,
        impact_point: [1.0, 2.0, 3.0],
        impulse: [0.0, 10.0, 5.0],
        damage: 45.0,
    })
    .unwrap();
    assert_eq!(rec.get_destructible_hp(&owner, tok_dest), Some(55.0));

    let ev = EventV04::CutsceneFinished {
        owner_mod_id: "mod.alpha".into(),
        cutscene: tok_cut,
        key: "boss_intro".into(),
        state: CutsceneState::Skipped,
    };
    assert_eq!(ev.kind(), EventV04Kind::CutsceneFinished);
    assert_eq!(ev.owner_mod_id(), "mod.alpha");
    assert_eq!(HandleKind::from_name("radio-station"), Some(HandleKind::RadioStation));
    assert_eq!(HandleKind::from_name("destructible"), Some(HandleKind::Destructible));
}

#[test]
fn phase4b_asset_paths_take_game_prefix_and_share_segment_rules() {
    // #8192: package-relative paths without `assets/` keep passing; `game:/` is checked alike.
    for ok in ["audio/song1.ogg", "game:/sound/fx/ping.wav", "assets/audio/a.wav"] {
        phase4b::validate_asset_path(ok, "asset").unwrap_or_else(|e| panic!("{ok}: {e}"));
    }
    for bad in [
        "game:/",
        "game:/../escape.wav",
        "game:/sound//ping.wav",
        "game:/sound/./ping.wav",
        "game:/sound\\ping.wav",
        "game:/sound/pi\x07ng.wav",
        "game:/sound/pi?ng.wav",
        "game:/sound/ping /x.wav",
        "game:/C:/ping.wav",
        "/abs/ping.wav",
        "audio/trailing./x.wav",
    ] {
        assert!(phase4b::validate_asset_path(bad, "asset").is_err(), "{bad:?}");
    }
    let e = phase4b::validate_asset_path("/abs/x", "asset").unwrap_err();
    assert!(e.contains("game:/"), "{e}");
}

#[test]
fn game_asset_paths_need_api_041_at_every_validator_boundary() {
    use crate::ApiVersion::{V03, V031, V04, V041};
    use crate::{phase2a, phase2c, phase3_1_world};
    let sound = phase2a::SoundSource::Asset("game:/sound/fx/ping.wav".into());
    let req = phase3_1_world::AssetRequest {
        path: "game:/meshes/x.glb".into(),
        kind: phase3_1_world::AssetKind::StaticGltf,
    };
    type Check<'a> = Box<dyn Fn() -> Result<(), String> + 'a>;
    let checks: Vec<(&str, Check)> = vec![
        ("v02 sound", Box::new(|| phase2a::validate_sound_source(&sound))),
        (
            "v02 say-line audio",
            Box::new(|| phase2c::validate_say_line(1, "hi", Some("game:/sound/a.wav"), 1.0)),
        ),
        (
            "dialogue response audio",
            Box::new(|| phase2c::validate_optional_audio_path(Some("game:/sound/a.wav"))),
        ),
        ("v031 preload", Box::new(|| phase3_1_world::validate_asset_request(&req))),
        (
            "v031 voice lip",
            Box::new(|| phase2a::validate_asset_path("game:/sound/a.lip", &[".lip"], false, "lip")),
        ),
        ("v04 dj line", Box::new(|| phase4b::validate_dj_line("game:/sound/a.wav", None))),
        (
            "v04 destructible",
            Box::new(|| {
                phase4b::validate_destructible(&DestructibleSpec {
                    max_hp: 10.0,
                    stages: vec![FractureStage {
                        hp_threshold: 0.0,
                        replacement_asset: Some("game:/meshes/x.glb".into()),
                        sound_asset: None,
                        vfx_id: None,
                    }],
                    debris: None,
                    invalidate_navmesh: false,
                    disable_collision_on_breach: false,
                })
            }),
        ),
    ];
    for (name, check) in &checks {
        for old in [V03, V031, V04] {
            let err = phase2a::with_asset_api(old, check).expect_err(name);
            assert!(err.contains("0.4.1"), "{name}: {err}");
        }
        phase2a::with_asset_api(V041, check).unwrap_or_else(|e| panic!("{name}: {e}"));
        // Outside a host boundary nothing is gated.
        check().unwrap_or_else(|e| panic!("{name}: {e}"));
    }
    // The scope is restored after the call (and after a nested one).
    phase2a::with_asset_api(V04, || {
        phase2a::with_asset_api(V041, || ());
        assert!(phase2a::validate_sound_source(&sound).is_err());
    });
    assert!(phase2a::validate_sound_source(&sound).is_ok());
}

#[test]
fn destructible_meshes_are_gltf_only_and_take_game_paths() {
    let spec = |replacement: &str, chunk: &str| DestructibleSpec {
        max_hp: 10.0,
        stages: vec![FractureStage {
            hp_threshold: 0.0,
            replacement_asset: Some(replacement.into()),
            sound_asset: None,
            vfx_id: None,
        }],
        debris: Some(DebrisSpec {
            chunk_count: 2,
            chunk_asset: Some(chunk.into()),
            impulse_scale: 1.0,
            lifetime_secs: 2.0,
        }),
        invalidate_navmesh: false,
        disable_collision_on_breach: false,
    };
    phase4b::validate_destructible(&spec("assets/m/a.glb", "game:/meshes/c.gltf")).unwrap();
    phase4b::validate_destructible(&spec("game:/meshes/a.glb", "assets/m/c.GLB")).unwrap();
    for (r, c) in [
        ("assets/m/a.nif", "assets/m/c.glb"),
        ("game:/meshes/a.nif", "assets/m/c.glb"),
        ("assets/m/a.glb", "game:/meshes/c.nif"),
        ("assets/m/a.glb", "assets/m/c.nif"),
    ] {
        assert!(phase4b::validate_destructible(&spec(r, c)).is_err(), "{r} {c}");
    }
}

/// #8192: the `game:/` gate holds at the real host boundaries (a loaded mod's
/// calls and `Host::run_dialogue_choice`), for every API a path-taking
/// binding exists in, not only the validators called directly.
#[test]
fn game_asset_paths_are_gated_at_host_boundaries_per_manifest_api() {
    use crate::phase2a::RecordingPhase2aHost;
    use crate::phase2c::{DialogueChoiceEvent, Phase2cHost, RecordingPhase2cHost};

    assert_eq!(ApiVersion::parse("0.4.1").unwrap(), ApiVersion::V041);
    assert_eq!(ApiVersion::V041.as_str(), "0.4.1");
    assert!(ApiVersion::V04 < ApiVersion::V041);

    for api in ["0.2", "0.3", "0.3.1", "0.4", "0.4.1"] {
        let allowed = api == "0.4.1";
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("codemod.toml"),
            format!(
                "id = \"gate-{}\"\nname = \"Gate\"\nversion = \"1.0.0\"\napi = \"{api}\"\n\
                 runtime = \"luau\"\nscripts = [\"main.luau\"]\nauthors = [\"T\"]\n\
                 license = \"MIT\"\ndescription = \"d\"\n\
                 permissions = [\"audio.play\", \"dialogue.write\", \"events\"]\n\
                 function-prefix = \"Gt_\"\n",
                api.replace('.', "-")
            ),
        )
        .unwrap();
        std::fs::write(
            dir.path().join("main.luau"),
            format!(
                "local allowed = {allowed}\n\
                 function on_init()\n\
                   local h, err = audio.play_sound_2d('game:/sound/fx/ping.wav', 0.8, 1.0)\n\
                   assert((h ~= nil) == allowed, 'play_sound_2d at {api}: ' .. tostring(err and err.message))\n\
                   if not allowed then assert(err.message:find('0.4.1', 1, true)) end\n\
                   local d, derr = dialogue_audio.say_line(0x14, 'hi', 'game:/sound/fx/a.wav', 1.0)\n\
                   assert((d ~= nil) == allowed, 'say_line at {api}')\n\
                 end\n\
                 function on_dialogue_choice(ev)\n\
                   return {{ next_node_id = 'n', text = 't', choices = {{}}, close = false,\n\
                            audio_asset = 'game:/sound/fx/a.wav', duration_secs = 1.0 }}\n\
                 end\n"
            ),
        )
        .unwrap();
        let pkg = Package::open(dir.path()).unwrap_or_else(|e| panic!("{api}: {e:#}"));
        let world = super::gameplay_tests::WorldFixture::combat();
        let mut game = world.game();
        let mut host = super::tests::host();
        host.set_phase2a_host(std::sync::Arc::new(RecordingPhase2aHost::default()))
            .unwrap();
        host.set_phase2c_host(RecordingPhase2cHost::new() as std::sync::Arc<dyn Phase2cHost>)
            .unwrap();
        host.load_package_in_game(&pkg, dir.path(), None, &mut game)
            .unwrap_or_else(|e| panic!("{api}: {e:#}"));
        let response = host.run_dialogue_choice(
            &pkg.manifest.id,
            Some(&mut game),
            &DialogueChoiceEvent {
                npc: 0xFF00_1000,
                node_id: "root".into(),
                choice_id: "c".into(),
                check_passed: true,
            },
        );
        assert_eq!(response.is_some(), allowed, "run_dialogue_choice at {api}");
    }
}
