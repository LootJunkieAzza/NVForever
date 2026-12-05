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
   `0 < n <= 256`, `-96 <= z <= 72` ("marker");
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
those two ranges were widened to -24..72 and 40..160 (owner contingency: "widen only that
range and record the value"). [observed: fnvtool sim seamless-doors, the ten masters]

The marker's floor then went from -24 to -96 (2026-12-04, from the owner's playtest: the
saloon's second outside door 0x00106372 faded because its marker stands 38.8 below the
opening, at the foot of the porch steps). Walking maps opening bottom onto
opening bottom, so the marker only has to show which side is the front. 25 markers of the
seamless links stand 24-83 below the opening; the next lower one stands 371 below. Of the
44 doors still failing "marker", 27 have the marker more than 72 above the opening, 11
more than 256 in front, 2 to the side, 1 behind, 1 below -96 and 2 have none.
[design, #5771; observed: fnvtool sim seamless-doors, the ten masters]

Survey of the ten masters after widening [observed: fnvtool sim seamless-doors]:

| | count |
|---|---|
| ExteriorInterior / InteriorExterior | 488 / 488 |
| InteriorInterior | 274 |
| WorldGate | 106 |
| SameWorld | 22 |
| class walk / instant / classic | 512 / 736 / 130 |
| kind sequenced / leaf / instant | 276 / 349 / 753 |
| reasons on interior links: flag / marker / no frame / other sequences / size | 195 / 44 / 196 / 12 / 231 |

The Nipton town hall's inside door 0x00130C7D is `sequenced`; its outside door
0x00130CFF measures 254 wide and is `instant` ("size"), so that pair fades. Doc Mitchell's
inside door 0x00103E61 is `leaf` and his outside door 0x00103E69 `sequenced` (its marker
stands 180 in front and 56 below), so that pair walks. The saloon's second outside door
0x00106372 and its inside partner 0x00107C78 are both `sequenced`: a walk pair. [observed]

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
- Staged residents are drawn at their navmesh feet; particles of emitters under the staged
  root wait for the portal to show them (phase 4); their add-on sounds are heard through the
  open doorway only (§11). [design, #5771]

## 6. Physics

- The staged place has its own `PhysState` (own world, loader, cells, space, doors, NPCs);
  no collider is tagged by place, so every existing filter stays correct. [design, #5771]
- The player's character is handed from one world to the other at a crossing. [design]
- The doorway passage (`fnv_phys::doorway`) lets the capsule pass the wall behind an open
  door. While a Walk pair is open to at least half its swing (`OPEN_ENOUGH`, the less open
  door's share of its Open sequence), the player's character carries the passage of the door
  in the current place while it stands in it: its centre within the opening's width less its
  radius (2 units of slack), from `back` behind the opening's plane to `front` in front of
  it, its feet from 24 under the opening's bottom up to its top. At a step that starts there,
  the references whose collision lies in that box (the wall behind a door set in a solid
  facade, the frame, the leaf, the floor; never actors, moving bodies or the landscape) do
  not stop its horizontal sweep; its support, its vertical move and its settling still meet
  them, the move is made in two phases (horizontal, then vertical), and its centre is kept
  within the opening's width, so it never walks into the wall beside the opening.
  [design, #5771]
- `front` = radius + 8. `back` = the far face of what stands behind the opening plus the
  radius: where three rays cast back towards it from 64 behind, through its middle at a
  quarter, a half and three quarters of its height, first meet something (the door left
  out). A pair's two passages take the narrower opening's width, so a character within one
  is within the other after the crossing. They are found when the pair is ready, each in its
  own place's world, and again after each crossing (`nvf_play::phys::doorway_for` for any
  character). [design, #5771]
- The staged world streams its cells on the loader thread (`stream_ahead`), never on the
  main thread, and counts as ready when the full 3×3 around the arrival is in
  (`ready_around`). It steps only while it has awake dynamic bodies or characters.
  [design, #5771]
- With the row on, load doors whose link is seamless are built as doors that open (cells
  loaded before keep theirs static until their pair is staged, when they are built again).
  A door of a staged Walk pair poses its collision by its pair's swing (§7), as its drawing
  is (`fnv_collide::swing`): a single leaf's keyframed bodies turn as one piece about its
  hinge; a door with Open and Close sequences turns its bodies on what its Open sequence
  moves about the same hinge, from their stored pose, or plays that sequence to its quarter
  turn. All follow the door's clock (`nvf_play::doors::Doors`), which only the renderer
  registers for a load door, with its rig, on the swing's timing; their moving parts are
  not solid while they swing. Each place's world poses its own doors. [design, #5771]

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
- A ready Walk pair opens both its doors on their clock when activated: each door's leaf
  swings exactly a quarter turn over `LEAF_SWING_SECS`, a door with Open and Close sequences
  too (it does not play them: what its Open sequence moves turns, its frame standing; only
  when that part cannot be told from the rest does the sequence play, up to the time its
  part has turned a quarter turn, there and back), and the DOOR records' own sounds play.
  The pair stands open: the player stays where they stand and sees the place beyond through
  the doorway. Activating a pair that is opening or open closes both doors, unless the
  player or an actor stands in either doorway itself (within the opening's width, its
  capsule within 8 units of where a leaf stands shut); the log says why it stays open.
  A door that stops heading open while its pair opens or stands open (a script shut it)
  makes the pair ready again. [design, #5771]
- The player crosses by walking through: when the eye (first person; the stepped capsule's
  centre in third person) goes from in front of the plane of the door here to the plane or
  behind it, within the opening, with the pair open to at least half its swing. The swap has
  no fade: the player goes on from where the pair's map takes their feet, a grounded player
  set on the floor there (the map keeps the height above the frame's bottom, and the two
  floors need not sit alike under their frames: 9.2 units at the saloon; the view eases onto
  it, log `seamless: arrival settled <dz> units onto the floor`), at their speed
  (the movement's springs turned with them), the heading turned, the pitch kept, and the
  arrival bookkeeping runs without bringing the followers (phase 7 makes them walk). The
  side counts as in front only from 1 unit in front of the plane. The pair's map takes a depth
  in front of one door to the same depth behind the other, so the crossing leaves the eye on
  the plane of the door arrived at, and the eye moves there while the player stands: it is the
  arms rig's camera node, off the body's axis (the feet were 5-7 units past the saloon door's
  plane when it went through [observed: the swaps' logged feet, four walks in, 2026-12-04]),
  so it goes round the feet as the view turns, and the clips move it. A crossing back through
  the door arrived at within 0.5 s of the last walked crossing, or with the feet within 16
  units of where it put them, needs the movement keys to ask for at least a fifth of a key's
  way towards the plane; else it is refused (logged `seamless: crossing refused: …`, at most
  once in 2 s) and the eye still counts as in front, so keys towards the plane later cross at
  once. Nothing moves the player off the plane on arrival. The pair stays open behind the
  player, seen from the place entered, so walking back crosses the same way. While the player
  stands in an open doorway's passage, the row turned off, a co-op session or a door disabled
  waits, as a fade does. [design, #5771]
- After a walked crossing, while the player's feet are within 200 units in front of the
  door arrived at, the third-person camera slides along its boom to stay 8 units in front
  of that door's plane (at most 8 ahead of the boom's start), never behind the wall the
  player came through. [design, #5771]
- A pair's swings are chosen when it is ready, with one hinge for the pair: the near
  door's leaf hinges on one end of its opening and its partner's on the end the pair's map
  takes that end to (the near door's `+u` end with the far door's `-u` end), so the far leaf
  seen through the doorway stands where the near one would. The near door hinges on its
  right edge seen from its front (`+u`), as a door does in life [owner 2026-12-04], when
  both leaves' open footprints there (a leaf turned a quarter turn to the side it opens to,
  kept 2 units inside the opening's sides and top and 16 above its bottom) overlap nothing
  fixed in their own places' worlds (the door itself, actors, moving bodies, the landscape
  and what a character walks through left out); else on its left when that side is free
  (the log names what blocks the right); else no leaf swings and the pair goes through
  behind the fade, never swinging a leaf through a wall. A door with sequences hinges on
  that end of the bounds of what its Open sequence moves (its frame left out), a single leaf
  on that end of its DOOR record's bounds, on the face away from the side it opens to, so
  that open it stands wholly beside the opening, none of it in the way [owner 2026-12-04].
  The door in the current place opens to its back, behind the doorway; its partner to its
  front, into the room beyond. A crossing keeps each leaf's swing (the sides trade places),
  and a leaf takes a new swing only while it is shut. [design, #5771]
- An open pair closes once the player has been more than 250 units from both openings
  for 1.5 s with no actor's character in either doorway (the opening's width, a leaf's
  sweep before and behind it, from 32 under its bottom to its top), and is then ready again;
  and as soon as its staged place is released or another door's takes its place.
  [design, #5771]

## 8. Constants

| Constant | Value | Where |
|---|---|---|
| `UPRIGHT_MIN` | 0.98 | doorway.rs |
| marker side / front / height | 64 / 256 / -96..72 | doorway.rs |
| width / height | 40..=160 / 100..=260 | doorway.rs |
| leaf thickness | ≤ 24 and ≤ 0.3 width | doorway.rs |
| selection rate | 5 Hz | seamless::stage |
| `STAGE_NEAR` / `STAGE_FAR` | 800 / 1200 (3 s) | seamless::stage |
| `DWELL` | 0.5 s, ≥ 25 % nearer (a door into the place staged already: at once) | seamless::stage |
| `FADE_OUT` / `FADE_IN` | 0.18 s / 0.25 s | seamless::fade |
| `LEAF_SWING_SECS` | 1.0 s | doors.rs |
| close behind | > 250 from both openings for 1.5 s | seamless::pair |
| open footprint inset / floor | 2 / 16 | seamless::pair |
| doorway below an opening (actors) | 32 | seamless::pair |
| `OPEN_ENOUGH` (walk through, cross) | 0.5 of the swing | seamless::doorway |
| passage front / back reach / side slack / below | radius + 8 / 64 / 2 / 24 | fnv-phys doorway.rs |
| crossing `SIDE_MARGIN` / back `BACK_SECS`, `BACK_UNITS` / `TOWARDS_MIN` | 1 / 0.5 s, 16 / 0.2 of a key's way | seamless::crossing |
| walked-in camera front / reach | 8 / 200 | control.rs / seamless.rs |
| `CLIP_MIN` | 2.0 | portal.rs |
| shot `MAX_CROSSINGS` | 2 | fnv-combat |

All [design, #5771].

## 8a. Portal, shots and actors

- **Portal** (`engine/nvforever/src/portal.rs`, `portal.wesl`): drawn while the pair is
  opening or open, and while door A's clock is not back at rest closed (so the closing
  swing never shows what lies behind door A). The composite is drawn first among the main
  view's blended things and writes the depth where the pixel's ray meets door A's plane,
  so blended things before the doorway (glass) draw over it and those behind A's plane (a
  stain decal over the door) do not show in it. Its depth test against the prepass is
  relative (1e-4 of the distance). The portal camera has a depth prepass for the staged
  place's decals. [design, #5771]
- **Exterior streaming** (`engine/nvforever/src/exterior_view.rs`): the exterior's distant
  content streams around the exterior's eye (the main camera outdoors; carried through the
  pair while the portal shows the exterior; else the arrival at eye height), into the
  exterior's own root and streamer. Distant LOD stays on while an exterior is current or
  staged. [design, #5771]
- **Shots** (`crates/fnv-combat/src/projectile.rs`, `engine/nvf-play/src/combat.rs`): a shot
  that passes the open opening before hitting anything is carried into the other place by
  the pair's map and flies on; at most two crossings, a third is a wall. Shots in flight
  flip place at a crossing. A blast near the open opening reaches actors on the other side
  that can be seen through it, at full radius around the mapped centre. Staged actors have
  hit volumes in the staged world. [design, #5771]
- **Actors** (`engine/nvforever/src/residents/seamless_walk.rs`, detection, NPC combat): an
  NPC whose route takes it through the staged Walk pair opens both doors, walks through
  carrying the doorway passage, and moves to the other place's physics and root when its
  centre crosses the plane; no fade. It goes the classic way when a door has no rig, the
  opening is too narrow for it, or it is not through within 10 s. Followers within 1500
  walk after the player; any still behind after 10 s, or when the pair closes, are brought.
  Actors see, hear and shoot across only through the open opening (sight split at it);
  melee across is impossible. [design, #5771]

## 9. Known limits

- Water seen through the portal uses the current place's reflection. [design, #5771]
- The portal image is unjittered inside the jittered main view; effects after the main pass
  read the depth behind door A for the doorway's pixels; the first opening may draw a few
  blank frames while its shader variants compile. [design, #5771]
- A body killed in the staged place ragdolls only once it is the current place; staged
  actors get no dismemberment gore; radiation zones, gas and debris act in the current
  place only. [design, #5771]
- The portal view has no haze or aerial fog extras, no volumetric clouds and no room
  culling. [design, #5771]
- TAA, DLSS and SGSR2 may ghost the doorway when moving fast; FSR gets the reactive mask.
  [design, #5771]
- Light passes between the places only through an open Walk pair (§10); an Instant pair
  passes none. [design, #5771]
- In third person, before the swap, the part of the body past A's plane is replaced by the
  portal image. [design, #5771]
- A doorway's passage never passes the landscape: where the landscape itself stands in a
  Walk door's opening, the player stops at it. [design, #5771]
- Not handled: two exteriors at once (worldspace gates), more than one staged place,
  co-op. [owner 2026-12-04]

## 10. Light spill (`engine/nvforever/src/light_spill.rs`)

Each place keeps its own lights, so the lamps of a lit building lit nothing outside its open
door. While the staged pair's doors are open, the light that reaches the far opening comes
out of the near one. For open Walk pairs this lifts §9's "Light does not pass from one place
into the other". [design, #5771]

- **When**: while the staged pair is open by its doors' clock (opening, open, or left open
  after a crossing until it closes behind the player), scaled by the pair's openness: the
  less open of its two doors, a door with no clock counting as shut. Instant pairs never
  open, so nothing spills from them. [design, #5771]
- **The light**: one point light in the current place, hung under the current world root so
  that `place_layers::tag` puts it on the current place's layer slot. It stands
  `SPILL_BACK = 24` units behind the near opening's plane and `SPILL_HEIGHT = 40` above its
  bottom: low, so the ground by the threshold is lit far brighter than the road, and behind
  the facade, so the wall around the door faces away from it and stays dark. A spot light
  there, its cone through the opening's corners, lit nothing in the game (the run of
  2026-12-04 at the Prospector Saloon; a point light at the same place lit the porch). It
  casts lamp shadows when the ALC shadows row picks it (`ShadowSource`, ranked with the
  placed lights). [design, #5771]
- **What it carries**: every point and spot light shown under the staged root whose range
  reaches the far opening's centre from in front of it, plus the far place's own light at
  the opening. Each lamp adds its colour × intensity × the lights' attenuation at that
  distance (the game's `1 − (d/R)²`, or the Physical lighting row's curve) × the cosine to
  the opening's normal × a spot light's cone. An interior's own light is its XCLL ambient
  plus half its directional light at its fade; an exterior's is the daylight below. The
  strongest channel of the sum is the spill's intensity. Its colour is the lamps' when any
  lamp reaches: a room's XCLL light is often a cool blue that stands for the lamps' bounce,
  and the light seen coming out of a lit building is the lamps'. Otherwise the colour is the
  far place's own light's. The sum is multiplied by `SPILL_GAIN = 12` and capped at a
  brightness of 5 (display units, like a placed light's fade): carried faithfully, the
  saloon's one lamp at the door gave its porch about 0.03, which showed nothing; a gain of
  4 washed the porch evenly and 8 lit it half again as bright without a pool reading
  against the night's ambient. The range is what each source still reaches past the opening
  (`R − d`; the far place's own light 512), weighted by what it adds, plus 24, held to
  160..384 — at 256 the game's flat falloff still lit the whole porch and road evenly. It
  follows the lamps' flicker. [design, #5771]
- **Outdoors** (the current place is the exterior) the spill is scaled by how dark it is:
  full with the sun 6° or more under the horizon, 0.2 with it 10° or more up, smooth in
  between. By day the room's light is lost in the daylight. [design, #5771]
- **Indoors with the exterior staged**, the doorway also lets the daylight in. That is the
  sky's ambient colour at its share (0.9) over the half of the sky an opening sees, plus
  the sun's colour (at night the moon's, from where `aim_sun` puts it) at its display
  strength, times how squarely it faces the far opening. It is weak at night, as the
  sky's colours are, and reaches 512. [design, #5771]
- **Goes** when the doors close, the staged place is released or another door's is staged.
  It also goes when the player crosses; the arrived door's pair, still open, then gets its
  own spill. [design, #5771]
- **Not done**: the current place's light does not reach the staged place as the portal
  shows it (the portal camera sees the staged place's own lights only). [design, #5771]
- Log: `seamless: light spill 0x…: <n> lights, intensity <x> (brightness <b>)` once per
  spill (`, with daylight` or `, with the room's light` when the far place's own light is in
  it; `<x>` in Bevy lumens, `<b>` in display units, both at full openness), and
  `seamless: light spill 0x… off: <why>`.

| Constant | Value | Where |
|---|---|---|
| `SPILL_BACK` / `SPILL_HEIGHT` | 24 / 40 | light_spill.rs |
| `SPILL_GAIN` / `SPILL_MAX_BRIGHTNESS` | 12.0 / 5.0 | light_spill.rs |
| `RANGE_MIN` / `RANGE_MAX` / `GLOW_REACH` | 160 / 384 / 512 | light_spill.rs |
| `SKY_VIEW` / `ROOM_DIRECTIONAL` | 0.5 / 0.5 | light_spill.rs |
| `NIGHT_BELOW` / `DAY_ABOVE` / `DAY_SHARE` | -6° / 10° / 0.2 | light_spill.rs |

All [design, #5771].

## 11. Sound through the open doorway (`engine/nvf-play/src/seamless/hearing.rs`)

Each place keeps its own sounds, so nothing of the staged place was heard, not even with its
door standing open: the Prospector Saloon's radio started only once the player had walked
in, and a line said inside was out of hearing, "in another cell" [observed: smoke runs of
2026-12-04]. While the staged pair stands open, the staged place is heard through it.
[design, #5771]

- **Where**: a sound of the staged place is heard in the current place where the pair's map
  turned back carries it (`map.inverse().point(at)`): what is in the room beyond the far door
  is heard behind the door here, as the portal shows it. The map keeps distances, so each
  sound falls off as it would in its own place. [design, #5771]
- **How loud**: its own loudness at that carried place (its record's curve, the voice's
  fall-off, the radio template's) times the doorway's share, `portal_gain`: the pair's
  openness (the less open of its two doors on their clock) × 1 when the straight line from the
  listener's eye to the carried place passes the opening (grown by 2 units), ×
  `BLOCKED_SHARE` = 0.25 when it does not (heard round the doorway's side). [design, #5771]
- **Nothing** while the pair is shut or one of its doors has no clock (an Instant pair, a
  door drawn without a rig): the staged place is silent, as before. Nothing either from
  behind the far door's own plane (carried in front of the door here: beyond the far room's
  wall), nor for a listener behind the door's plane outside its opening (round the back of
  the building). A listener up to `IN_OPENING` = 32 units behind the plane, within the
  opening, stands in it and hears all of it: a walked crossing leaves the eye on the plane,
  and in third person the capsule's centre crosses, not the eye. A pair whose two doors are
  in one place is heard where its sounds are already. [design, #5771]
- **What**: the steps, keys, rustles, jumps, landings, creature loops, hits and deaths of the
  actors drawn in the staged place (their ground found in its physics); the sounds of the
  doors drawn there, the pair's far door among them (its Open sound starts while the pair is
  all but shut and is barely heard; its Close sound is heard); the objects' own sounds in
  reach of the listener's eye carried into the staged place; its sound markers (placed loops
  and random sounds); its speakers' lines, with their subtitles while what comes through is
  loud enough (`SUBTITLE_MIN_GAIN` on the voice's gain times the share); its radio receivers
  and actors made radios; combat's shots, blows, impacts and blasts there; its add-on nodes,
  the projectiles flying there (`ShotVisual::place` 1), its actors' held weapons' idles and
  the magic effects on them. [design, #5771]
- **At a crossing** the two places trade (`PlaceSwap`): the ambient flips the staged-place
  mark (`STAGED_SOURCE`, bit 56 of a source's or marker's key) on every loop it plays, the
  radios keep theirs (keyed by reference) and lines keep playing (keyed by speaker), so what
  is still heard plays on, not started again; what is no longer heard fades out as any loop
  does. A source that goes through the doorway itself (a shot, an actor walking through)
  keeps its loop under the other place's key. [design, #5771]
- **Not changed**: the music, the cell's background loop and the region sounds follow the
  current place (`Location`) as before. [design, #5771]
- **Not done**: the knocks of loose bodies in the staged place and its water's sound. The
  sound cover (`crate::sound_cover`) counts a one-shot heard through the doorway at its
  record's loudness. [design, #5771]
- Log: `seamless: heard 0x<ref> through door 0x<door> at gain <g> (<what>)` the first time a
  source is heard through the doorway (at debug when it is heard again after a pause), and
  `ambient: a seamless door: <n> loops kept, as the places traded` at a crossing.

| Constant | Value | Where |
|---|---|---|
| `BLOCKED_SHARE` | 0.25 | seamless::hearing |
| `OPENING_MARGIN` | 2 | seamless::hearing |
| `IN_OPENING` | 32 | seamless::hearing |
| `STAGED_SOURCE` | 1 << 56 | seamless::hearing |

All [design, #5771].
