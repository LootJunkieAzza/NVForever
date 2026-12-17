//! Global (load-order) FormIDs.
//!
//! Every FormID inside `fnv-sim` is *global*: its top byte is the load-order index of
//! the plugin that owns the form, as produced by [`fnv_esm::LoadOrder::to_global`].
//! File-local FormIDs never leave the loaders (`forms`, `refs`).

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::hash::{BuildHasherDefault, Hasher};
use std::str::FromStr;

/// Fast non-cryptographic hasher for 32-bit [`FormId`] keys in read-heavy runtime lookup
/// tables (`World::refs`, effect indexes), avoiding SipHash overhead on hot per-frame queries [design].
#[derive(Default)]
pub struct FastFormIdHasher(u64);

impl Hasher for FastFormIdHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        const K: u64 = 0x517C_C1B7_2722_0A95;
        // Mix slice length first so leading-zero slices (`&[]`, `&[0]`, `&[0, 0]`, ...)
        // and distinct write boundaries never trivially collide.
        let mut h = (self.0.rotate_left(5) ^ (bytes.len() as u64).wrapping_add(1)).wrapping_mul(K);
        let (chunks, remainder) = bytes.as_chunks::<8>();
        for chunk in chunks {
            let word = u64::from_le_bytes(*chunk);
            h = (h.rotate_left(5) ^ word).wrapping_mul(K);
        }
        for &b in remainder {
            h = (h.rotate_left(5) ^ (b as u64)).wrapping_mul(K);
        }
        self.0 = h;
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        // Single-multiply fast path for single `FormId(u32)` keys while accumulating
        // state across multi-word inputs (e.g. tuples of `FormId`).
        let x = (self.0.rotate_left(5) ^ (i as u64).wrapping_add(1)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        self.0 = x ^ (x >> 32);
    }
}

/// [`HashMap`] keyed by [`FormId`] with [`FastFormIdHasher`].
pub type FormMap<V> = HashMap<FormId, V, BuildHasherDefault<FastFormIdHasher>>;
/// [`HashSet`] of [`FormId`] with [`FastFormIdHasher`].
pub type FormSet = HashSet<FormId, BuildHasherDefault<FastFormIdHasher>>;

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FormId(pub u32);

impl FormId {
    /// The player's placed reference. [hypothesis: 4,566 FormID fields in the masters
    /// point at 0x14, docs/design/layer1.md §2.4; checked by `fnvtool sim forms`]
    pub const PLAYER_REF: FormId = FormId(0x14);
    /// The player's base NPC_ record. [hypothesis; checked by `fnvtool sim forms`]
    pub const PLAYER_BASE: FormId = FormId(0x7);
    /// First FormID handed out to references created at run time (`PlaceAtMe`, dropped
    /// items). The 0xFF load-order slot is never used by a plugin (at most 255 load,
    /// indices 0x00–0xFE). [hypothesis: the original engine uses the same slot for
    /// created forms; to be confirmed by a savegame or xNVSE capture]
    pub const FIRST_DYNAMIC: FormId = FormId(0xFF00_0000);

    pub fn plugin_index(self) -> u8 {
        (self.0 >> 24) as u8
    }

    pub fn is_dynamic(self) -> bool {
        self.0 >= Self::FIRST_DYNAMIC.0
    }
}

impl fmt::Display for FormId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "0x{:08X}", self.0)
    }
}

impl fmt::Debug for FormId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("not a hex FormID: {0:?}")]
pub struct BadFormId(pub String);

impl FromStr for FormId {
    type Err = BadFormId;
    fn from_str(s: &str) -> Result<FormId, BadFormId> {
        let hex = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")).unwrap_or(s);
        if hex.is_empty() || hex.len() > 8 {
            return Err(BadFormId(s.to_string()));
        }
        u32::from_str_radix(hex, 16).map(FormId).map_err(|_| BadFormId(s.to_string()))
    }
}

