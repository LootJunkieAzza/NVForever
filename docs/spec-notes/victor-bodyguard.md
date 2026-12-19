# Victor comes to the player's fights near Goodsprings (VES01VictorGSMyBodyguard)

Issue #8456: a player's report had Goodsprings' Victor dead in WastelandNV cell -13,1 (the
radscorpion ground east of Goodsprings), 770 units from the player, with the Dialogue
package `VES01VictorGSTalkToPCPackage` as his package and VMQ01 at stage 10. This note
says what the data has him do there, what NVForever does with it, and what only the
original can answer. No engine rule changed: nothing NVForever does here was found to go
against the data.

All of §1-§3 is [observed: FalloutNV.esm, `fnvtool esm decode`, `fnvtool script decompile`,
`fnvtool dialogue lines`, `fnvtool world refs`], unless tagged otherwise.

## 1. The records

- **GSVictorRef** 0x001073E8 (ACRE, base CREA `Victor` 0x00103DFD, persistent, placed at
  (-72314, -5999, 8312) in Goodsprings). ACBS level 7, flags Walks and Allow PC Dialogue,
  not Essential; template `VSecuritronMk1TEMPLATE` 0x00158646 for Stats, Actor Effect List
  and Inventory. DATA of the template: health 120, damage 20. Abilities (SPLO, the same
  three on both records): `SecuritronDT` 0x0012B891 (Damage Threshold 20), `RadImmunity`
  0x00060C16 (Rad Resistance 100), `PoisonImmunity` 0x0007D4F3 (Poison Resistance 100).
  AIDT Aggressive, Foolhardy, Helps Friends and Allies. Faction `VVictorFaction`
  0x0011CD0D (no relations). Package list: `VGSVictorCircuitPatrol` 0x0016ADDC (Patrol,
  on `VFreeformGoodsprings` variable 52 == 1), `VCG00VictorIdle` 0x001111C5 and
  `VCG00VictorDefault` 0x0010AAE9 (both Travel to his editor location, Must Complete, on
  the stage of quest 0x00102037).
- **Quest `VES01VictorGSMyBodyguard`** 0x00154151: start game enabled, priority 56, script
  SCPT 0x00154150, variables `nVictorAttack` (index 1), `nVictorTalk` (2), `nCombatDone`
  (3), `nVictorTryTalk` (4), `nVictorArrived` (5).
- **Packages the quest's scripts add** (none has conditions; all have Must Reach Location,
  Must Complete, Skip Fallout Behavior and Always Run):
  - `VES01VictorGSPathToPCPackage` 0x00155547: Travel, near the player, radius 500; its
    end script removes it (`GSVictorRef.RemoveScriptPackage`).
  - `VES01VictorGSTalkToPCPackage` 0x00154153: Dialogue, Conversation, target the player,
    activate distance 500, no wait or trigger location, no topic.
  - `VES01VictorGSGoHomePackage` 0x00154152: Travel to `VES01VictorGSHomeBase` 0x00154154
    at (-72320, -6000, 8320); its end script is `StopQuest VES01VictorGSMyBodyguard`.
- **`VESVictorMyBodyguardFaction`** 0x0017B76B: Ally of PlayerFaction 0x0001B2A4.
- **Markers**: `VES01VictorsRescueRangeCenter` 0x00155545 at (-69472, -4512, 8214);
  `VES01GSVictorPortNorthMarker` 0x001597FE at (-67299, 18359, 9792).
- **The north trigger** REFR 0x00159816 (base ACTI `VES1GSVictorNorthTrigger01`
  0x00159780, script SCPT 0x0015977F) at (-68309, 19675, 9788), on the road north of
  Goodsprings.

## 2. What the scripts do

The quest script's GameMode block, as its compiled code reads (the source's
`else GSVictorRef.AddScriptPackage …` compiles to a plain `else`: the call on that line is
not in the bytecode, and both `RemoveScriptPackage` calls take no argument):

1. **Waiting** (`nVictorTalk`, `nVictorAttack` and `nVictorArrived` all not 1): when
   `player.IsInCombat == 1` and `player.GetHealthPercentage <= 0.50` and the player is
   within 27,840 units of the rescue range centre, and VCG02 is not running and none of a
   list of Goodsprings actors (Easy Pete, the settlers, Sunny, Trudy, Doc Mitchell, Cheyenne, Joe
   Cobb, the Powder Gangers, the tutorial geckos, bighorners and brahmin) is alerted or
   has the player as its combat target:
   - Victor 10,000 units or more from the player: `GSVictorRef.MoveTo Player 2500 2500`,
     `AddScriptPackage VES01VictorGSPathToPCPackage`, `AddToFaction
     VESVictorMyBodyguardFaction 1`, `nVictorAttack` and `nVictorArrived` set to 1.
   - nearer: only when he is within 1,000 units, the faction and the two variables (no
     package).
2. **After the fight** (`nVictorTalk` not 1, `nVictorAttack` 1): when
   `player.IsInCombat == 0`, once (`nVictorTryTalk`): `RemoveFromFaction
   VESVictorMyBodyguardFaction`, `AddScriptPackage VES01VictorGSTalkToPCPackage`,
   `nVictorTryTalk` set to 1. The block that would take the package back when a new fight
   starts is nested under the same `IsInCombat == 0` test a few lines above it and under
   `nVictorTryTalk != 1`, so it can only run in the frame the package is added: a fight
   that starts later leaves Victor with the talk package and out of the bodyguard faction.
3. **Talked** (`nVictorTalk` 1, `nVictorAttack` not 1): every time the block runs,
   `RemoveScriptPackage` and `AddScriptPackage VES01VictorGSGoHomePackage`, until that
   package's end script stops the quest.

