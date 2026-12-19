# How often does a melee super mutant, deathclaw, gecko or molerat start an attack?

Priority: P2
Needs: the observer's capture plugin (GetAnimAction at 30 samples a second, as observer
check 244's radscorpion run); a god-mode player standing still; unattended
Spec: #6083, [combat-ai.md](../../design/combat-ai.md) §15.1,
[combat-rules.md](../../spec-notes/combat-rules.md) §10

Ours (since #6083): after a run of blows (one blow, or a combo of up to 3) a melee
fighter recovers for its combat style's Hold Timer before its next decision, then rolls
its attack chance as before [design]. So a super mutant with a Super Sledge
(CSSupermutantMelee: Attack 100 %, Hold Timer 0.5-0.75 s [observed: FalloutNV.esm])
starts a new run 2.2-2.4 s after its last blow (its swing played out, then the hold) instead of every 1.2 s; a deathclaw
(CSDeathclaw: 100 %, 0.2-0.4 s) after its clip plus 0.2-0.4 s; a gecko (CSNVGecko: 60 %,
0.1-0.35 s) and a molerat (CSMolerat: 40 %, 0.5-2.0 s) likewise. Before, every melee
fighter in reach decided every 1.2 s, and a style of 100 % never held [observed: player
report R-6U2SY7BV, 0.9.1: a super mutant's 14 swings 1.14-1.35 s apart]. Observer check
244 measured radscorpions only: attack starts a median 2.0 s apart (least 1.28), the
attack action followed by GetAnimAction 4 for 0.44-1.10 s and a pause of 0.1-2.1 s that
we did not build [observed: capture run15b_b2, 2026-11-15].

In the original, against the standing player, about 20 s each, one at a time, record
the start time of each GetAnimAction 2 (attack) and how long actions 2 and 4 last:

1. a melee super mutant (`VSpawnTier4SupermutantMelee50` or any with a Super Sledge or
   a sledgehammer);
2. a deathclaw (`VSpawnTier4DeathclawMed50` or any);
3. a gecko (`VCrTier1GeckoSmall`);
4. a molerat (`VSpawnTier1MoleRatMed75` or any).

Report the gaps between attack starts (median and least), whether blows ever follow
each other without the action 4 pause (combos), and whether the pause after action 4
varies with the creature (the style's Hold Timer would make the deathclaw's and the
gecko's short, the molerat's long). If the original paces by the clip and a fixed pause
instead, change `owes_recovery` / `hold_seconds` in `engine/nvforever/src/npc_combat.rs`.
