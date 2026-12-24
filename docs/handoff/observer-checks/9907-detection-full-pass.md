# Does every term of the detection formula hold, and what makes a detector search or fight?

Priority: P1
Needs: the save `nvfairport`, xNVSE and JIP LN NVSE, the vanilla load order, unattended
Spec: #9907, [actor-behaviour.md](../../spec-notes/actor-behaviour.md) §2.1 to §2.3 (§2.1b
lists what is confirmed so far), [detection.md](../../design/detection.md)

Ours: the formula of §2.1, from the G.E.C.K. wiki, for the player and for NPCs alike
[documented; the terms not confirmed are in §2.1b]. A hostile that detects its target
fights it, unless the target is cloaked and the hostile knew nothing of it [design, #9149].

## Run

```
python tools/capture/jobs/make_detection_jobs.py -o C:/fnv-private/capture/detection
python tools/capture/capture_run.py --game "<FNV folder>" --save nvfairport C:/fnv-private/capture/detection/<job>.steps.json -o C:/fnv-private/capture/run.json
python tools/capture/detection_fit.py report C:/fnv-private/capture/out/<job>.<time>.jsonl
python tools/capture/detection_fit.py watch  C:/fnv-private/capture/out/<job>.<time>.jsonl
```

One job a launch: each changes the world and `det_10_settings` the game settings. **Run
`det_02_view_cone` first and alone** (2 min): the scripts compile in NVForever but have not
run in the original. Go on when it reports no failed step and its samples show the target
sneaking in the sneaking trials. Then every job three times; a rule rests on what all three
show. All twelve take about 1 h 25 min a round, loading not counted.

## The jobs

| Job | What varies | Target | In a fight | Min |
|---|---|---|---|---|
| `det_01_distance` | 50 to 5,200 units, front and back, standing and sneaking | player, NPC | no | 4 |
| `det_02_view_cone` | 0 to 180° both sides, fine about 95° | player | no | 2 |
| `det_03_interior_wall` | indoors, back turned, behind a wall by Sneak, moving behind it | player | no | 2 |
| `det_04_sneak_levels` | Sneak 0 to 100 and over, Perception, both levels, armour class | player, NPC (its level) | no | 2 |
| `det_05_light` | five light levels, a cave, the Pip-Boy light, Night Eye | player, NPC | no | 5 |
| `det_06_movement` | still, walk, run × standing, sneaking × bare, heavy armour × seen, heard | player, NPC | no | 3 |
| `det_07_sounds` | noise events 10, 50, 100 and two guns, at 500, 1,500 and 3,000 units | player, NPC | may start one | 5 |
| `det_08_cloak` | Chameleon 1 and 50, Invisibility, a real Stealth Boy × standing, sneaking, walking, running | player, NPC | no | 4 |
| `det_09_states` | calm, alerted, fighting the target, fighting another × lit, dark, cloaked × standing, sneaking | player, NPC | both | 9 |
| `det_10_settings` | each of 25 settings changed alone and put back | player | two of them | 7 |
| `det_11_reaction` | an unaware hostile for 20 s: seen or heard, cloaked or not, still, walking, running | player, NPC | does one start | 28 |
| `det_12_cloak_in_a_fight` | the target sneaks or cloaks 8 s into a fight | player, NPC | yes | 11 |

In the NPC trials the player is out of it: `tdetect`, and held 2,000 units above the spot.

## What settles what

1. **A term holds** when its trials agree with `report` within 1. A trial that differs is a
   finding: say which term, and look at `det_10_settings` for whether the setting moves it.
2. **`det_10_settings` is the test of cause.** A setting that moves nothing where the formula
   says it should is not used the way we think. fSneakSeenMin and fDetectionViewCone show
   whether the original has them at all (#7365): `report` does not model these two, nor
   fSneakNoticedMin; compare `detected`, `level` and `los` before and while changed.
3. **Is the cloak rule a cloak rule?** In `det_11_reaction`, take the uncloaked target that
   runs behind the hostile's back (`view=back`, `cloak0`), before the hostile turns round.
   - Detected and a fight at once: the reaction depends on the cloak, as ours has it.
   - Detected and no fight until the hostile sees it: the rule is that hearing alone starts
     no fight. Ours is then to be replaced by that rule, without a special case for cloaks.
4. **NPCs as targets:** the same trial with `target=player` and `target=B` must give the same
   value. If not, the formula treats the player apart.
5. **A cloak put on in a fight** (`det_12`): how long the hostile keeps the target. The
   original ended the fight in 1 to 2 s with the player standing still [observed: p53d].

Report for each job the lines of `report` that differ, the lines of `watch`, and any failed
step.

## Not in the jobs

- A sleeping detector (fSneakSleepBonus): needs an NPC known to be in bed in the save.
- The Silent Running perk, a silenced and a Loud gun: their FormIDs are to be looked up with
  `fnvtool`; the level of the Hunting Shotgun in `det_07_sounds` too.
- Creatures, as detectors and as targets (their sound level, #9907 leaves them open), and
  companions, who take over the player's sneaking.
- Shade outdoors (detection.md §3), a long interior out to 2,500 units, glass and fences.
- Bumping into the detector, bodies found, a shot that hits: 9149-stealth-boy-walk-and-distance,
  9445-gunfire-at-range, 9445-hit-from-range.
