# Turret death: a killed turret blows up and is gone

Status: built 2026-12-14 (issue #8149, branch `claude/turret-death-8149`). Sources: the
owner's report of the original (#8149, quoted as **[observed: owner]**), the body part data
already read for dismemberment ([dismemberment.md](dismemberment.md) §2.2, §2.6,
`fnvtool esm decode` of FalloutNV.esm), the CREA layout (`schemas/fnv/gameplay.json`, xEdit)
and the earlier surveys of the masters' creatures ([actor-flags.md](actor-flags.md) §11,
[packages.md](packages.md) §7.1b). This session had no game data: nothing below was read from
the masters for this note; what is tagged [observed] was read before and is cited.

## 1. What the original does [observed: owner, 2026-12-14, #8149]

A killed turret, ceiling or floor (HELIOS One, the Fort's bunker Mark IV), explodes with an
explosion effect and robot debris and disappears. It does not fall or ragdoll as a body.
Before this note NVForever let it die as any actor: it fell, ragdolled and stayed as a corpse.

Not known: whether anything is left to search, whether the explosion depends on the weapon
(its On Hit) or the attacker's perks, and how many pieces of debris fly (observer check
8149-turret-death).

## 2. What the data says

- **Ceiling turrets.** Their body part data (`TurretCeilingBodyPartData`, 0xA6452) has a
  torso, the "Hull", flagged Explodable and Absolute with an explode chance of 100 %
  [observed: dismemberment.md §2.2], whose explosion is the robots' `LimbExplosionRobot`
  (0xBB636, `Effects\ExplosionRobotLimb01.NIF`) and whose debris is `RobotGoreBits01`
  (0xB8FF4) [observed: §2.6]. The record holds more than that one part
  [observed in code: `nvf_play::dismember` tests name the turret among the multi-part
  Absolute torsos], so the single-part rule that explodes a crow on any kill (§4.2, #3435)
  does not take it, and the ordinary rule explodes a torso only with Bloody Mess (§4.2). So
  the dismemberment rules alone explain the report: without Bloody Mess the ceiling turret
  never exploded here.
- **Floor turrets.** Their body part data has no part that can be severed or explode
  [observed: §2.6]: no explosion or debris is named for them anywhere this note could read.
- **The creature record.** The schema's CREA layout names no death-explosion field: besides
  the editor ID, name, model and script, it lists the actor effects, unarmed attack, ACBS,
  factions, death item (`INAM`), voice, template, AI data, packages, DATA, attack reach,
  combat style, body part data (`PNAM`), turning speed, base scale, foot weight, impact
  material (`NAM4`), sound level (`NAM5`), sounds, impact data set (`CNAM`), melee list
  (`LNAM`) and animations [documented: `schemas/fnv/gameplay.json` CREA, from xEdit]. No
  ACBS flag names a death explosion or "no ragdoll" (bit 21 is Allow PC Dialogue, bit 23
  Immobile, bit 26 No Knockdowns, bit 27 Not Pushable) [documented: same]. Whether the
  turrets' records carry destruction data (`DEST`, which the schema does not list for CREA)
  was not checked [hypothesis: observer check 8149-turret-death, the data step].
- **Destruction data on the creature (read 2026-12-19, batch o46).** The turrets' CREA
  records carry destruction data, the same `DEST`/`DSTD` subrecords destructible objects
  have ([destruction-stages.md](destruction-stages.md)) [observed: FalloutNV.esm, read with a
  plain record walk and `fnvtool esm decode --formid 0007B23B` / `000A84B8`; `fnvtool esm
  survey`: 55 CREA with `DEST`, 52 with `DSTD`]. Every turret has one stage at 0 % health,
  flagged Disable (stage flag 2), naming an explosion and a debris with a count; the `DEST`
  health equals the creature's DATA health:
  - ceiling turrets (`CrTurretCeiling01`-`03`, `RobcoTurretCeiling`, `L38TurretCeiling01`,
    `V34TurretCeiling01`): `EyebotExplosion` (0x7078A, "Eyebot Death Explosion") and 3
    `RobotGoreBits01` (0xB8FF4);
  - floor turrets Mark II and IV (`CrTurret01`, `CrTurret02`, `RCTurret01`, Hoover Dam's
    `VHDNCRTurret01`-`03`): the same explosion, 3 pieces; Mark VI and up (`CrTurret03`,
    `SVFloorTurret`, `FFEnclaveCampTurret`, `CampSearchlightTurret` and the `DLC03…` Mark
    VI-VIII): the same explosion, 5 pieces; `NVCrTurret03Steel` (Hidden Valley):
    `HVTurretExplosion` (0xCDA77, "Turret Explosion"), 5 pieces;
  - three Brotherhood/Outcast/Enclave Mark IVs (`CrTurret02Steel`/`Outcast`/`Enclave`) have
    the `DEST` header and no stage.
  The other creatures with destruction data: eyebots (`CrEyebotEnclave`, `CrEyebotCombat`,
  `SSHQEyebot` and the Enclave patrol eyebots: the same explosion, 3 pieces, Disable), the
  penthouse computer (`NVCRPenthousemaincomputer`) and Festus (same), ravens and CRVoid
  (no explosion, 3 `GoreBits01`, Disable), the Vault 22 spore plant (`BloatFlyExplosion`, 5
  `InsectGoreBits01`, no Disable) and `DeadEyebotEnclave` (an explosion, no debris, no
  Disable). Old World Blues' and Lonesome Road's turrets carry it too [observed: their .esm
  files]; Dead Money, Honest Hearts and Gun Runners' Arsenal add no creature with it.
  None of the turret creatures has a script (no `SCRI`) [observed: the same decode], so the
  data's own way is the destruction stage, not a script.
- **Scripts.** Whether the turrets' own scripts (an OnDeath placing an explosion, a Disable)
  do it is not read [hypothesis: the likeliest place in the data left unread; observer check
  8149-turret-death asks for `fnvtool script decompile` of them first].

So the data read so far gives the ceiling turret's explosion and debris but not the rule that
sets them off on every death, and gives a floor turret nothing. The rule below is ours, made
to match the report.

## 3. The rule (NVForever)

1. **Which actors** [hypothesis]: a creature of type Robot (CREA `DATA` type 6
   [documented: xEdit wbCreatureTypeEnum]) flagged Immobile (ACBS bit 23) that carries a
   weapon (in its inventory, or before it has one its base's items, a leveled item list
   counting as a weapon; the same test as `Game::is_fixture`'s). In the masters the Immobile
   creatures are the turrets, Mr. House's screens and chamber, Yes Man's mainframe, the
   penthouse computer, Festus, the spore plants and CRVoid [observed: packages.md §7.1b]; of these the turrets
   carry their guns and the screens, the chamber and Festus are unarmed [observed:
   actor-flags.md §11, the `fixtures_data` test]. The spore plants are not robots
   [hypothesis: their DATA type was not read here]. Robots that move (Mr. Gutsy, protectrons,
   eyebots, sentry bots) are untouched and keep the dismemberment rules. The masters test
   `turret_death_data` checks the rule against the data where the data is (every placed actor
   it takes has a turret base).
2. **When**: at the death, whatever killed it (a hit, KillActor, killall, an effect)
   [hypothesis: the report does not say how the turrets were killed]. The game asks the
   engine at once (`CombatRequest::BlowUp`, `fnv_game::turret_death`); OnDeath, death items,
   kill counts and karma go on as for any death.
3. **The explosion and debris**: its body part data's explodable torso (location 0) when it
   has one, with that part's explosion, debris and debris count [observed: the data names
   them, §2]; else the robots' `LimbExplosionRobot` and 4 pieces of `RobotGoreBits01`, found
   by Editor ID [hypothesis: the count is ours, as most of people's exploding parts throw;
   the floor turret's explosion is not named by the data] (`fnv_combat::dismember::
   death_blast`). They go off at the middle of its drawn body parts, else at its reference's
   spot [design: a ceiling turret hangs below its spot]. The blast's source is the turret,
   with no weapon, so it rolls no dismemberment on anyone (dismemberment.md §4.2).
4. **No dismemberment roll** for a dead turret's hits: its parts are not rolled
   (`nvf_play::dismember`), so the torso's explosion is not thrown twice [design].
5. **Removed**: the turret is then disabled as a script's plain Disable would (no fade), so no
   ragdoll is built and nothing is left to search; what it carried goes with it
   [hypothesis: observer check 8149-turret-death step 3]. It drops no weapon on death
   (`death_drops` passes it over) [hypothesis: same]. It stays dead (GetDead 1) and keeps
   its time of death, which a script's Disable clears [design].
6. **Debris stays**: the pieces belong to nobody (the crosshair names none and none opens an
   inventory) and stay after the turret is gone, until their cell unloads or the 64-piece
   limit takes them (dismemberment.md §6) [design; documented for debris: GECK wiki Debris].

Log: `turret death: <name> <id> blows up on death (an Immobile robot with a weapon)` at the
death, then `turret death: <name> <id> blew up: explosion <id>, <n> pieces of debris <id>
(from its body part data | the robot kind); removed` and `turret death: <id> throws <n>
debris pieces of <id> …` as the pieces fly.

## 4. Checks

Unit tests: `fnv_combat::dismember::tests::a_turret_blows_up_with_its_torso_or_the_robot_kind`;
fnv-game `turret_death` (which actors, the request, the removal) and `turret_death_data`
(the masters, with the game data). Smoke: `turret-death-ceiling` (HELIOS One) and
`turret-death-floor` (a `CrTurret01` placed in Goodsprings, killed by `killall`).

## 5. Open

- Answered in part 2026-12-19 (observer check 8149-turret-death, capture job
  o46d_turret_death_8149) [observed]: the explosion and the removal are the creature's own
  destruction stage (§2), not a script; a scripted death (`DamageAV Health`, `Kill`)
  does **not** set it off in the original: the turret stays standing, dead and enabled.
  Rule 2's "whatever killed it" differs for script deaths. The rule should give way to the
  data's stage (its explosion, debris count and Disable flag), set off by weapon damage
  [hypothesis: a weapon hit was not landed in the capture; observer check 8149 steps 1-4].
- Old World Blues' and Lonesome Road's turrets carry the same stage; Dead Money, Honest
  Hearts and Gun Runners' Arsenal add none (§2).
