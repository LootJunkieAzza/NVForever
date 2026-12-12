# After a Bloody Mess torso explosion, are the head and limbs gone too?

Priority: P2

Needs: Original Fallout: New Vegas with no gameplay mods, xNVSE and JIP LN NVSE for readbacks;
the `dismember_odds` observer setup (save `nvfairport`, a Wastelander 300 units north, the
player with Bloody Mess, sneaking, aimed at the torso). Unattended, plus one screenshot per
torso explosion.

Spec: [#7231](https://github.com/LootJunkieAzza/NVForever/issues/7231), dismemberment §5 and §6.

What NVForever does now [design]: an exploded torso takes the whole body. The renderer draws
none of the actor (§6), and since #7231 every other severable or explodable part is recorded
exploded with it (`fnv_combat::dismember::parts_gone`), so `IsLimbGone 1` reads 1 after a
torso explosion and the bounty Fiends' OnDeath gives the mangled head. Whether the original
does the same is not known [hypothesis].

1. The `dismember_odds` campaign's samples already record `IsLimbGone 0` to `14` for each
   kill (`tools/capture/dismember_tally.py --rows`). For the Torso, Bloody Mess sessions,
   list the kills whose `gone` holds 0: which other locations are in `gone` with it? Every
   kill showing `[0, 1, 3, 5, 7, 10, …]` settles the state half; kills showing `[0]` alone
   say the head and limbs stay.
2. If the samples do not settle it: kill the Wastelander with torso shots and Bloody Mess
   until 10 torso explosions (gone 0 without the Dismembered flag); for each, read
   `IsLimbGone 0` to `14` within 10 samples of the death and take a screenshot of the corpse.
3. Report, per torso explosion: the gone locations, and whether the head, arms and legs are
   drawn in the screenshot (on the body, as pieces, or not at all).

If the head and limbs stay (gone 0 alone, head drawn), NVForever should keep them drawn
instead: `takes_whole_body` goes, and the renderer's `partition_drawn` stops hiding the
whole body for an exploded torso.
