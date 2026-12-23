//! What `nvse_jip7` and the rules share: plain data, apart from the functions that work
//! on it (#9648).

use crate::game::Game;
use fnv_script::vm::XVal;
use fnv_sim::FormId;
use std::collections::HashMap;

/// Canonical live session view of an `AMEF` record (or `TempCloneForm` clone of one),
/// combining `SetAmmoEffectTraitNumeric` / `SetAmmoEffectTraitNumericAlt` overrides over
/// the authored ESM record (`Game::ammo_effect_traits`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AmmoEffectTraits {
    /// Authored ESM `AMEF` form (identical to the queried id when not a clone).
    pub original: FormId,
    /// 0 Damage Mod, 1 DR Mod, 2 DT Mod, 3 Spread Mod, 4 Weapon Condition Mod,
    /// 5 Fatigue Mod (plus One111 6..=9).
    pub effect_type: u8,
    /// 0 Add, 1 Multiply, 2 Subtract.
    pub operation: u8,
    pub value: f32,
}

/// One climate weather (WLST): the weather, its chance, the global that gates it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClimateWeather {
    pub weather: FormId,
    pub chance: i64,
    pub global: Option<FormId>,
}

/// What this batch keeps for the session (nothing is saved [hypothesis], except where a
/// page says so: SetDamageToArmorMaxPercent "is saved in the game" [documented], kept in
/// the session only for now).
#[derive(Debug, Default)]
pub struct Jip7State {
    /// AddAmmoEffect's and RemoveAmmoEffect's lists, by ammunition (`Game::ammo_effects`).
    pub ammo_effects: HashMap<FormId, Vec<FormId>>,
    /// ClimateAddWeatherType's and ClimateRemoveWeatherType's lists, by climate
    /// (`Game::climate_weathers`).
    pub climate_weathers: HashMap<FormId, Vec<ClimateWeather>>,
    /// SetWeatherTransitionTimeOverride's seconds (`None`: the weathers' own).
    pub weather_transition: Option<f64>,
    /// SetArmorConditionPenalty's multiplier (`None`: the default 1.0).
    pub armor_condition_penalty: Option<f64>,
    /// SetDamageToArmorMaxPercent's share (`None`: not set).
    pub damage_to_armor_max: Option<f64>,
    /// SetImpactDataTraitNumeric 13's flags as set, read back by GetImpactDataTrait 16.
    pub impact_flags: HashMap<FormId, u32>,
}

pub(crate) fn amef_type_code(label: &str) -> Option<u8> {
    Some(match label.to_ascii_lowercase().as_str() {
        "damage mod" => 0,
        "dr mod" => 1,
        "dt mod" => 2,
        "spread mod" => 3,
        "weapon condition mod" => 4,
        "fatigue mod" => 5,
        _ => return None,
    })
}

pub(crate) fn amef_op_code(label: &str) -> Option<u8> {
    Some(match label.to_ascii_lowercase().as_str() {
        "add" => 0,
        "multiply" => 1,
        "subtract" => 2,
        _ => return None,
    })
}

/// ARMO BMDT general flags: bit 3 Medium, bit 7 Heavy [the bits: xEdit ARMO]; neither
/// is Light.
pub(crate) const MEDIUM: u64 = 1 << 3;

pub(crate) const HEAVY: u64 = 1 << 7;

pub(crate) fn sound_level_code(label: &str) -> u8 {
    match label.to_ascii_lowercase().as_str() {
        "normal" => 1,
        "silent" => 2,
        _ => 0,
    }
}

