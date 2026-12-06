# Seamless doors (#5771)

With the NVF Features row Seamless doors on, no load door shows a loading screen. The far
side of the door the player stands at is loaded ahead; E on that door then cuts straight
to it, and E on a door whose far side is not in yet turns the screen black until it is.
Doors whose far side cannot be loaded ahead (worldspace gates, teleports within a
worldspace) and doors a script activates travel as before, behind plain black instead of
the loading screen.

Nothing here describes the original game, which shows a loading screen at every load
door. Every rule below is NVForever's own design and is tagged `[design, #5771]`; counts
from the masters' data are `[observed: fnvtool sim seamless-doors]`.

## 1. Owner decisions

- NVForever only, no stock-game plugin. Settings row `seamless-doors`, NVF Features ›
  World Interaction, off by default; off is the original's loading screens exactly. Co-op
  sessions keep the loading screens. [owner 2026-12-04]
- The doors that opened onto the live room beyond (the door swinging, the room drawn
  through the doorway, walking, shooting and seeing through it) are dropped: too many
  bugs. Using a door takes the player to the other side with no loading screen instead:
  at once when the far side is loaded, else after a short black held until it is, then
  the black clears. No door animation, no walk-through, no view through the doorway.
  [owner 2026-12-05]
- Every door: exterior↔interior, interior↔interior, worldspace gates, teleports within a
  worldspace, and a script's Activate of a door. Fast travel, a script's MoveTo and save
  loads keep their loading screens. A door whose far side is not ready holds plain black
  until it is, with no time cap and no fall back to the loading screen; a watchdog only
  logs what the black waits for. Gates and teleports within a worldspace cannot be loaded
  ahead as a second exterior: they fade to black, load the destination under it and fade
  in, the loading screen's work behind black. [owner 2026-12-05]

## 2. Places

