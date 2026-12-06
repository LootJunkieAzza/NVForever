//! Script Runner save lifetimes (docs/spec-notes/ext-script-runner.md).
use super::{lambda_key, unit_lambda, FormId, Game, GameSnapshot, LAMBDA_BASE, LambdaDef, SavedLambda, Value, LAMBDA_SNAPSHOT_FORMAT, SNAPSHOT_FORMAT};
use fnv_script::vm::{XKey, XVal};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Recognize a runtime unit key. A path from a save must stay inside the runner folder.
fn runner_path(key: &str) -> Option<&str> {
    let path = key.strip_prefix("ScriptRunner\\")?.strip_suffix("|SR 0x00000000 unit 0")?;
    (!path.contains([':', '\0']) && path.split(['/', '\\']).all(|part|
        !part.is_empty() && !part.ends_with(['.', ' ']))).then_some(path)
}

impl GameSnapshot {
    /// [design] Only persisted state roots a runner handle across a load. Event tables,
    /// delayed calls and temporary JIP stores continue owning their live callbacks until
    /// the current game ends. Record-script lambda identities have a separate lifetime.
    fn runner_roots<'a>(&self, candidates: impl Iterator<Item = (u32, Option<&'a BTreeMap<u16, Value>>)>) -> HashSet<u32> {
        let mut candidates: HashMap<_, _> = candidates.collect();
        let mut live = HashSet::new();
        if candidates.is_empty() { return live; }
        let mut pending = Vec::new();
        let mut mark = |id| {
            if candidates.contains_key(&id) && live.insert(id) { pending.push(id); }
        };
        for (_, instance) in &self.instances {
            for value in instance.vars.values() { mark(value.num() as u32); }
        }
        for &number in self.sim.globals.values() { mark(number as u32); }
        for (&owner, forms) in &self.form_lists {
            mark(owner.0);
            for form in forms { mark(form.0); }
        }
        for (&owner, vars) in &self.nx.0 {
            mark(owner.0);
            for var in vars.fo.values() { mark(var.value.0); }
            for var in vars.fl.values() { mark(var.value as u32); }
            for var in vars.st.values() { mark_text(&var.value, &mut mark); }
        }
        for (&owner, vars) in &self.ext.jip.aux {
            mark(owner);
            for value in vars.values().flatten() { mark_xval(value, &mut mark); }
        }
        for (key, value) in self.ext.jip.refmaps.values().flatten() {
            mark(*key);
            mark_xval(value, &mut mark);
        }
        for map in self.ext.jip.strmaps.values() {
            for (key, value) in map.values() {
                mark_text(key, &mut mark);
                mark_xval(value, &mut mark);
            }
        }
        for (&owner, mods) in &self.jip10.extra {
            mark(owner.0);
            for value in mods.values().flat_map(|slots| slots.values()) { mark_xval(value, &mut mark); }
        }
        for text in self.ext.strings.values() { mark_text(text, &mut mark); }
        for array in self.ext.arrays.values() {
            for (key, value) in &array.entries {
                match key {
                    XKey::Num(n) => mark(*n as u32),
                    XKey::Str(s) => mark_text(s, &mut mark),
                }
                mark_xval(value, &mut mark);
            }
        }
        while let Some(id) = pending.pop() {
            if let Some(Some(locals)) = candidates.remove(&id) {
                for value in locals.values() {
                    let child = value.num() as u32;
                    if candidates.contains_key(&child) && live.insert(child) { pending.push(child); }
                }
            }
        }
        live
    }

    pub(super) fn save_lambdas(&mut self, defs: &[LambdaDef<'_>]) {
        let live = self.runner_roots(defs.iter().filter(|d| runner_path(&d.key).is_some())
            .map(|d| (d.handle, d.captured.as_ref())));
        for d in defs {
            let runner = runner_path(&d.key).is_some();
            if runner && !live.contains(&d.handle) { continue; }
            self.lambdas.push(SavedLambda {
                handle: Some(d.handle), unit: d.key.clone(), lambda: (*d.lambda).clone(), inst: d.inst,
                captured: if runner { d.captured.clone().unwrap_or_default() } else { BTreeMap::new() },
            });
        }
        self.format = match (self.retired_scene_bases.is_empty(), self.lambdas.is_empty()) {
            (true, true) => SNAPSHOT_FORMAT,
            (true, false) => LAMBDA_SNAPSHOT_FORMAT,
            (false, true) => crate::retired_scene::FORMAT,
            (false, false) => crate::retired_scene::FORMAT_WITH_LAMBDAS,
        }.into();
    }
}

