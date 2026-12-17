use super::*;

#[test]
fn static_and_template_flags_follow_live_overrides() {
    for inherits in [false, true] {
        for flag in [false, true] {
            let mut f = fixture();
            let parent = FormId(0x777);
            let mut def = f.data.actors[&NPC_BASE].clone();
            def.no_low_level = flag;
            f.data.actors.insert(parent, def);
            let child = f.data.actors.get_mut(&NPC_BASE).unwrap();
            child.template = Some(parent);
            child.template_base = inherits;
            child.no_low_level = !flag;
            let mut g = game(&f);
            let source = if inherits { parent } else { NPC_BASE };
            for bits in [None, Some(0), Some(1 << 9), None] {
                g.other.acbs_flags.clear();
                if let Some(value) = bits {
                    g.other.acbs_flags.insert(source, value);
                }
                for actor in [ACTOR_A, ACTOR_B] {
                    assert_eq!(g.no_low_level_processing(actor), g.live_low_level(actor));
                    assert_eq!(
                        g.no_low_level_processing(actor),
                        bits.map_or(flag == inherits, |v| v != 0)
                    );
                }
            }
        }
    }
}

#[test]
fn created_matches_ordered_scan_across_restore_and_mutation() {
    let f = fixture();
    let mut g = game(&f);
    let check = |g: &Game| {
        let expected: Vec<_> = g
            .world
            .created()
            .filter(|(_, s)| !s.deleted() && crate::ai::is_actor_base(g.world.forms, s.base))
            .map(|(r, _)| r)
            .collect();
        assert_eq!(g.created_actors(), expected);
        assert_eq!(g.created_actors(), expected);
    };
    check(&g);
    let mut ids = Vec::new();
    for base in [NPC_BASE, HAT_PLAIN, NPC_BASE] {
        ids.push(
            g.world
                .place(base, Some(CELL_A), [0.; 3], [0.; 3], 1)
                .unwrap(),
        );
        check(&g);
    }
    let saved = g.world.snapshot();
    g.world.set_enabled(ids[0], false).unwrap();
    check(&g);
    g.world.set_deleted(ids[0], true).unwrap();
    check(&g);
    g.world.get(ids[1]).unwrap().base = NPC_BASE;
    check(&g);
    g.world = World::restore(&f.forms, &f.refs, &saved).unwrap();
    check(&g);
    g.world = World::new(&f.forms, &f.refs, SimConfig::default());
    check(&g);
}

#[test]
fn periodic_choice_matches_cold_selection_after_moves_and_package_changes() {
    let f = fixture();
    let mut warm = game(&f);
    let mut cold = game(&f);
    for step in 0..7 {
        for g in [&mut warm, &mut cold] {
            g.cfg.package_interval = Some(1.);
            g.time = step as f64 * 2.;
            match step {
                0 => {
                    g.loaded_cells.insert(CELL_A);
                }
                1 => g.extra.entry(ACTOR_B).or_default().current_package = Some(PKG),
                2 => {
                    g.loaded_cells.clear();
                }
                3 => {
                    g.loaded_cells.insert(CELL_B);
                }
                4 => {
                    g.world.get(ACTOR_A).unwrap().cell = Some(CELL_B);
                    g.moved.insert(ACTOR_A);
                }
                5 => g.extra.entry(ACTOR_B).or_default().current_package = None,
                _ => g.loaded_cells.clear(),
            }
            let expected: BTreeSet<_> = [ACTOR_A, ACTOR_B]
                .into_iter()
                .filter(|r| {
                    g.cell_of(*r).is_some_and(|c| g.loaded_cells.contains(&c))
                        || (g.extra.get(r).is_some_and(|e| e.current_package.is_some())
                            && !g.live_low_level(*r))
                })
                .collect();
            assert_eq!(g.package_actors(), expected);
        }
        cold.actor_cache = Default::default();
        warm.tick_packages();
        cold.tick_packages();
        assert_eq!(
            warm.package_scan_due.to_bits(),
            cold.package_scan_due.to_bits()
        );
        for r in [ACTOR_A, ACTOR_B] {
            let state = |g: &Game| {
                g.extra
                    .get(&r)
                    .map(|e| (e.current_package, e.package_due.map(f64::to_bits)))
            };
            assert_eq!(state(&warm), state(&cold));
        }
    }
}