- At most two places are live: the **current** place (the player's) and one **staged**
  place, the far side of the door the player stands at. [design, #5771]
- The resources that mean "the current place" keep that meaning: `nvf_play::Location`,
  `nvf_play::phys::PhysState`, `nvforever::world::Streamer`, the sky's interior state, the
  sim player's cell and pose, `fnv_game::Game`'s loaded cells. A crossing never resets
  them; it swaps their contents with the staged ones (`PlaceSwap`, one exclusive system),
  sends no `Travel`, shows no loading screen and despawns nothing. [design, #5771]
- The staged place lives in `nvf_play::seamless::Staged`, `nvf_play::phys::StagedPhys` (a
  second rapier world), `nvforever::world::StagedStreamer`, and its render entities under a
  second world root. [design, #5771]
- After a crossing the place left becomes the staged place, ready: the arrival door's
  partner is the door just used, so E on the door arrived at cuts straight back. [design,
  #5771]
- Saves never hold staged state; a load starts with nothing staged. [design, #5771]

## 3. Which doors load ahead

`stage::stage_rule` decides, from the door's link (`fnv_sim::refs::RefTable::door_link`):
[design, #5771]

- **Ahead**: a link with an interior on one side (exterior to interior, interior to
  exterior, interior to interior) whose partner leads back to it (after a crossing the
  place left is staged behind that partner), not into the place the player is in, and
  outdoors only into the worldspace drawn (nvforever draws one exterior at a time; inside
  an interior, the worldspace last walked in).
- **Behind black**: a worldspace gate, a teleport within a worldspace, a partner leading
  elsewhere, a teleport within the place, an exterior of another worldspace than the one
  drawn. Two exteriors are never live at once.

The masters' load doors [observed: fnvtool sim seamless-doors, the ten masters]:

| | count |
|---|---|
| ExteriorInterior / InteriorExterior | 488 / 488 |
| InteriorInterior | 274 |
| WorldGate / SameWorld | 106 / 22 |
| ahead / behind black | 1248 / 130 |

The two links with an interior that go behind black are doors whose partner's own
teleport leads to a third door: REPCONMainDoor 0x00087A6B and 0x000CAEB5. [observed]

## 4. Staging

- Five times a second (`SELECT_PERIOD`), with the row on, no loading screen up, the
  renderer settled around the player, the game being played and no crossing under way,
  the load doors of the current place (`compass::doors_of`) are weighed. A door is a
  candidate when it loads ahead (§3), both doors are in the world (enabled, not deleted)
  and the eye stands in front of its opening: frame-local `n` in (0, `STAGE_NEAR`],
  `|u| <= n + half width`, with nothing more than `RAY_SLACK` before the opening on the ray
  from the eye to its centre (the door itself, actors and moving bodies left out).
  [design, #5771]
- A door's opening (`fnv_world::doorway::door_frame`) comes from its DOOR record's bounds
  (OBND) and its placement: the thin horizontal axis is the normal, turned to face the
  door's arrival marker (the partner's XTEL); no opening when its up axis leans past
  `UPRIGHT_MIN` or it has no bounds, and then one at the door facing its marker (a hatch, a
  ladder). [design, #5771]
- The nearest candidate is staged; one `NEARER` of the staged door's distance or less for
  `DWELL` seconds takes its place. The staged place goes once the eye has been past
  `STAGE_FAR` of its door for `RELEASE_AFTER` seconds. Another door into the place staged
  (a building's second door) keeps what is loaded and waits only for the cells around its
  own arrival. [design, #5771]
- The staged place is ready once nvforever reports its cells drawn for this destination
  (`StagedRender`) and its physics world has every cell around the arrival
  (`phys::staged_ready`, the cells door travel loads before it puts the player down).
  [design, #5771]
- Released at once, but not while a crossing is under way (it finishes first): the row
  turned off, a co-op session, either door disabled or deleted. Released whatever, a
  crossing with it: any travel, behind a loading screen or behind black. [design, #5771]
- Render isolation: fixed layer slots (place, water, decal layer: A 0/1/12, B 5/6/24, C
  27/32/33). The exterior is always slot A; interiors take B or C, whichever the other live
  place does not hold. Cameras and lights marked `SlotAware` see their place's slot; room
  culling resets at every crossing. The staged place is never on screen: its residents are
  drawn at their navmesh feet under its root, its particles and add-on sounds stay silent.
  [design, #5771]
- Physics: the staged place has its own `PhysState` (own world, loader, cells, doors,
  NPCs); it streams on the loader thread only and steps only while something in it moves.
  [design, #5771]

## 5. Activation

E on a load door, with the row on and no co-op session, goes one of three ways [design,
#5771]:

- **Cut**: the door's far side is staged and ready. Its teleport is deferred (the
  simulation does not move the player); the swap goes out in the next frame's physics
  pass, before that frame is drawn: the first frame drawn after the press shows the place
  entered, with no fade. The camera moves with the player, and every temporal history (TAA,
  upscalers, motion) is cut (`SwapCount`). The player stands at the door's XTEL with its
  heading, the pitch kept; the game then completes the arrival (`Game::complete_door_crossing`:
  the door's arrival, the cell entered, teammates and followers brought along).
- **Held**: the door loads ahead (§3) but its far side is not ready (nothing staged,
  another door staged, or still loading). Its teleport is deferred too; its far side is
  staged at once, replacing anything else staged. The screen goes black over `FADE_OUT`
  and stays black until it is ready, however long that takes; the swap goes out at full
  black and the black clears over `FADE_IN`. While it waits, the staged place streams with
  the frame's whole spawn budget. The game clock does not stop: the player cannot move,
  look, activate or open the Pip-Boy, but the world goes on.
- **Behind black**: the door does not load ahead (§3). The activation goes as without the
  row (the simulation moves the player) and its travel goes through the loading screen's
  machinery with plain black instead of the screen (`Loading::black_next`): no picture,
  tip or emblem; the black comes up over `FADE_OUT` before the travel goes out, the game
  is held while the destination loads, and the black clears over `FADE_IN`.

A door a script activates (its own OnActivate block's `Activate`, a script's `Activate`
on a door with the player as the actor) has already moved the player in the simulation:
its travel goes behind black, whatever its far side. [design, #5771]

While a crossing is under way, a second Activate is ignored, and movement, looking, the
Pip-Boy and the prompt are locked; fighting, view mode and sneaking are not (locking them
would holster the weapon, switch the view or stand the player up). The held black hides
while a menu is up. A crossing counts as travel for the autosave after travel, which
waits until it is over. [design, #5771]

## 6. Constants

| Constant | Value | Where |
|---|---|---|
| `UPRIGHT_MIN` | 0.98 | fnv-world doorway.rs |
| `SELECT_PERIOD` | 0.2 s | seamless::stage |
| `STAGE_NEAR` / `STAGE_FAR` / `RELEASE_AFTER` | 800 / 1200 / 3 s | seamless::stage |
| `NEARER` / `DWELL` | 0.75 / 0.5 s | seamless::stage |
| `RAY_SLACK` | 64 | seamless::stage |
| `FADE_OUT` / `FADE_IN` | 0.18 s / 0.25 s | seamless::fade |
| `WATCH_SECS` | 15 s | seamless::fade |
| `FADE_Z` | 199 (under the loading screen's 200) | seamless::fade |

All [design, #5771].

## 7. Log

- `seamless: staging <dest> for door 0x…` (`, loaded already behind door 0x…` for another
  door into the place staged); `seamless: staged <dest> ready in <ms> ms`;
  `seamless: released <dest>: <why>`.
- `seamless: door 0x… cuts to <dest>`; `seamless: door 0x… holds black until <dest> is
  ready (<why>)`; `seamless: still black for door 0x… after <s> s, waiting for <what>`;
  `seamless: crossed 0x… into <dest> (<Cut|Held>, <n> frames and <s> s from E)`.
- `seamless: door 0x… travels behind black (<why>)`; `seamless: door 0x…, activated by a
  script, travels behind black`; `seamless: behind black for <destination>`;
  `seamless: behind black: still waiting for <what> after <s> s`; `seamless: behind black
  for <s> s`. A loading screen logs `loading screen up: …` and none of these.

## 8. Known limits

- A door a script activates goes behind black even when its far side is staged and
  ready (§5). Gomorrah's inner door, Freeside's gates and the Strip's gates have such
  scripts. [design, #5771]
- The world goes on under a held black (§5). [design, #5771]
- Two exteriors are never live at once, and only one place is staged at a time. [owner
  2026-12-04]
- Co-op sessions keep the loading screens. [owner 2026-12-04]
- Not yet checked in game (the smoke scenarios `seamless-door-*` and `seamless-gate-*`).
