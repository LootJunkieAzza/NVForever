# Does a Freeside resident follow a schedule while the player stays outside the gate?

Priority: P2

Needs: Unattended original Fallout: New Vegas 1.4.0.525, FalloutNV.esm only,
xNVSE 6.4.9 and JIP LN 57.30 in separate staging. Use a fresh character for
each run so the player has never entered Freeside. Script readings suffice.

Spec: [#3052](https://github.com/LootJunkieAzza/NVForever/issues/3052),
[actor-behaviour §5.9](../../design/actor-behaviour.md) and
[actor spec notes](../../spec-notes/actor-behaviour.md).

In #4286, NVForever hands persistent actors in a child worldspace to AI and
buffers that world at Mid-Low while a loaded cell has a door into it [design].
Whether the original uses door proximity as the trigger is [hypothesis].

## Repeat in the original

1. From the main menu use `coc GSDocMitchellHouse`, clear character generation
   and enable controls. Start counting gameplay callbacks at zero. Use
   `SetGameMainLoopCallback` with arguments `1 15 3` after the callback function.
2. At each sample record `GameHour`, menu, player and actor `GetParentCell`,
   and the actor's `GetCurrentPackage`, `GetActorProcessingLevel` and `GetPos`
   on all three axes. Track persistent `VFSFreesideNorthLocal01REF` (`00175BA9`)
   in `FreesideNorthWorld` (`0012D94D`). Leave the actor alone.
3. Set the hour to 3 at callback 2. At 5 move only the player to
   `ExteriorGateToFreesideREF` (`00116420`) with offsets (0, 0, 15).
   Its door leads to `VFSNorthGateREF` (`00116424`). Stay outside.
   At 10 reset the hour to 3 and set `TimeScale` to 1050. Sample through
   callback 90. Report the readings bracketing the end of sleep at 08:00.
4. Repeat with the same clock while staying in Doc Mitchell's house. Compare
   the two runs. Report any missing cell, package change or position change
   separately from a witnessed crossing.

## Partial answer, 2026-12-12 [hypothesis]

The exterior-gate callback run used the setup above. No probe is committed
for these preliminary readings. Hours are decimal game hours. With the player
in `000DABEA`, the resident returned level 3 and cell `00000000` throughout
these samples.

| Hour | Package | X | Y | Z |
| --- | --- | ---: | ---: | ---: |
| 8.1959 | `00175B9B` (sleep) | 2163.9 | 4708.4 | 1032.0 |
| 8.3461 | `00025482` (patrol) | 1379.8 | 3454.8 | 1018.5 |
| 9.2713 | `00025482` (patrol) | 8097.1 | -2365.8 | 1018.5 |

The samples support offscreen activity for this resident. Zero means the cell
reading was unavailable. The samples do not resolve the path or a door crossing.
In the [Nellis destination run](3052-nellis-school-schedule.md), this resident
also changed position far from the gate, from (6514.5, -4302.7, 1018.5) at
16.1530 to (7920.5, -5486.6, 1047.9) at 17.0827, still on `00025482` at level 3.
That run used a different clock. The matched indoor comparison remains open,
as do the trigger, the process tier and any rule covering all residents.