impl Game<'_> {
    /// Resolve an `AMEF` form's (or `TempCloneForm` clone's) live numeric traits
    /// (`SetAmmoEffectTraitNumeric` / `SetAmmoEffectTraitNumericAlt` over authored `DATA`).
    pub fn ammo_effect_traits(&self, effect: FormId) -> Option<AmmoEffectTraits> {
        let original = self.unclone(effect);
        if self.data.sig(original) != Some(*b"AMEF") {
            return None;
        }
        let effect_type = match crate::live_reads::record_value(self, effect, "DATA", "type") {
            Some(XVal::Num(n)) if n.is_finite() && n >= 0.0 => n.trunc().min(255.0) as u8,
            Some(XVal::Str(s)) => amef_type_code(&s).unwrap_or(0),
            _ => 0,
        };
        let operation = match crate::live_reads::record_value(self, effect, "DATA", "operation") {
            Some(XVal::Num(n)) if n.is_finite() && n >= 0.0 => n.trunc().min(255.0) as u8,
            Some(XVal::Str(s)) => amef_op_code(&s).unwrap_or(0),
            _ => 0,
        };
        let value = match crate::live_reads::record_value(self, effect, "DATA", "value") {
            Some(XVal::Num(n)) if n.is_finite() && (n as f32).is_finite() => n as f32,
            _ => 0.0,
        };
        Some(AmmoEffectTraits { original, effect_type, operation, value })
    }

    /// An armour's class: 1 light, 2 medium, 3 heavy (BMDT's general flags), SetArmorClass'
    /// change first [documented: SetArmorClass's table].
    pub fn armor_class(&self, armor: FormId) -> u8 {
        let flags = self.num_field(armor, "BMDT", "general_flags") as u64;
        if flags & HEAVY != 0 {
            3
        } else if flags & MEDIUM != 0 {
            2
        } else {
            1
        }
    }

    /// SetArmorConditionPenalty's multiplier, else Stewie's Custom Armor Condition Penalty
    /// tweak (`Tweaks::armor_condition_penalty`, default 1.0) [documented: "1.0, by default";
    /// design: docs/design/tweaks.md].
    pub fn armor_condition_penalty(&self) -> f64 {
        self.other.jip7.armor_condition_penalty.unwrap_or(self.tweaks.armor_condition_penalty)
    }

    /// Effective armour DR/DT condition share: full at or above 50 %, falling by
    /// `1 - (0.5 - condition) * penalty.max(0.0) * 0.8` clamped at 0.0
    /// (`fnv_combat::condition::armor_mult_with`, whose 0.8 is the original's observed
    /// slope, #7272), reading [`Self::armor_condition_penalty`].
    pub fn armor_condition_mult(&self, condition: f32) -> f64 {
        let slope = f64::from(fnv_sim::inventory::ARMOR_CONDITION_SLOPE);
        (1.0 - (0.5 - f64::from(condition).clamp(0.0, 1.0)).max(0.0) * self.armor_condition_penalty().max(0.0) * slope).max(0.0)
    }

    /// A record's number (subrecord `sub`, then `path`), with the session's changes; 0
    /// when it has none.
    pub fn num_field(&self, f: FormId, sub: &str, path: &str) -> f64 {
        crate::live_reads::record_value(self, f, sub, path).and_then(|v| v.num().ok()).unwrap_or(0.0)
    }

    /// Resolve the effective session traits, form slots, flags, and model of an `EXPL`
    /// form (or `TempCloneForm` of one), reading `Game::field_overrides` first and
    /// falling back to the authored ESM record. Returns `None` for non-`EXPL` forms.
    pub fn explosion_traits(&self, explosion: FormId) -> Option<ExplosionTraits> {
        let original = self.unclone(explosion);
        if self.data.sig(original) != Some(*b"EXPL") {
            return None;
        }
        let f32_field = |path: &str| match crate::live_reads::record_value(self, explosion, "DATA", path) {
            Some(XVal::Num(n)) if n.is_finite() && (n as f32).is_finite() => n as f32,
            _ => 0.0,
        };
        let sound_level = match crate::live_reads::record_value(self, explosion, "DATA", "sound_level") {
            Some(XVal::Num(n)) if n.is_finite() => (n.trunc() as i64).rem_euclid(256) as u8,
            Some(XVal::Str(s)) => sound_level_code(&s),
            _ => 0,
        };
        let flags = match crate::live_reads::record_value(self, explosion, "DATA", "flags") {
            Some(XVal::Num(n)) if n.is_finite() && n >= 0.0 => n as u64 as u32,
            _ => 0,
        };
        let form_field = |sub: &str, path: &str| match crate::live_reads::record_value(self, explosion, sub, path) {
            Some(XVal::Ref(id)) if id != 0 => Some(FormId(id)),
            _ => None,
        };
        let model = match crate::live_reads::record_value(self, explosion, "MODL", "") {
            Some(XVal::Str(s)) if !s.trim().is_empty() => Some(s),
            _ => None,
        };
        Some(ExplosionTraits {
            original,
            force: f32_field("force"),
            damage: f32_field("damage"),
            radius: f32_field("radius"),
            is_radius: f32_field("is_radius"),
            radiation_level: f32_field("radiation_level"),
            radiation_dissipation_time: f32_field("radiation_dissipation_time"),
            radiation_radius: f32_field("radiation_radius"),
            sound_level,
            flags,
            light: form_field("DATA", "light"),
            sound_1: form_field("DATA", "sound_1"),
            sound_2: form_field("DATA", "sound_2"),
            impact_dataset: form_field("DATA", "impact_dataset"),
            placed_impact: form_field("INAM", ""),
            enchantment: form_field("EITM", ""),
            image_space_modifier: form_field("MNAM", ""),
            model,
        })
    }

    /// Session `SetExplosionTraitNumeric` radius override (`DATA/radius`) directly
    /// present for `explosion` (or its original when not a snapshotted clone), if any.
    pub(crate) fn explosion_radius_override(&self, explosion: FormId) -> Option<f32> {
        let original = self.unclone(explosion);
        if self.data.sig(original) != Some(*b"EXPL") {
            return None;
        }
        let key = "DATA/radius".to_string();
        match self.field_overrides.get(&(explosion, key.clone())).or_else(|| self.field_overrides.get(&(original, key))) {
            Some(XVal::Num(n)) if n.is_finite() && (*n as f32).is_finite() => Some(*n as f32),
            _ => None,
        }
    }
}

/// Canonical live session view of an `EXPL` record (or `TempCloneForm` clone of one),
/// combining `Game::field_overrides` (`SetExplosionTraitForm`, `SetExplosionFlag`,
/// `SetExplosionTraitNumeric`, `SetExplosionSound`, `SetModelPath`) over the authored
/// ESM record (`Game::explosion_traits`).
#[derive(Debug, Clone, PartialEq)]
pub struct ExplosionTraits {
    /// Authored ESM `EXPL` form (identical to the queried id when not a clone).
    pub original: FormId,
    pub force: f32,
    pub damage: f32,
    pub radius: f32,
    pub is_radius: f32,
    pub radiation_level: f32,
    pub radiation_dissipation_time: f32,
    pub radiation_radius: f32,
    pub sound_level: u8,
    pub flags: u32,
    pub light: Option<FormId>,
    pub sound_1: Option<FormId>,
    pub sound_2: Option<FormId>,
    pub impact_dataset: Option<FormId>,
    pub placed_impact: Option<FormId>,
    pub enchantment: Option<FormId>,
    pub image_space_modifier: Option<FormId>,
    pub model: Option<String>,
}