// StringToRef accepts a hexadecimal ID. Numeric strings can also be converted back
// to the number accepted by Call. Only an exact handle in the candidate table counts.
fn mark_text(text: &str, mark: &mut impl FnMut(u32)) {
    let text = text.trim();
    if let Ok(id) = text.parse::<u32>() { mark(id); }
    let hex = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")).unwrap_or(text);
    if let Ok(id) = u32::from_str_radix(hex, 16) { mark(id); }
}

fn mark_xval(value: &XVal, mark: &mut impl FnMut(u32)) {
    match value {
        XVal::Ref(id) => mark(*id),
        XVal::Num(n) => mark(*n as u32),
        XVal::Str(s) => mark_text(s, mark),
        XVal::Array(_) => {}
    }
}

impl Game<'_> {
    pub(super) fn restore_lambdas(&mut self, s: &GameSnapshot) -> Result<(), String> {
        let mut handles = Vec::with_capacity(s.lambdas.len());
        let mut seen = HashSet::new();
        for (ordinal, l) in s.lambdas.iter().enumerate() {
            let handle = match l.handle {
                Some(handle) => handle,
                None => LAMBDA_BASE.checked_add(u32::try_from(ordinal).map_err(|_| "too many saved lambdas")?).ok_or("too many saved lambdas")?,
            };
            if !(LAMBDA_BASE..FormId::FIRST_DYNAMIC.0).contains(&handle) || !seen.insert(handle) || self.data.sig(FormId(handle)).is_some() {
                return Err(format!("saved lambda handle {handle:08X} is not an unambiguous runtime callable"));
            }
            handles.push(handle);
        }
        let live = s.runner_roots(handles.iter().copied().zip(&s.lambdas)
            .filter(|(_, l)| runner_path(&l.unit).is_some())
            .map(|(id, l)| (id, Some(&l.captured))));
        for (handle, l) in handles.into_iter().zip(&s.lambdas) {
            let runner = runner_path(&l.unit);
            if runner.is_some() && !live.contains(&handle) { continue; }
            self.next_lambda = self.next_lambda.max(handle + 1);
            self.lambda_slots.insert(handle, self.lambdas.len());
            // A lambda whose unit is gone (a plugin removed, a console line) keeps its place,
            // so the later ones keep their names; calling it fails.
            let unit = self.data.unit_by_key.get(&l.unit).map(|&i| &self.data.units[i]);
            // Made again after the load, it is the same lambda, but only while the unit's
            // lambda of that number is still this code: a save from before the numbering
            // reads every lambda as number 0, and an edited plugin can number other code
            // the same; those get a new ID with the current code when made.
            let matching = unit.filter(|u| unit_lambda(u, &l.lambda).is_some_and(|now| now == l.lambda));
            if let Some(u) = matching {
                self.lambda_ids.entry(lambda_key(u, &l.lambda, l.inst)).or_insert(handle);
            }
            let captured = runner.map(|_| l.captured.clone());
            self.lambdas.push(LambdaDef { handle, unit, key: l.unit.clone(), lambda: std::sync::Arc::new(l.lambda.clone()), inst: l.inst, captured });
        }
        Ok(())
    }

    pub(super) fn bind_saved_runner_units(&mut self) {
        for slot in 0..self.lambdas.len() {
            let d = &self.lambdas[slot];
            let Some(path) = runner_path(&d.key).map(str::to_owned) else { continue };
            let Ok(unit) = self.sr_unit(&path) else { continue };
            let d = &mut self.lambdas[slot];
            if unit_lambda(unit, &d.lambda).is_some_and(|now| now == *d.lambda) {
                d.unit = Some(unit);
                self.lambda_ids.entry(lambda_key(unit, &d.lambda, d.inst)).or_insert(d.handle);
            }
        }
    }
}
