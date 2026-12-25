//! Optional cosmetic outfits on their own negotiated lane (`docs/design/cosmetic-outfits.md`,
//! feature `9876` revision `1`): what a player is drawn wearing in place of what its state
//! says it wears, which goes on deciding its disguises. A peer without the lane draws the
//! worn armour. Unreliable: sent when it changes and again every [`RESEND`], so a lost
//! packet and a player who joins late are both made good [design].

use std::time::Duration;

use crate::guard::Rate;
use crate::net::{COPIES, MAX_WORN};

/// How often the outfit is sent again while nothing changes [design].
pub const RESEND: Duration = Duration::from_secs(2);
/// The least time between two sends [design].
pub const SPACING: Duration = Duration::from_millis(250);

/// The guard's rate for a guest's packets, in copies: [`SPACING`] allows 4 a second.
pub const RATE: Rate = Rate { burst: 12.0 * COPIES as f32, per_sec: 6.0 * COPIES as f32 };

/// What a player is drawn wearing (ARMO FormIDs); nothing for what it wears.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outfit {
    pub player: u8,
    pub seq: u16,
    pub items: Vec<u32>,
}

/// `player`, `seq` (little-endian), the count, the items. `None` for more than
/// [`MAX_WORN`] items.
pub fn encode(o: &Outfit) -> Option<Vec<u8>> {
    if o.items.len() > MAX_WORN {
        return None;
    }
    let mut b = vec![o.player];
    b.extend_from_slice(&o.seq.to_le_bytes());
    b.push(o.items.len() as u8);
    for i in &o.items {
        b.extend_from_slice(&i.to_le_bytes());
    }
    Some(b)
}

/// A body as [`encode`] wrote it (`None` for any other length or too many items).
pub fn decode(b: &[u8]) -> Option<Outfit> {
    let (&[player, s0, s1, n], items) = b.split_first_chunk::<4>()?;
    if usize::from(n) > MAX_WORN || items.len() != usize::from(n) * 4 {
        return None;
    }
    let items = items.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect();
    Some(Outfit { player, seq: u16::from_le_bytes([s0, s1]), items })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_bounds() {
        for n in [0, 1, MAX_WORN] {
            let o = Outfit { player: 3, seq: 0xABCD, items: (0..n as u32).map(|i| 0x0100_0000 + i).collect() };
            let bytes = encode(&o).unwrap();
            assert_eq!(decode(&bytes), Some(o));
            assert!(decode(&bytes[..bytes.len() - 1]).is_none());
            assert!(decode(&[&bytes[..], &[0]].concat()).is_none());
        }
        assert!(encode(&Outfit { player: 1, seq: 0, items: vec![1; MAX_WORN + 1] }).is_none());
        let mut over = vec![1, 0, 0, MAX_WORN as u8 + 1];
        over.resize(4 + 4 * (MAX_WORN + 1), 0);
        assert!(decode(&over).is_none());
    }
}
