# Issue audit, 2026-12-23: 62 open issues with a merged pull request

Read against main at `cf1a3361c`: each issue, its comments, its merged pull requests and
the code. No game data in that session, so no game or smoke run was made; the reasons come
from the issues, the pull requests, the code and the observer check files. No open pull
request named any of the 62 that day.

| Result | Issues |
|---|---|
| Closed | 0 |
| Needs a retest, the original game or the owner's decision | 33 |
| Real work left, a part doable without game data | 13 |
| Real work left, not doable without something else | 16 |

## Closed (0)

None: each has a "Done when" point that is unmet or unconfirmed. The nearest is #6119: it
passed 9 of 9 runs on 2026-12-06, 3 of them alone on main, but the earlier failures were
never explained and the session that ran it left it open for a failing log.

## Needs a retest, the original game or the owner's decision (33)

### The original game (a check file exists)

- #9474: does the weapon card count perks?
- #9445: the settings match; the three firing checks need a person at the keyboard.
- #9444: the fix is merged, but its rule is our own [design].
- #9239: does disarming your own mine give XP?
- #9133: the texture fallback is merged; its scenario has not been run, the original is unchecked.
- #8728: which keys leave a terminal note.
- #8456: Victor follows the data as written; the original is unchecked.
- #7748: Rad-X on the RAD page.
- #7010: where Vulpes greets the player.
- #6806: three checks (Jean-Baptiste, Harland, Boone).
- #6148: the fade's timing and the strength of the mask's voice filter.
- #6054: Dead Money's weather in the Mojave.
- #5839: how the hands look down the sights.
- #3199, #3061: check 248 (greetings of equal priority), or the owner's ruling.
- #3052: the fix is off by default; the checks and the owner's word on the setting.

### A run with game data, a mod, a graphics card or a player

- #9542: an RX 7000/9000 card; the rule merged in #9632 does not cover it.
- #9451: a container, a barter and a forced greeting are untried.
- #9144: the scenario `far-kill-falls` has not been run.
- #9056: the Evergreen Mills door, on TTW.
- #9042: the Kill Feed mod.
- #9038: a player log with the new equip lines.
- #8969: the player's weather plugins.
- #8918: a two-game Party mode run with Trudy.
- #8719: the MAPMO mod.
- #8177: a report that carries the new log line.
- #6248: the three `NVF_ADD_DISPLAY` runs.
- #6119: three runs alone on current main.
- #6095: the extra NPC at the door is not reproduced; player 2's fix is unchecked in game.
- #5450: a capture with the owner's mod list at 4K.
- #5331: the first drop is fixed; the last wave has not been seen.
- #4918: an AMD measurement, and the frame times in Doc Mitchell's house.

### The owner's decision

- #8574: Seamless doors on by default or not (owner-review.md). The published v0.10.0
  release text also still does not say it is off.

## Real work left, a part doable without game data (13)

| Issue | What can be done now | What still needs more |
|---|---|---|
| #8267 | Scroll the tile-drawn message box too | nothing |
| #7152 | Compare the jump and landing clips' timing at 60 and 120 Hz in a test | the felt heaviness is unexplained |
| #9314 | Place the Pip-Boy map's quest mark on the drawn door, as the compass does (`door_at`, `pipboy/data.rs`) | the door survey and a check in game |
| #9217 | Run corner-message handlers in the frame the message is queued, as observed in the original (ours run a frame later) | the mod's own files |
| #7916 | Give the about 29 `known_failing` marks without one an issue number, then add the self-test | the owner creates the `regression` label; one checkout holds the proptest file |
| #8796 | Write the recorded answers into the notes; fix the 14 differing rows | a lab run; the MCM set again with a person at the keyboard |
| #8767 | Print `--data` in the compare command of `state_job.py plan` | a state that sets and saves, run in the original |
| #7901 | Write the synthetic plugin and the scenarios | running them |
| #7898 | Add the overlay file, or retire the generator | the owner chooses which first |
| #7877 | Let the memory budget shed frame generation | measuring it; the 8 GB vanilla case |
| #4958 | Name GPU Tweak III as a known overlay (overlaps #9767) | reading the crash dump |
| #9477 | Write the missing check file | the original's answer, then the fix |
| #9443 | Write a check file of its own | the original's answer, then the fix |

## Real work left, not doable without something else (16)

- **Game data:** #9511 (the corpse slides off the gurney), #9258 (a lower placed creature),
  #9091 (the brahmin wedged in rock), #8343 (two flaky scenarios), #8293 (camera, claw and
  Pip-Boy light), #7147 (the roulette dealer still gets on his marker).
- **Mod files:** #9501 (tracing the named handlers), #7670 (Titans' scale, arm and sounds).
- **The wiki export:** #9204 (the damage event's name and number IDs).
- **An RX 7000/9000 card:** #8607 (the pass that hangs).
- **The reports store:** #8575, #7349, #6594 (symbolise the dumps, by the method in #9548);
  #5687 (read the memory figures in 0.10.x crash logs); #6165 (a new crash that names the
  render system).
- **The owner's decision:** #8268 (does a scripted fight far away time out? tied to #5126).
