use super::{is_actor_base, Game};
use fnv_sim::FormId;
use std::collections::{BTreeSet, HashMap};
use std::sync::MutexGuard;

#[derive(Default)]
pub(crate) struct ActorCache {
    stores: Option<(usize, usize, usize)>,
    flags: HashMap<FormId, Option<bool>>,
    created: Option<(u64, u64, Vec<FormId>)>,
    packages: Option<Packages>,
}

struct Packages {
    revision: (u64, u64, u64),
    loaded: BTreeSet<FormId>,
    moved: BTreeSet<FormId>,
    running: Vec<FormId>,
    stable: Vec<FormId>,
    variable: Vec<FormId>,
}

impl<'a> Game<'a> {
    fn actors_cache(&self) -> MutexGuard<'_, ActorCache> {
        let mut cache = self.actor_cache.lock().unwrap_or_else(|e| e.into_inner());
        // Store identities only. Game keeps the borrowed stores alive.
        let stores = (
            std::ptr::from_ref(self.data).addr(),
            std::ptr::from_ref(self.world.forms).addr(),
            std::ptr::from_ref(self.world.placed).addr(),
        );
        if cache.stores != Some(stores) {
            *cache = ActorCache {
                stores: Some(stores),
                ..Default::default()
            };
        }
        cache
    }

    // [design] Only an entirely authored NPC/creature chain is independent
    // of pick seed, level, zone and edited lists. Match walk_template_chain's cap.
    pub(crate) fn static_low_level(&self, actor: FormId) -> Option<bool> {
        if !self.other.acbs_flags.is_empty() || self.data.actor_cache_overlay_active() {
            return None;
        }
        let base = crate::functions::base_of(self, actor)?;
        *self.actors_cache().flags.entry(base).or_insert_with(|| {
            let mut def = self.data.actors.get(&base)?;
            for _ in 0..crate::templates::MAX_DEPTH {
                let Some(next) = def.template.filter(|_| def.template_base) else {
                    break;
                };
                def = self.data.actors.get(&next)?;
            }
            Some(def.no_low_level)
        })
    }

    pub(super) fn cached_created(&self) -> Vec<FormId> {
        if self.world.forms.actor_cache_overlay_active() {
            return self.scan_created();
        }
        let (epoch, _, revision) = self.world.reference_revisions();
        let mut cache = self.actors_cache();
        if let Some((e, r, ids)) = &cache.created {
            if (*e, *r) == (epoch, revision) {
                return ids.clone();
            }
        }
        let ids = self.scan_created();
        cache.created = Some((epoch, revision, ids.clone()));
        ids
    }

    pub(super) fn package_candidates(&self) -> Vec<FormId> {
        // Compare exact membership including pending dirty entries. A changed
        // package ID on a still-running actor does not change eligibility.
        let running = self.running_package_actors();
        let revision = self.world.reference_revisions();
        let reusable = self.temp_refs.is_empty()
            && self.other.acbs_flags.is_empty()
            && !self.data.actor_cache_overlay_active()
            && !self.world.forms.actor_cache_overlay_active();
        if reusable {
            let cache = self.actors_cache();
            if let Some(p) = &cache.packages {
                if p.revision == revision
                    && p.loaded == self.loaded_cells
                    && p.moved == self.moved
                    && p.running == running
                {
                    let mut ids = p.stable.clone();
                    ids.extend(
                        p.variable
                            .iter()
                            .copied()
                            .filter(|&r| !self.live_low_level(r)),
                    );
                    if !p.variable.is_empty() {
                        ids.sort_unstable();
                    }
                    return ids;
                }
            }
        }

        let mut out = self.loaded_package_actors();
        let mut variable = Vec::new();
        for &r in &running {
            if out.contains(&r) {
                continue;
            }
            let placed = self
                .world
                .placed
                .get(r)
                .is_some_and(|p| matches!(&p.sig, b"ACHR" | b"ACRE"));
            if !placed
                && !(r >= FormId::FIRST_DYNAMIC
                    && self
                        .world
                        .peek(r)
                        .is_some_and(|s| !s.deleted() && is_actor_base(self.world.forms, s.base)))
            {
                continue;
            }
            // #7046, #7417: running actors remain covered outside loaded
            // cells unless No Low Level Processing applies.
            if self
                .cell_of(r)
                .is_some_and(|c| !self.loaded_cells.contains(&c))
            {
                match self.static_low_level(r) {
                    Some(true) => continue,
                    None => {
                        variable.push(r);
                        continue;
                    }
                    Some(false) => {}
                }
            }
            out.insert(r);
        }
        if reusable {
            self.actors_cache().packages = Some(Packages {
                revision,
                loaded: self.loaded_cells.clone(),
                moved: self.moved.clone(),
                running,
                stable: out.iter().copied().collect(),
                variable: variable.clone(),
            });
        }
        out.extend(variable.into_iter().filter(|&r| !self.live_low_level(r)));
        out.into_iter().collect()
    }
}
