# Loading a save in the running game (opt-in)

NVForever's default load starts the program again with the save (`docs/design/save-load.md`, "Loading while playing"). This note describes the opt-in alternative, `NVF_INPLACE_LOAD=1` (#9867), that does the load in the run that is playing, what it resets, when it leaves the load to the default, and what was measured. Tags: [design] (our choice), [observed] (measured on our own install; how is said), [hypothesis] (not verified). Nothing here comes from the original game's program or data.

## 1. What a load in the same run does [design]

Asked for while playing (console `load`, F9, the pause menu), a load:

1. waits while a save is still being written or a loading screen is up;
2. reads the save and checks it against the plugins now loaded (`nvf_play::save::read_for_load`);
3. builds the residents again from the world data, with the save's hour and day (`residents::Residents::build_with_refs`);
4. gives the script runtime and the simulation the save and puts the engine's resources back to their start (`nvf_play::save::reload_for_pilot`, the steps the pilot batch already takes between its chains);
5. starts the sky as it started the run, on the save's hour, day and weather, and gives it the save's own sky state;
6. resets what no system above resets: the fighters (`npc_combat::Fighters`), the door fades, attack travel, idle holds, the player's idles, the blood on the screen (`screen_splatter::ScreenSplatter`) and the hits not yet shown (`combat::HitFeedback`);
7. covers the screen and asks for a travel to the save's place.

The log line `load: <save> put back in this run in <s> s; travelling to its place` marks step 7.

## 2. When it leaves the load to the default [design]

The run logs `load: not done in this run (<why>); starting NVForever again for <save>` and the hand-over takes the load, for:

- a save made with another load order than the one running (the default builds that world);
- a save that cannot be read (the default opens the main menu with its message);
- a load asked from the main menu;
- any load while a co-op lobby is open or joined ([design], the maintainer's request on the pull request: the peers and the world they share are not reset in place; this is not logged as `not done in this run`, the load simply goes to the hand-over);
- a failed restore.

With the variable unset, nothing changes: the module installs nothing.

## 3. What was measured [observed]

On the v0.10.2 tag, one machine, a Goodsprings start, two runs per mode, from the load request to the save put back (the log lines of the two paths):

| | in place | hand-over |
|---|---|---|
| request to restored | 0.37 s and 0.83 s | 7.58 s and 8.52 s |
| peak private memory | 3447 MB and 3466 MB | 3881 MB and 4326 MB |

Smoke `inplace-load-memory` loads one save ten times in one run and prints one `travel: memory before it: process private N MB` line for each: 3308 to 3352 MB in that run, no steady climb [observed: 2026-12-24, v0.10.2]. The numbers are not a promise for other machines or load orders; they are what the scenario printed.

## 4. Known limits

- State that no system listed in section 1 resets stays as the run before left it. The scenarios below look for the cases found so far; others may exist [hypothesis].
- With a creature placed on the player's spot before the save, the player ends 50 to 130 units from the saved spot after the load (smoke `inplace-load-creature`, positions -68319 to -68439 from -68375). The cause is not proven [hypothesis: the creature placed on the player's spot pushes it out when the world is built].
- Blood on the screen stayed after dying and loading in place (found in our own play, 2026-12-24; not a report from the maintainer); section 1, step 6 clears it (smoke `inplace-load-blood`).
- Co-op with an in-place load was not tried; it is not done (above).

## 5. Smoke scenarios

`inplace-load-roundtrip`, `-repeat`, `-creature`, `-interior`, `-order-fallback`, `-after-combat`, `-save-in-combat`, `-pause-menu`, `-memory`, `-weather`, `-days`, `-theft`, `-fade-move`, `-refused`, `-blood`. They share the setting `NVF_INPLACE_LOAD=1` and the scenarios `save-write`, `save-load` and `save-load-order` (the default path) as a comparison.