impl Serialize for FormId {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for FormId {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<FormId, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_forms() {
        assert_eq!("0x0001F4A2".parse::<FormId>().unwrap(), FormId(0x1F4A2));
        assert_eq!("1f4a2".parse::<FormId>().unwrap(), FormId(0x1F4A2));
        assert!("".parse::<FormId>().is_err());
        assert!("0x123456789".parse::<FormId>().is_err());
        assert!("zz".parse::<FormId>().is_err());
        assert_eq!(FormId(0x14).to_string(), "0x00000014");
        let j = serde_json::to_string(&FormId(0xFF000001)).unwrap();
        assert_eq!(j, "\"0xFF000001\"");
        assert_eq!(serde_json::from_str::<FormId>(&j).unwrap(), FormId(0xFF000001));
        assert!(FormId(0xFF000001).is_dynamic());
        assert!(!FormId(0xFE000001).is_dynamic());
    }

    #[test]
    fn fast_form_id_hasher_map_and_set_roundtrip() {
        let ids = [
            FormId(0),
            FormId::PLAYER_BASE,
            FormId::PLAYER_REF,
            FormId(0x0001_2345),
            FormId(0x0101_2345),
            FormId(0xFEFF_FFFF),
            FormId::FIRST_DYNAMIC,
            FormId(u32::MAX),
        ];
        let mut map: FormMap<usize> = FormMap::default();
        let mut set: FormSet = FormSet::default();
        for (idx, &id) in ids.iter().enumerate() {
            assert!(map.insert(id, idx).is_none());
            assert!(set.insert(id));
        }
        assert_eq!(map.len(), ids.len());
        assert_eq!(set.len(), ids.len());
        for (idx, &id) in ids.iter().enumerate() {
            assert_eq!(map.get(&id), Some(&idx));
            assert!(set.contains(&id));
        }
        assert_eq!(map.remove(&FormId::PLAYER_REF), Some(2));
        assert!(!map.contains_key(&FormId::PLAYER_REF));
        assert!(set.remove(&FormId::PLAYER_REF));
        assert!(!set.contains(&FormId::PLAYER_REF));
    }

    #[test]
    fn fast_form_id_hasher_multiword_and_leading_zero_slices_do_not_collide() {
        let hash_u32s = |words: &[u32]| -> u64 {
            let mut h = FastFormIdHasher::default();
            for &w in words {
                h.write_u32(w);
            }
            h.finish()
        };
        let multiword_cases: [&[u32]; 8] = [
            &[0],
            &[1],
            &[0, 0],
            &[0, 1],
            &[1, 0],
            &[1, 1],
            &[0x0001_2345, 0x0006_789A],
            &[0x0006_789A, 0x0001_2345],
        ];
        let mut seen = HashSet::new();
        for words in multiword_cases {
            assert!(seen.insert(hash_u32s(words)), "multiword collision for {words:?}");
        }

        // Tuple key roundtrip verifies multi-word accumulation inside HashMap.
        let mut pair_map: HashMap<(FormId, FormId), usize, BuildHasherDefault<FastFormIdHasher>> =
            HashMap::default();
        let pairs = [
            (FormId(0), FormId(0)),
            (FormId(0), FormId(1)),
            (FormId(1), FormId(0)),
            (FormId(1), FormId(1)),
            (FormId(0x14), FormId(0xFF00_0001)),
            (FormId(0xFF00_0001), FormId(0x14)),
        ];
        for (idx, &pair) in pairs.iter().enumerate() {
            assert!(pair_map.insert(pair, idx).is_none());
        }
        for (idx, &pair) in pairs.iter().enumerate() {
            assert_eq!(pair_map.get(&pair), Some(&idx));
        }

        // Leading-zero and differing-length byte slices must not collide.
        let hash_bytes = |bytes: &[u8]| -> u64 {
            let mut h = FastFormIdHasher::default();
            h.write(bytes);
            h.finish()
        };
        let byte_cases: [&[u8]; 10] = [
            &[],
            &[0],
            &[0, 0],
            &[0, 0, 0],
            &[1],
            &[0, 1],
            &[0, 0, 1],
            &[0; 8],
            &[0; 9],
            &[0; 16],
        ];
        let mut seen_bytes = HashSet::new();
        for slice in byte_cases {
            assert!(seen_bytes.insert(hash_bytes(slice)), "byte-slice collision for {slice:?}");
        }

        // Distinct write boundaries must also mix differently.
        let mut split = FastFormIdHasher::default();
        split.write(&[1]);
        split.write(&[2]);
        assert_ne!(split.finish(), hash_bytes(&[1, 2]));
    }
}