The north trigger's `OnTriggerEnter Player`, once, while `nVictorTalk` is not 1:
`GSVictorRef.MoveTo VES01GSVictorPortNorthMarker`, `SetQuestDelay
VES01VictorGSMyBodyguard 0.1`, `nVictorAttack` set to 1. Step 2 then gives him the talk
package as soon as the player is out of combat.

The conversation: GREETING line INFO 0x00154065 (quest `VES01VictorGSMyBodyguard`, on
`GetIsID Victor` and `nVictorAttack == 1`); its begin script removes the faction and sets
`nVictorTalk` to 1. Its choices lead to Goodbye lines; the end script of INFO 0x0015553F (topic
`VES01VictorGSMyBodyguardVictorTopic011`) runs `RemoveFromFaction`,
`RemoveScriptPackage`, `AddScriptPackage VES01VictorGSGoHomePackage` and sets
`nVictorTalk` to 1 and `nVictorAttack` to 0 (the topic's other two lines, INFO 0x00155540
and 0x00155541, have end scripts too; not read here).

Between the end of `VES01VictorGSPathToPCPackage` and step 2, Victor has no script
package: his package list gives him `VCG00VictorIdle` or `VCG00VictorDefault`, a walk
(no Always Run) to his editor location in Goodsprings, unless he is in combat.

## 3. The report's place

- The player stood at (-51713, 7626, 8036), 21,500 units from the rescue range centre:
  inside the 27,840 of step 1.
- `VERGSRadscorpion2REF` 0x00157B43 (`VSpawnTier1RadscorpionSmall30`), the dead small
  radscorpion of the report, is scenery: its script SCPT 0x00159603 runs `KillActor` in
  its OnLoad block. It is no sign of a fight.
- The living ones within 5,000 units are placed `VSpawnTier2RadscorpionMed*` and
  `VSpawnTier3GiantRadscorpionMed*` creatures. `VCrTier2RadscorpionMed` 0x0014F403 has
  DATA health 75 and damage 35, AIDT Very Aggressive, aggro radius 1100;
  `VCrTier3GiantRadscorpionMed` 0x0014F401 health 150 and damage 60, Very Aggressive,
  aggro radius 1600 (the blows NVForever logs for the placed ones are these: 35 and 60).
  A giant's blow against Damage Threshold 20 leaves 40 of 60: three blows for Victor's
  120 health [hypothesis: by NVForever's damage rule, combat-rules.md; the original's
  blows on Victor were not measured].
- Victor's body lay at (-52140, 7039, 8291): on the way `VCG00VictorIdle` plans from the
  player's place to his editor location (its path passes (-51957, 7029, 8290) and
  (-52061, 6908, 8316) [observed: NVForever's log of that walk, 2026-12-19]).

So the report is read as [hypothesis: the fight itself is not in the report's log]: the
player, at half health or less, was in combat within the rescue range; Victor was moved
2,500 units east and north of the player and ran in; his path package ended and he set
off home on foot; the player's `IsInCombat` read 0 at one run of the quest script, which
took him out of the bodyguard faction and gave him the talk package; radscorpions then
killed him on his way back to the player.

## 4. NVForever [observed: smoke runs on main 9483c5b068, 2026-12-19]

- The summons (smoke `victor-bodyguard-summon`): at the report's place with the player at
  40 % health and a radscorpion set on the player, the quest script moves Victor to
  (-49213, 10126, 8036), he runs to within 500 units, helps the player against the
  radscorpion (his bodyguard faction) and, the path package over, walks off towards
  Goodsprings. Loaded there he reads Damage Threshold 20 and base health 120
  (`GetActorValue`, `GetBaseActorValue`; Poison Resistance 125 in a run of a branch build
  one commit from main); out of the loaded area his abilities are not active and he reads
  Damage Threshold 0, as the original's does (aid-items.md §13).
- The warning on the north road (smoke `victor-north-warning`): walking into the trigger
  moves Victor to the marker, he runs up, starts the conversation at the activate distance
  with INFO 0x00154065, and after the Goodbye runs home with
  `VES01VictorGSGoHomePackage`.
- `player.IsInCombat` reads 1 there before anything attacks. With no actor set on the
  player, `VERGSRadscorpion6REF` 0x00157B46 noticed the standing player from 3,458 units
  15 s after the cell loaded and went to Alert, and the quest script moved Victor 0.7 s
  later, no blow struck (in three runs of a branch build one commit from main,
  `VSpawnTier2RadscorpionMed30` 0x0015981C noticed from 2,726 units within a second).
  Alert is a combat state, and the player is in combat while such an actor has it on its
  target or alert list [documented: GECK wiki IsInCombat, as cited in
  `fnv_game::awareness::is_in_combat`]. A player at half health is therefore sent Victor
  on coming there, without a fight. Whether the original reads 1 as early is observer
  check 8456-victor-bodyguard-summon.
- While the developer console is open the actors' characters stand still but the AI and
  the scripts go on (an actor on a walk is counted as stuck and moved along its path in
  steps of about 160 units a second): a run that reads values with the console aid closes
  it again at once. Seen while reproducing this; not part of the report.

## 5. Open, for the original (observer check 8456-victor-bodyguard-summon)

- How soon `player.IsInCombat` reads 1 at the report's place, and so whether Victor is
  sent before a fight.
- What Victor does between his path package's end and the talk package while the player
  is still fought: walks home (ours) or stays in the fight.
- Whether Victor, given the talk package while radscorpions attack, fights them or keeps
  running at the player, and whether he survives.
