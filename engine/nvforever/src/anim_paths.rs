//! kNVSE's SetActorAnimationPath on the drawn actors, slice 2 of
//! docs/design/knvse-anim.md: an actor with replacement paths plays from its own copy of
//! the standing set, the replaced moves taken from the script's files
//! (`ClipSet::with_replacements`); when the script takes them back the shared set
//! returns. The paths come from the game (`fnv_extender::nvse_anim::AnimPaths`), after the
//! files kNVSE's AnimGroupOverride folders give the actor (`Game::anim_overrides`,
//! `fnv_extender::nvse_anim_folders`).

use fnv_extender::traits::*;
use crate::limbs::ActorRig;
use crate::locomotion::{Locomotion, ALERT_STANCE, SNEAK_STANCE, STANCE, SWIM_STANCES};
use bevy::prelude::*;
use fnv_actor::clip_names;
use fnv_actor::player_clips::{aim_variants, Aim};
use fnv_sim::FormId;
use nvf_assets::actor::{ActorCtx, ActorParts};
use nvf_assets::model::ModelCtx;
use nvf_play::script::ScriptState;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub struct AnimPathsPlugin;

impl Plugin for AnimPathsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ActorAnimFiles>().add_systems(Update, apply.before(crate::locomotion::drive));
    }
}

/// The third-person files each drawn actor's kNVSE replacements give it now (folders and
/// SetActorAnimationPath, `Game::anim_overrides`), by reference, for the players of clips
/// other than locomotion: `attack_anims` takes an NPC's attack, reload and aim-form clips
/// from them ([`replaced`], [`form_beside`]). Empty for an actor with none.
#[derive(Resource, Default, Debug, PartialEq)]
pub struct ActorAnimFiles(pub HashMap<u32, Vec<String>>);

/// The replacement among `files` for the clip at `path` (`meshes\…`), as a `meshes\` path:
/// the last file named as the clip, any case, or as it with more after that
/// (`2haAttack3 v2.kf`, #9842: `fnv_actor::clip_names::replacement`) [hypothesis: a kNVSE
/// replacement goes by its file's name, and of two the later wins]. `exists`: whether the
/// game has a file at a path.
pub fn replaced(files: &[String], path: &str, exists: impl Fn(&str) -> bool) -> Option<String> {
    clip_names::replacement(files, path, |name| stock_beside(path, name, &exists)).map(|f| fnv_actor::idle::meshes_path(f))
}

/// The up or down form of an attack's kNVSE replacement at `path` (`meshes\…`), from its own
/// folder: the first of `aim_variants` that exists, else the one among the actor's files
/// there that stands for the form (`2hrAttack3Up v2.kf` beside `2hrAttack3 v1.9.kf`,
/// #9842). `files` gives the actor's files for the form's name, or more of them. `is_stock`
/// tells the clips of the skeleton's folder, not of the replacement's.
pub fn form_beside<'a>(files: impl FnOnce(&str) -> &'a [String], path: &str, aim: Aim, is_stock: impl Fn(&str) -> bool, exists: impl Fn(&str) -> bool) -> Option<String> {
    let forms = aim_variants(path, aim, &is_stock);
    if let Some(f) = forms.iter().find(|f| exists(f)) {
        return Some(f.clone());
    }
    let (form, folder) = (clip_names::stem(forms.last()?), clip_names::folder(path));
    let beside = |of: &str| (of == folder).then_some(0);
    clip_names::replacement_by(files(&form), &form, is_stock, beside).map(|f| fnv_actor::idle::meshes_path(f)).filter(|f| exists(f))
}

/// Whether the game has a clip `name` (no `.kf`) in the folder of the clip at `path`, or in
/// the `specialanims` folder there that some creatures keep their stance clips in.
pub fn stock_beside(path: &str, name: &str, exists: impl Fn(&str) -> bool) -> bool {
    let file = format!("{}{name}.kf", &path[..path.rfind(['\\', '/']).map_or(0, |i| i + 1)]);
    exists(&file) || fnv_actor::anims::special_anims_path(&file).is_some_and(|p| exists(&p))
}

/// Say once for each of `files` that its name (`_order_`, `_partial`) asks for a rule that
/// is not built, so it plays for no clip but one of exactly that name (#9842).
pub fn note_own_rules(files: &[String]) {
    static SAID: std::sync::Mutex<std::collections::BTreeSet<String>> = std::sync::Mutex::new(std::collections::BTreeSet::new());
    for f in files.iter().filter(|f| clip_names::has_own_rule(f)) {
        if SAID.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(f.to_ascii_lowercase()) {
            info!("anim paths: {f} is left out: files named _order_ or _partial have a rule of their own, not built");
        }
    }
}

