# Does an enemy that only notices the player call its comrades?

Priority: P1
Needs: the capture plugin, save nvfairport and the set-up of capture jobs
`p53A_alarm_reach_8021` and `p53D_indoor_reach_8021`; unattended
Spec: #8021, [combat-groups.md](../../spec-notes/combat-groups.md) §1

Measured on 2026-12-24: how far the call of an enemy that **starts to fight** carries, 3,000
units outdoors and about 1,500 indoors. Ours [design] calls over the same distances when an
enemy only **notices** the player (Normal to Alert: it searches, the word is `[CAUTION]`).

In the original, the player sneaking, one enemy that notices but does not detect the player,
and one comrade of the same base alone, turned away, without a view of the player:

1. Outdoors, the comrade 500, 1,000, 2,000 and 3,000 units from the one that notices; 25 s
   each, three trials a distance.
2. The same indoors at 500, 1,000 and 1,400 units.
3. HELIOS One's stasis room (`HELIOSOneTower`, player at (-2987, -648)): does
   `VHeliosStasisProtectron4REF` 0x0009A260 bring in robots outside the room, and which?

Report each second for both actors: IsInCombat, GetCombatTarget, GetDetected of the player,
position. Discard a trial in which the first one goes on to fight before the comrade reacts.
