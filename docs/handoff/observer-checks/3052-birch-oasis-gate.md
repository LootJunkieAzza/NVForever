# Does Birch reach the Oasis greeting marker while the player stays outside?

Priority: P2

Needs: Fallout: New Vegas 1.4.0.525 and a separate Tale of Two Wastelands 3.4 profile, xNVSE, JIP LN NVSE and the capture runner. Use a fresh character. Record the actor's cell, worldspace, position, stable package, and processing level.

Spec: [#3052](https://github.com/LootJunkieAzza/NVForever/issues/3052), actor-behaviour §5.9.

PR #4286 proposes giving persistent actors in child worldspaces behind load doors and persistent package targets in never-loaded interiors access to Low AI. The matching behavior in the original is `[hypothesis]`.

1. Start outside Oasis. Read `MS10BirchRef` in `Fallout3.esm` before approaching the gate. Record the actor's worldspace, current cell, position and stable package.
2. Move only the player to the Capital Wasteland side of `WastelandDoorToOasis`. Keep the player outside. Observe the actor during the first few frames and then over several game hours. Record the clock, player location and any open menus alongside the actor's state.
3. Report whether and when Birch left Oasis and reached `MS10BirchGreetsMarker`. If the position changes between samples, identify whether the capture resolves any intervening walk or an offscreen placement. Keep Shorty's unloaded-interior case open until tested independently.

## Partial answer, 2026-11-30

[observed] Run the [Birch Oasis gate capture job](../../../tools/capture/jobs/birch_oasis_gate.steps.json) with the original FNV 1.4.0.525 executable and a staged profile using the installed TTW data supplied alongside the 3.4 installer, xNVSE 6.4.9, JIP LN NVSE 57.30, JohnnyGuitar 5.28, TTW NVSE 333 and NVForeverCapture 12. Start a fresh character with `coc GSProspectorSaloonInterior`, sample Birch from the saloon, and move only the player to the Capital Wasteland side of the Oasis gate. Dismiss the message box and wait about 4.68 game hours at TimeScale 600 with the player outside Oasis.

Birch (`0602A2C5`) was already at the exterior greeting marker on package `0602A2CF` in the first sample, at Low processing (`process=3`) while the player was indoors. When the player reached the gate, Birch was in exterior cell `060012C1` in worldspace `0607EA1F`, on the same package and at High processing (`process=0`). He stayed High through the last sample. The probe printed:

```text
T108_BIRCH|indoors_pre_gate|hour=12.0454|day=5.5019|birch=0602A2C5|cell=00000000|world=0607EA1F|package=0602A2CF|process=3|xyz=-10630.2,117876.7,17990.9|player_cell=00106185|player_world=00000000|player_in_oasis=0|player_marker_distance=340282346638528859811704183484516925440.0|menu=0
T108_BIRCH|outside_before|hour=12.0460|day=5.5019|birch=0602A2C5|cell=060012C1|world=0607EA1F|package=0602A2CF|process=0|xyz=-10630.2,117876.7,17990.9|player_cell=060012C1|player_world=0607EA1F|player_in_oasis=0|player_marker_distance=824.4|menu=1001
T108_BIRCH|outside_after|hour=16.7256|day=5.6969|birch=0602A2C5|cell=060012C1|world=0607EA1F|package=0602A2CF|process=0|xyz=-10630.2,117876.7,17987.6|player_cell=060012C1|player_world=0607EA1F|player_in_oasis=0|player_marker_distance=824.4|menu=0
```

The first sample already shows the arrival state. The time and mechanism of Birch's departure from Oasis, the generalized handover rule, and Shorty's never-loaded interior case remain [hypothesis].
