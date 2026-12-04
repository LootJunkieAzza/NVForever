# Seamless doors (#5771)

Load doors that open onto the live other side: the door opens, the place beyond is drawn
through the doorway, the player walks through with no loading screen, and shots, actors
and sounds cross the open doorway. An NVF Features row, off by default.

Nothing here describes the original game, which shows a loading screen at every load
door. Every rule below is NVForever's own design and is tagged `[design, #5771]`;
counts from the masters' data are `[observed: fnvtool sim seamless-doors]`.

References the owner gave: the Fallout 3 seamless door mods
(https://youtu.be/_CdFARVP6xA?t=210) and the Skyrim interior/exterior portal
(https://www.youtube.com/watch?v=oX8TIlW8eA4). Neither was read for code; they show the
look wanted.

## 1. Owner decisions (2026-12-04)

- NVForever only, no stock-game plugin. The decompilation in `D:/fnv_decomp` is not
  needed and not used. [owner 2026-12-04]
- Seamless links: exterior to interior, interior to exterior, interior to interior.
  Worldspace gates and same-worldspace teleports keep the loading screen. [owner]
- Doors with their own Open and Close sequences play them. Single-leaf doors without
  sequences get a generated swing about the leaf's vertical edge. Every other eligible
  door (double doors, gates, ladders, hatches, elevators, force fields) goes through at
  once behind a short fade, with no loading screen, using the pre-loaded far side. [owner]
- Settings row `seamless-doors`, NVF Features › World Interaction, off by default. Off is
  today's behaviour exactly. [owner]
- Co-op sessions keep classic doors. [owner]

## 2. Places

- At most two places are live: the **current** place (the player's) and one **staged**
  place, the far side of one eligible door near the player. [design, #5771]
- The resources that mean "the current place" keep that meaning: `nvf_play::Location`,
  `nvf_play::phys::PhysState`, `nvforever::world::Streamer`, the sky's interior state, the
  sim player's cell and pose, `fnv_game::Game`'s loaded cells. A crossing never resets
  them; it swaps their contents with the staged ones (`PlaceSwap`, one exclusive system),
  sends no `Travel`, shows no loading screen and despawns nothing. [design, #5771]
- The staged place lives in `nvf_play::seamless::Staged`, `nvf_play::phys::StagedPhys` (a
  second rapier world), `nvforever::world::StagedStreamer`, and its render entities under a
  second world root. [design, #5771]
- After a crossing the place left becomes the staged place: the arrival door's partner is
  the door just used, so walking back loads nothing. [design, #5771]
- Saves never hold staged state; a load starts with nothing staged. [design, #5771]

## 3. Door geometry (`crates/fnv-world/src/doorway.rs`)

- `DoorFrame`: `origin` (bottom centre of the opening on the leaf's mid-plane), `n` (unit
  horizontal normal towards the front, the side arrivals stand on), `half_width`,
  `height`. Local axes `u = (-n.y, n.x)`; `local(p) = (u·(p-o), n·(p-o), p.z-o.z)`.
  [design, #5771]
- `door_frame` builds it from the placement and the DOOR record's OBND: the thinner
  horizontal axis of the bounds is the normal, flipped to face the arrival marker; no
  frame when the door's up axis leans past `UPRIGHT_MIN = 0.98` or the bounds are empty.
  [design, #5771]
- `PairTransform` maps door A's place onto door B's: A's opening onto B's, turned half a
  turn about +z (`Rz(yaw)·n_A = -n_B`), floors meeting at the openings' bottoms. In front
  of A maps to behind B; behind A to in front of B. Headings are the game's compass
  headings, clockwise from +Y, so `heading_deg(h) = h - yaw` (a unit test pins this
  against `transform::ref_rotation`). [design, #5771]

## 4. Door classes

`classify` gives `Instant` with the first failing rule's reason, in order: [design, #5771]

1. the door has a frame ("not upright or no bounds");
2. none of the DOOR flags Minimal Use, Hidden, Sliding, Automatic ("flag");
3. no sequences other than Open and Close ("other sequences");
4. the arrival marker (the partner's XTEL position) in the frame: `|u| <= half_width + 64`,
   `0 < n <= 256`, `-24 <= z <= 72` ("marker");
5. width 40..=160, height 100..=260 ("size").

Then Open+Close sequences give `Sequenced`; else a thickness of at most 24 and at most
0.3 of the width gives `Leaf`; else `Instant` ("not a single leaf"). A pair is `Walk`
when both doors are `Sequenced` or `Leaf`, `Instant` when either is `Instant`; links that
are not seamless, or whose partner does not lead back, stay classic. [design, #5771]

The class is final once the staged place is ready, with the doors as drawn: the far door's
sequences as its model has them, this side's as its collision read them (a door too thick
for a leaf that has Open and Close sequences is `Sequenced`), and a door drawn without a
rig counts as `Instant` on either side. A load door is drawn with a rig only while the row
is on: one whose cell was drawn before stays static until its cell is drawn again, and its
pair fades. [design, #5771]

The plan's first ranges were marker height -12..60 and width 40..130. The survey of
2026-12-04 found 40 markers 13-24 units below the opening, 9 at 60-72 above it, and
single doors whose bounds take in their frame at 130-152 wide (double doors from 171), so
those two ranges were widened (owner contingency: "widen only that range and record the
value"). [observed: fnvtool sim seamless-doors, the ten masters]

Survey of the ten masters after widening [observed: fnvtool sim seamless-doors]:

| | count |
|---|---|
| ExteriorInterior / InteriorExterior | 488 / 488 |
| InteriorInterior | 274 |
| WorldGate | 106 |
| SameWorld | 22 |
| class walk / instant / classic | 494 / 754 / 130 |
| kind sequenced / leaf / instant | 269 / 347 / 762 |
| reasons on interior links: flag / marker / no frame / other sequences / size | 195 / 62 / 196 / 12 / 222 |

The Nipton town hall's inside door 0x00130C7D is `sequenced`; its outside door
0x00130CFF measures 254 wide and is `instant` ("size"), so that pair fades. Doc Mitchell's
inside door 0x00103E61 is `leaf`; its outside door 0x00103E69 fails "marker" (the marker
stands 180 in front and 56 below), so that pair fades too. [observed]

## 5. Render isolation: fixed layer slots

| Slot | Place layer | Water layer | Decal layer |
|---|---|---|---|
| A | 0 | 1 | 12 (today) |
| B | 5 | 6 | 24 |
| C | 27 | 32 | 33 |

- The exterior place is always slot A; interiors take B or C, whichever the other live
  place does not hold, so the exterior-only families (sky, LOD, distant water, grass,
  imposters, distant lights) never change layers. With the row off there is one place, in
  slot A, as today. [design, #5771]
- `PORTAL_COMPOSITE_LAYER = 34` is seen only by the main camera. [design, #5771]
- `SlotAware` is a marker: `follow` re-slots each camera's and light's own layers every
  frame (`twin` maps every slot's place, water and decal layers to the current slot's), so
  runtime writers such as the mirror camera's flat-cloud layer are not undone. An entity
  keeps its `PlaceLayered` slot until a `Retag` marks it, so a released place's cells,
  despawning over frames, never drop onto the current place's layers. [design, #5771]
- Room culling resets (every hidden mesh restored, `Rooms` cleared) when
  `PlaceSlots.current` changes, which every crossing does. [design, #5771]
- An exterior in another worldspace than the one drawn is never staged: such a door keeps
  its loading screen. [design, #5771]
- Staged residents are drawn at their navmesh feet; particles and add-on sounds of
  emitters under the staged root stay silent until the portal shows them (phase 4).
  [design, #5771]

## 6. Physics

- The staged place has its own `PhysState` (own world, loader, cells, space, doors, NPCs);
  no collider is tagged by place, so every existing filter stays correct. [design, #5771]
- The player's character is handed from one world to the other at a crossing. [design]
- The doorway passage lets the capsule pass the wall behind an open door: a per-character
  bypass of the references that block the opening, for horizontal sweeps only. [design]
- The staged world streams its cells on the loader thread (`stream_ahead`), never on the
  main thread, and counts as ready when the full 3×3 around the arrival is in
  (`ready_around`). It steps only while it has awake dynamic bodies or characters.
  [design, #5771]
- With the row on, load doors whose link is seamless are built as doors that open (cells
  loaded before keep theirs static): one with Open and Close sequences poses its collision
  from them as an in-place door does; a single leaf's collision bodies are keyframed and
  turned as one piece about its hinge, as its drawing is (`fnv_collide::swing`). Both
  follow the door's clock (`nvf_play::doors::Doors`), which only the renderer registers for
  a load door, with its rig; their moving parts are not solid while they swing. Each place's
  world poses its own doors. [design, #5771]

## 7. Activation

- A seamless door whose staged place is ready is activated with its teleport deferred:
  the sim does not move the player; the swap does, then runs the arrival bookkeeping
  (`Game::complete_door_crossing`). [design, #5771]
- A door whose own script calls `Activate` goes through `activate_scripted`, which is not
  deferred: it travels the classic way, with the loading screen. [design, #5771]
- With nothing staged and ready, the door travels the classic way. [design, #5771]
- While a crossing fades, a second Activate is ignored, and movement, looking, the
  Pip-Boy and the prompt are locked; fighting, view mode and sneaking are not (locking
  them would holster the weapon, switch the view or stand the player up). The fade hides
  while a menu is up. [design, #5771]
- Doors with no upright frame (hatches, missing bounds) are selected through an opening
  at the door facing its arrival marker, so they can stage and fade. [design, #5771]
- After a faded crossing the place left stays `Fading` until the fade-in ends, then is
  `Ready` again. [design, #5771]
- A ready Walk pair opens both its doors on their clock when activated (a door with Open
  and Close sequences plays them; a single leaf swings a quarter turn over
  `LEAF_SWING_SECS`), and once the activated door stands open the crossing goes through
  behind the fade, as an Instant pair's does at once, until the player walks through
  (phase 5). Activating a pair that is opening or open does nothing. A door that stops
  heading open while its pair opens (a script shut it) calls the crossing off.
  [design, #5771]
- A leaf's hinge and side are chosen when its pair is ready. It hinges on the end of its
  opening whose open footprint (the leaf turned a quarter turn to the side it opens to,
  kept 2 units inside the opening's sides and top and 16 above its bottom) overlaps nothing
  fixed in its own place's world (the door itself, actors, moving bodies, the landscape and
  what a character walks through left out); both ends free, or neither: the `+u` end. The
  door in the current place opens to its back, behind the doorway; its partner to its
  front, into the room beyond. A crossing keeps each leaf's swing (the sides trade places),
  and a leaf takes a new swing only while it is shut. [design, #5771]
- An open pair closes once the player has been more than 250 units from both openings
  for 1.5 s with no actor's character in either doorway (the opening's width, a leaf's
  sweep before and behind it, from 32 under its bottom to its top), and as soon as its
  staged place is released or another door's takes its place. [design, #5771]

## 8. Constants

| Constant | Value | Where |
|---|---|---|
| `UPRIGHT_MIN` | 0.98 | doorway.rs |
| marker side / front / height | 64 / 256 / -24..72 | doorway.rs |
| width / height | 40..=160 / 100..=260 | doorway.rs |
| leaf thickness | ≤ 24 and ≤ 0.3 width | doorway.rs |
| selection rate | 5 Hz | seamless::stage |
| `STAGE_NEAR` / `STAGE_FAR` | 800 / 1200 (3 s) | seamless::stage |
| `DWELL` | 0.5 s, ≥ 25 % nearer | seamless::stage |
| `FADE_OUT` / `FADE_IN` | 0.18 s / 0.25 s | seamless::fade |
| `LEAF_SWING_SECS` | 1.0 s | doors.rs |
| close behind | > 250 from both openings for 1.5 s | seamless::pair |
| open footprint inset / floor | 2 / 16 | seamless::pair |
| doorway below an opening (actors) | 32 | seamless::pair |
| `CLIP_MIN` | 2.0 | portal.rs |
| shot `MAX_CROSSINGS` | 2 | fnv-combat |

All [design, #5771].

## 9. Known limits

- Water seen through the portal uses the current place's reflection. [design, #5771]
- The portal view has no haze or aerial fog extras, no volumetric clouds and no room
  culling. [design, #5771]
- TAA, DLSS and SGSR2 may ghost the doorway when moving fast; FSR gets the reactive mask.
  [design, #5771]
- Light does not pass from one place into the other. [design, #5771]
- In third person, before the swap, the part of the body past A's plane is replaced by the
  portal image. [design, #5771]
- Not handled: two exteriors at once (worldspace gates), more than one staged place,
  co-op. [owner 2026-12-04]
