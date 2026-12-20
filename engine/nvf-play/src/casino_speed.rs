//! The Tweaks tab's Casino Speed: how fast blackjack, roulette and the slots play out
//! (cards, wheel, reels and the pauses between them). Only the presentation's timing is
//! scaled; the games' outcomes and the numbers peers agree on are not. Each player's own
//! setting drives only their own screen, so nothing of it goes over the wire.

/// How much faster than the original's pace the casino games run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CasinoSpeed {
    #[default]
    X1,
    X1_5,
    X2,
    X3,
}

impl CasinoSpeed {
    /// The choices, slowest first (the settings row lists them in this order).
    pub const ALL: [CasinoSpeed; 4] = [CasinoSpeed::X1, CasinoSpeed::X1_5, CasinoSpeed::X2, CasinoSpeed::X3];

    /// The choice's name as the settings row and `NVForever.ini` have it.
    pub fn name(self) -> &'static str {
        match self {
            CasinoSpeed::X1 => "1x",
            CasinoSpeed::X1_5 => "1.5x",
            CasinoSpeed::X2 => "2x",
            CasinoSpeed::X3 => "3x",
        }
    }

    /// How many times faster than the original: 1, 1.5, 2 or 3.
    pub fn factor(self) -> f32 {
        match self {
            CasinoSpeed::X1 => 1.0,
            CasinoSpeed::X1_5 => 1.5,
            CasinoSpeed::X2 => 2.0,
            CasinoSpeed::X3 => 3.0,
        }
    }

    /// A duration of the original's pace as it takes at this speed, seconds.
    pub fn scale(self, seconds: f32) -> f32 {
        seconds / self.factor()
    }

    /// Seconds of the original's pace that have passed in `elapsed` real seconds (the
    /// clock the animations are played by).
    pub fn clock(self, elapsed: f32) -> f32 {
        elapsed * self.factor()
    }

    /// The choice at `i` in [`CasinoSpeed::ALL`] (the last when beyond it).
    pub fn from_index(i: usize) -> CasinoSpeed {
        Self::ALL[i.min(Self::ALL.len() - 1)]
    }

    /// The choice named `name` ("1x", "1.5x", "2x" or "3x").
    pub fn parse(name: &str) -> Option<CasinoSpeed> {
        Self::ALL.into_iter().find(|s| s.name().eq_ignore_ascii_case(name.trim()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_is_the_original_pace_and_each_choice_scales_durations() {
        assert_eq!(CasinoSpeed::default(), CasinoSpeed::X1);
        assert_eq!(CasinoSpeed::default().scale(9.5), 9.5);
        assert_eq!(CasinoSpeed::default().clock(2.5), 2.5);
        assert_eq!(CasinoSpeed::X1_5.scale(3.0), 2.0);
        assert_eq!(CasinoSpeed::X2.scale(3.0), 1.5);
        assert_eq!(CasinoSpeed::X3.scale(3.0), 1.0);
        for s in CasinoSpeed::ALL {
            // What the clock counts in the scaled duration is the original's duration.
            assert!((s.clock(s.scale(4.0)) - 4.0).abs() < 1e-5, "{s:?}");
        }
    }

    #[test]
    fn the_choices_parse_by_name_and_by_index() {
        for (i, s) in CasinoSpeed::ALL.into_iter().enumerate() {
            assert_eq!(CasinoSpeed::parse(s.name()), Some(s));
            assert_eq!(CasinoSpeed::from_index(i), s);
        }
        assert_eq!(CasinoSpeed::parse(" 1.5X "), Some(CasinoSpeed::X1_5));
        assert_eq!(CasinoSpeed::parse("4x"), None);
        assert_eq!(CasinoSpeed::from_index(99), CasinoSpeed::X3);
    }
}