/// Original shared posture sets saved before applying per-actor kNVSE overrides.
#[derive(Clone)]
struct SharedSets {
    stand: Arc<crate::locomotion::ClipSet>,
    sneak: Option<Arc<crate::locomotion::ClipSet>>,
    hurt: Option<Arc<crate::locomotion::ClipSet>>,
    swim: Option<Arc<crate::locomotion::ClipSet>>,
    alert: Option<Arc<crate::locomotion::ClipSet>>,
}

/// Per actor: the paths applied and the shared posture sets to go back to.
type Applied = HashMap<u32, (Vec<String>, SharedSets)>;

/// Actors whose replacement files are still being read off the main thread, with whether a
/// RefreshAnimData asked for their rebuild meanwhile.
type Reading = HashMap<u32, bool>;

/// Each frame: the files that apply to each drawn actor now. SetActorAnimationPath's
/// conditional paths count while their condition holds (`Game::anim_overrides_now`, run
/// only for actors that have one), with the world put back. The clips a change takes are
/// read on the read pool first (`ActorCtx::clip_ready`); until they are in, the actor
/// keeps the set it plays. Read here, Sunny Smiles' three replacement clips took 25 ms of
/// the one frame her body was first drawn, in the saloon loaded ahead behind its door
/// [observed 2026-12-06: the span profile of a walk down Goodsprings with the Seamless
/// doors row on, a kNVSE AnimGroupOverride entry giving her 12 files].
#[allow(clippy::too_many_arguments)]
fn apply(
    mut script: Option<ResMut<ScriptState>>,
    sim: Option<ResMut<nvf_play::sim::SimState>>,
    parts: Option<ResMut<ActorParts>>,
    mut models: ModelCtx,
    mut actors: Query<(&ActorRig, &mut Locomotion)>,
    (mut applied, mut reading): (Local<Applied>, Local<Reading>),
    mut files: Option<ResMut<ActorAnimFiles>>,
) {
    let Some(rt) = script.as_deref_mut().and_then(|s| s.rt.as_mut()) else { return };
    let forced = rt.game.take_npc_anim_refreshes();
    if rt.game.anim_paths.actor.is_empty() && rt.game.anim_paths.weapon.is_empty() && rt.game.anim_folders.active.is_empty() && applied.is_empty() && reading.is_empty() && forced.is_empty() {
        if let Some(f) = files.as_mut().filter(|f| !f.0.is_empty()) {
            f.0.clear();
        }
        return;
    }
    let Some(mut parts) = parts else { return };
    crate::anim_probe::add(crate::anim_probe::K::PathRuns, 1);
    let conditional: HashSet<u32> = rt.game.anim_paths.conditions.keys().filter(|(_, first, _)| !first).map(|(a, ..)| a.0).collect();
    let mut wanted: HashMap<u32, Vec<String>> = actors.iter().map(|(rig, _)| (rig.reference, Vec::new())).collect();
    let mut run = |rt: &mut nvf_play::script::Runtime| {
        for (actor, paths) in wanted.iter_mut() {
            let id = FormId(*actor);
            let is_forced = forced.contains(&id);
            if is_forced {
                rt.game.refresh_anim_folders_for(id);
            }
            *paths = if is_forced || conditional.contains(actor) { rt.game.anim_overrides_now(id, false) } else { rt.game.anim_overrides(id, false) };
        }
    };
    match sim {
        // The world put back: the conditions and the weapon in hand read it.
        Some(mut sim) => nvf_play::script::with_world(rt, &mut sim, run),
        None => run(rt),
    }
    // The files for the other clip players, written only when they change.
    if let Some(f) = files.as_mut() {
        let now: HashMap<u32, Vec<String>> = wanted.iter().filter(|(_, p)| !p.is_empty()).map(|(a, p)| (*a, p.clone())).collect();
        if crate::anim_probe::on() {
            use crate::anim_probe::{add, K};
            add(K::PathActors, wanted.len() as u64);
            add(K::PathOverridden, now.len() as u64);
            add(K::PathCopiedBytes, now.values().flatten().map(|p| p.len() as u64).sum());
            add(K::PathChanged, (f.0 != now) as u64);
        }
        if f.0 != now {
            for (_, p) in now.iter().filter(|(a, p)| f.0.get(*a) != Some(*p)) {
                note_own_rules(p);
            }
            f.0 = now;
        }
    }
    // Those no longer drawn wait for nothing.
    reading.retain(|a, _| wanted.contains_key(a));
    let mut ctx = ActorCtx { cache: &mut parts, models: &mut models };
    for (rig, mut lo) in &mut actors {
        let paths = wanted.remove(&rig.reference).unwrap_or_default();
        let now = applied.get(&rig.reference).map(|(p, _)| p.clone()).unwrap_or_default();
        let force = forced.contains(&FormId(rig.reference)) || reading.get(&rig.reference).is_some_and(|f| *f);
        if !force && paths == now {
            reading.remove(&rig.reference);
            continue;
        }
        let shared = match applied.get(&rig.reference) {
            Some((_, s)) => s.clone(),
            None => SharedSets {
                stand: lo.stand_set(),
                sneak: lo.sneak.clone(),
                hurt: lo.hurt.clone(),
                swim: lo.swim.clone(),
                alert: lo.alert.clone(),
            },
        };
        if paths.is_empty() {
            reading.remove(&rig.reference);
            info!("anim paths: {:08X} plays its shared set again", rig.reference);
            lo.replace_posture_sets(shared.stand, shared.sneak, shared.hurt, shared.swim, shared.alert);
            applied.remove(&rig.reference);
            continue;
        }
        // The stances whose sets take replacements (`replace_opt` below), and the files of
        // theirs not read yet: their reads go on (every one asked) and the actor waits.
        let stances: Vec<&str> = [(true, &[STANCE][..]), (shared.sneak.is_some(), &[SNEAK_STANCE][..]), (shared.hurt.is_some(), &["hurtmt"][..]), (shared.swim.is_some(), &SWIM_STANCES[..]), (shared.alert.is_some(), &[ALERT_STANCE][..])]
            .into_iter()
            .filter(|(has, _)| *has)
            .flat_map(|(_, s)| s.iter().copied())
            .collect();
        let unread = crate::locomotion::replacement_files(&paths, &stances).iter().filter(|(_, f)| !ctx.clip_ready(f)).count();
        if unread > 0 {
            match reading.get_mut(&rig.reference) {
                Some(f) => *f |= force,
                None => {
                    reading.insert(rig.reference, force);
                    info!("anim paths: {:08X} waits for {unread} replacement file(s) read off the main thread", rig.reference);
                }
            }
            continue;
        }
        reading.remove(&rig.reference);
        let (stand, n_stand) = shared.stand.with_replacements(&mut ctx, &rig.skel, &paths);
        let mut total = n_stand;
        let replace_opt = |opt: &Option<Arc<crate::locomotion::ClipSet>>, stances: &[&str], ctx: &mut ActorCtx, total: &mut usize| -> Option<Arc<crate::locomotion::ClipSet>> {
            let base = opt.as_ref()?;
            let (set, n) = base.with_replacements_for_stances(ctx, &rig.skel, &paths, stances);
            if n > 0 {
                *total += n;
                Some(Arc::new(set))
            } else {
                Some(base.clone())
            }
        };
        let sneak = replace_opt(&shared.sneak, &[SNEAK_STANCE], &mut ctx, &mut total);
        let hurt = replace_opt(&shared.hurt, &["hurtmt"], &mut ctx, &mut total);
        let swim = replace_opt(&shared.swim, &SWIM_STANCES, &mut ctx, &mut total);
        let alert = replace_opt(&shared.alert, &[ALERT_STANCE], &mut ctx, &mut total);
        info!("anim paths: {:08X} plays {total} replaced move(s) from {} file(s)", rig.reference, paths.len());
        lo.replace_posture_sets(Arc::new(stand), sneak, hurt, swim, alert);
        applied.insert(rig.reference, (paths, shared));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::locomotion::ClipSet;
    use fnv_game::game::RunCtx;
    use fnv_script::vm::XVal;
    use nvf_assets::actor::PreparedSkeleton;

    #[test]
    fn a_replacement_is_the_last_file_of_the_clips_name_in_any_case() {
        let files = vec![
            "AnimGroupOverride\\WWPSR\\_Male\\2haAttack3.kf".to_string(),
            "AnimGroupOverride\\WWPSR\\_Male\\2haReloadF.kf".to_string(),
            "meshes/AnimGroupOverride/Later/_male/2haattack3.KF".to_string(),
        ];
        let none = |_: &str| false;
        assert_eq!(replaced(&files, "meshes\\characters\\_male\\2haattack3.kf", none).as_deref(), Some("meshes\\animgroupoverride\\later\\_male\\2haattack3.kf"));
        assert_eq!(replaced(&files, "meshes\\characters\\_male\\2hareloadf.kf", none).as_deref(), Some("meshes\\animgroupoverride\\wwpsr\\_male\\2hareloadf.kf"));
        assert_eq!(replaced(&files, "meshes\\characters\\_male\\2haattack3up.kf", none), None, "no file of that name: the clip itself");
        assert_eq!(replaced(&[], "meshes\\characters\\_male\\2haattack3.kf", none), None);
    }

    /// #9842: a file with more in its name than the clip's, unless that is the name of
    /// another of the game's clips in the folder.
    #[test]
    fn a_replacement_may_have_more_in_its_name_than_the_clip() {
        let files = vec!["AnimGroupOverride\\X\\_Male\\2haAttack3_a.kf".to_string(), "AnimGroupOverride\\X\\_Male\\1hmAttackRight_a.kf".to_string(), "AnimGroupOverride\\X\\_Male\\1hmAttackRight_Chop.kf".to_string()];
        let exists = |p: &str| ["meshes\\characters\\_male\\1hmattackright_a.kf", "meshes\\creatures\\misterhandy\\specialanims\\1hmattackright_chop.kf"].contains(&p);
        assert_eq!(replaced(&files, "meshes\\characters\\_male\\2haattack3.kf", exists).as_deref(), Some("meshes\\animgroupoverride\\x\\_male\\2haattack3_a.kf"));
        assert_eq!(replaced(&files, "meshes\\characters\\_male\\2haattack3up.kf", exists), None);
        assert_eq!(replaced(&files[..2], "meshes\\characters\\_male\\1hmattackright.kf", exists), None, "1hmattackright_a is a clip of its own there");
        assert_eq!(replaced(&files[2..], "meshes\\creatures\\misterhandy\\1hmattackright.kf", exists), None, "and _chop one of the robot's");
        // A weapon's set over a general one, whatever more its files' names have.
        let files = ["AnimGroupOverride\\General\\_male\\2haAttack3.kf".to_string(), "AnimGroupOverride\\Rifle\\_male\\2haAttack3 v2.KF".to_string()];
        assert_eq!(replaced(&files, "meshes\\characters\\_male\\2haattack3.kf", exists).as_deref(), Some("meshes\\animgroupoverride\\rifle\\_male\\2haattack3 v2.kf"));
    }

    /// #9842: an attack's up and down forms come from the folder of the file that plays, not
    /// from a set over or under it.
    #[test]
    fn a_replaced_attacks_forms_are_found_beside_it() {
        let paths: Vec<String> =
            ["X\\_male\\2hrAttack3 v1.9.kf", "X\\_male\\2hrAttack3Up v1.9.KF", "X\\_male\\2hrAttack3Down v2.kf", "Y\\_male\\2haAttack3 v1.kf", "Z\\_male\\2haAttack3Up v1.kf", "Z\\_male\\2hrAttack3Up v1.9.kf", "Z\\_male\\2hrAttack3Down.kf"]
                .map(String::from)
                .to_vec();
        let exists = |p: &str| paths.iter().any(|f| fnv_vfs::normalize(&format!("meshes\\{f}")) == fnv_vfs::normalize(p));
        let stock = |n: &str| ["2hrattack3", "2haattack3"].contains(&n);
        let form = |path: &str, aim| form_beside(|_| &paths, path, aim, stock, exists).map(|p| fnv_vfs::normalize(&p));
        assert_eq!(form("meshes\\X\\_male\\2hrAttack3 v1.9.KF", Aim::Up).as_deref(), Some("meshes\\x\\_male\\2hrattack3up v1.9.kf"));
        assert_eq!(form("meshes\\x\\_male\\2hrattack3 v1.9.kf", Aim::Down).as_deref(), Some("meshes\\x\\_male\\2hrattack3down v2.kf"));
        assert_eq!(form("meshes\\y\\_male\\2haattack3 v1.kf", Aim::Up), None, "another set's is not beside it");
    }

    #[test]
    fn the_files_are_published_for_the_other_clip_players_and_cleared() {
        let (mut app, _files) = crate::outfits::tests::asset_fixture();
        let npc = FormId(0x2000);
        app.world_mut().spawn((
            ActorRig {
                reference: npc.0,
                base: crate::outfits::tests::OTHER.0,
                body: crate::outfits::tests::OTHER.0,
                skeleton: "skeleton.nif".into(),
                skel: Arc::new(PreparedSkeleton::default()),
                nodes: vec![],
                base_scale: 1.0,
            },
            Locomotion::new(Arc::new(ClipSet::default()), 0.0),
        ));
        let mut script = ScriptState::over_plugins(&[]);
        script.rt.as_mut().unwrap().game.anim_folders.active.insert((npc, false), vec!["AnimGroupOverride\\M\\_male\\2haattack3.kf".into()]);
        app.insert_resource(script);
        app.init_resource::<ActorAnimFiles>();
        app.add_systems(Update, apply);
        app.update();
        assert_eq!(app.world().resource::<ActorAnimFiles>().0.get(&npc.0).map(Vec::len), Some(1));
        app.world_mut().resource_mut::<ScriptState>().rt.as_mut().unwrap().game.anim_folders.active.clear();
        app.update();
        app.update();
        assert!(app.world().resource::<ActorAnimFiles>().0.is_empty(), "no replacements left: nothing published");
    }

    #[test]
    fn refresh_anim_data_forces_npc_locomotion_stand_rebuild_one_shot() {
        let (mut app, _files) = crate::outfits::tests::asset_fixture();
        let npc = FormId(0x2000);
        let shared = Arc::new(ClipSet::default());
        let skel = Arc::new(PreparedSkeleton::default());
        let actor = app
            .world_mut()
            .spawn((
                ActorRig {
                    reference: npc.0,
                    base: crate::outfits::tests::OTHER.0,
                    body: crate::outfits::tests::OTHER.0,
                    skeleton: "skeleton.nif".into(),
                    skel,
                    nodes: vec![],
                    base_scale: 1.0,
                },
                Locomotion::new(shared.clone(), 0.0),
            ))
            .id();

        let mut script = ScriptState::over_plugins(&[]);
        // Give the NPC an active folder override so `anim_overrides` returns a non-empty list.
        script
            .rt
            .as_mut()
            .unwrap()
            .game
            .anim_folders
            .active
            .insert((npc, false), vec!["mtidle.kf".into()]);
        app.insert_resource(script);
        app.add_systems(Update, apply);

        // Frame 1: the override's clip (`mtidle.kf`, Idle) is read on the read pool, not in
        // the frame: the actor keeps the shared set meanwhile.
        app.update();
        assert!(Arc::ptr_eq(&shared, &app.world().get::<Locomotion>(actor).unwrap().stand_set()), "no replacement before its clip is read");
        // Once the read is in, the override builds a fresh ClipSet Arc.
        let mut after1 = shared.clone();
        for _ in 0..2000 {
            std::thread::sleep(std::time::Duration::from_millis(1));
            app.update();
            after1 = app.world().get::<Locomotion>(actor).unwrap().stand_set();
            if !Arc::ptr_eq(&shared, &after1) {
                break;
            }
        }
        assert!(!Arc::ptr_eq(&shared, &after1), "initial override replaces shared ClipSet once its clip is read");

        // Frame 2: unchanged paths keep the exact same Arc.
        app.update();
        let after2 = app.world().get::<Locomotion>(actor).unwrap().stand_set();
        assert!(Arc::ptr_eq(&after1, &after2), "steady state does not rebuild ClipSet");

        // Trigger RefreshAnimData on the NPC without changing the path list.
        assert_eq!(
            app.world_mut()
                .resource_mut::<ScriptState>()
                .rt
                .as_mut()
                .unwrap()
                .game
                .run_query(
                    "Begin Function {}\nSetFunctionValue (RefreshAnimData)\nEnd",
                    RunCtx { self_ref: Some(npc), ..Default::default() },
                ),
            Ok(XVal::Num(0.0))
        );
        assert!(app.world().resource::<ScriptState>().rt.as_ref().unwrap().game.anim_refresh_pending(npc));

        // Frame 3: forced refresh rebuilds the ClipSet Arc and consumes the one-shot flag.
        app.update();
        let after3 = app.world().get::<Locomotion>(actor).unwrap().stand_set();
        assert!(!Arc::ptr_eq(&after2, &after3), "RefreshAnimData forces ClipSet rebuild even with identical paths");
        assert!(!app.world().resource::<ScriptState>().rt.as_ref().unwrap().game.anim_refresh_pending(npc));

        // Frame 4: strictly one-shot.
        app.update();
        let after4 = app.world().get::<Locomotion>(actor).unwrap().stand_set();
        assert!(Arc::ptr_eq(&after3, &after4), "no spurious rebuild on following frame");
    }
}
