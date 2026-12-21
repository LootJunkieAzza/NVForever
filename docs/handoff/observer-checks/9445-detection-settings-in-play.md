# Which values of the detection settings does the original play with?

Priority: P2
Needs: the original with the console and the vanilla load order (then the owner's load
order, if it differs); no particular save; the console's output written down
Spec: #9445, [detection.md](../../design/detection.md) §6 (captures to tune against)

Ours: `Settings::read` takes each of these from the load order's GMST when present and
falls back to our defaults otherwise [documented: `crates/fnv-game/src/detection.rs`
`Settings::default` and `Settings::read`]: `fSneakMaxDistance` 2500,
`fSneakExteriorDistanceMult` 2, `fSneakDistanceAttenuationExponent` 2,
`fSneakSoundsMult` 1.6, `fSneakSoundLosMult` 0.1, and `iSoundLevelLoud` / `Normal` /
`Silent`. Which of them the masters set and which only the game's built-in values hold
is not checked. Per the charter (AGENTS.md), nothing is read out of the binary and no
bulk dump of the built-in values is taken: only a value read one setting at a time in the
running game counts.

**In the original**: for each setting above, print its value in the console one at a time
(`GetGameSetting <name>`, as observer-checks.md already uses it) and write it down.
Report each value, and whether the load order sets it.

**In NVForever**: `fnvtool actor detect` prints the settings it measures with (its
`settings` field) for the same load order; compare them value for value.
