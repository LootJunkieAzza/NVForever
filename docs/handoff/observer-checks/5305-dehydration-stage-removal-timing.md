# When does the original take a dehydration stage's effect away after a drink?

Priority: P3

Needs: a Hardcore save with dehydration a little above the first stage's threshold (DEHY
Water1, 200; the stage's actor effect `0015FA1C` on the player), two Purified Waters, a
person at the keyboard or the capture runner with the console. No add-on.

Spec: [#5305](https://github.com/LootJunkieAzza/NVForever/issues/5305),
[aid-items.md](../../spec-notes/aid-items.md) (the need stages' bullets).

What NVForever does now:

- In play (no menu, no conversation), the needs tick of every game-mode frame sets the
  stage, so the effect goes on the first frame after the drink [design: the frame tick;
  engine test `dehydration_stage_clears_on_the_next_game_mode_frame`].
- In a menu or a conversation, where the needs tick is held, an instant drink that lowers
  dehydration sets the dehydration stage at once, and the corner message is queued then
  [design: #5305, PR #5526]. Eating and sleep do not; hunger's stage waits for play.

The original's timing is not known [hypothesis: the need stages follow the value within
a frame or two in play]. Steps:

1. In play, with the console closed afterwards: drink one Purified Water that brings
   dehydration below 200. Read `player.IsSpellTarget 0015FA1C` and
   `player.GetAV Dehydration` at once (a console read the same frame if the capture
   runner can), after 1 s and after 5 s of play. Note when the corner message
   (dehydration going down) shows.
2. From the Pip-Boy's Aid page, drink the water that crosses the stage, and read the same
   two values with the Pip-Boy still open (a script's `MenuMode` block or the capture
   runner), then again after closing it.
3. In a conversation (any talking NPC), have a script drink the water during the dialogue
   (`player.EquipItem WaterPurified` from a quest script's `MenuMode 1009` block, or the
   capture runner), read the two values before Goodbye, then after.

Report, for each case, whether the effect was gone while the menu or the conversation
was still open, or only once play resumed, and when the message showed.
