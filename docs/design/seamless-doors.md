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
  sequences get a generated swing about the leaf's vertical edge. A double door (two leaves
  meeting in its middle, 120-300 wide) swings both leaves, each on its outer end, when its
  model shows two leaves: its Open sequence moves a part on each side of the middle, or,
  without sequences, its drawing splits there by its connected pieces (one shape may hold the
  frame and both leaves, `offdoorwooddoublestatic.nif`: a piece deeper than a leaf stays as
  the frame, a piece on one side goes with that side's leaf, the handles and hinge plates
  within a leaf's width and height with it, a piece across the middle by its triangles'
  sides; a triangle across the middle, a leaf narrower than half of half the door or lower
  than half its height, keeps the door whole) and its collision is cut there (a body across
  the middle, a slab of triangles or a box or hull, is clipped at the plane into a body for
  each leaf; a sphere, capsule or compound across it keeps the door whole, logged
  `seamless: door 0x… is drawn as two leaves but its collision is one piece …`). A Sliding
  or Automatic door never swings (none of the masters' load doors is Automatic; the one
  Sliding door with no sequence of its own, 0x00133951, keeps the fade); Minimal Use and
  Hidden, an AI hint and a map flag, change nothing. Every other eligible door (gates,
  ladders, hatches, elevators, force fields, a wide door that does not split) goes through at
  once behind a short fade, with no loading screen, using the pre-loaded far side. [owner;
  doubles 2026-12-05; every door 2026-12-05]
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
- A door whose record's OBND measures nothing (all zeros, or flat: `door_shape::measures`) is
  framed by its model's own bounds instead (`door_shape::door_bounds`): the bounds of the
  shapes it draws at rest (hidden shapes, editor markers and helper shapes left out) in the
  renderer and `fnvtool sim seamless-doors`, of its collision in physics. Of the load doors
  on links with an interior, 34 `woodshackdooralt.nif` have an empty OBND, the office doors
  drawn static 52 (`offdoormetalframestatic.nif` 26, `offdoorwoodstatic.nif` 10,
  `offdoorwoodframestatic.nif` 9, `offdoormetalstatic.nif` 7), the tent doors
  `doortentaltnv.nif` 6, `nvgomorrahdoor01.nif` 4; `WastelandMarqueeDoor01`'s (32 doors) is
  31 by 0 by 50, 127 to the side of the cloth flap its model draws 104 wide and 160 high. A
  flat door has a frame too, its thickness 0. [observed: `fnvtool sim seamless-doors`, the
  DOOR records and the models, 2026-12-05] [design, #5771]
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

A door whose model's Open sequence slides, lifts, rolls or tips a piece (a vault's sliding
door, a utility door) is classified by `classify_played` instead: rules 1, 3 and 4, rule 2
without the Sliding flag, and a gate's size (40..=1280 by 100..=640) give `Played`, which
walks with any other kind that walks (§12). [design, #5771]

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
- `NO_MASK_LAYER = 34` (`place_layers.rs`): what holds it reads place code 0 whatever else
  it holds, so the place-aware views draw it whole and light it as the current place, while
  its place layers still decide its shadows (an actor's body or a shot's visual across the
  doorway, §8a rule 10). No camera or light holds it. The place codes
  (`place_layers::place_codes`, bevy_light `NvfPlaceLayers`): each slot's place, water and
  decal layers read its slot's code (A 1, B 2, C 3), slot A's also the layers drawn only
  outdoors (the flat clouds' and the cloud volume's); anything else reads 0. [design, #5771]
- `SlotAware` is a marker: `follow` re-slots each camera's and light's own layers every
  frame (`twin` maps every slot's place, water and decal layers to the current slot's), so
  runtime writers such as the mirror camera's flat-cloud layer are not undone; the
  place-aware views (the main camera, the scope's lens) also get the staged slot's place,
  water and decal layers while the placed view warms or shows (§8a rules 8-9). An entity
  keeps its `PlaceLayered` slot until a `Retag` marks it, so a released place's cells,
  despawning over frames, never drop onto the current place's layers. [design, #5771]
- Room culling resets (every hidden mesh restored, `Rooms` cleared) when
  `PlaceSlots.current` changes, which every crossing does. The meshes and the eye are
  measured in the current place's own game space by its world root's transform
  (`rooms.rs` `current_root`), which on the crossing's frame still holds the placement the
  entered place was drawn by, as its meshes and the camera do: its rooms are right from the
  first frame drawn inside, with no frame of fog. [design, #5771]
- An exterior in another worldspace than the one drawn is never staged: such a door keeps
  its loading screen. [design, #5771]
- Staged residents are drawn at their navmesh feet; emitters under the staged root give
  birth to nothing until their place is current (`particles.rs`); their add-on sounds are
  heard through the open doorway only (§11). [design, #5771]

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
  part has turned a quarter turn, there and back), and the DOOR records' own sounds play; a
  door whose Open sequence slides, lifts, rolls or tips a piece (`Played`, §12) plays its own
  Open and Close on their own timing and sound keys. The pair stands open: the player stays
  where they stand and sees the place beyond through the doorway. Activating a pair that is
  opening or open closes both doors, unless the player or an actor stands in either doorway
  itself (within the opening's width, its capsule within 8 units of where a leaf stands
  shut); the log says why it stays open.
  A door that stops heading open while its pair opens or stands open (a script shut it)
  makes the pair ready again. [design, #5771]
- The player crosses by walking through: when the eye (first person; the stepped capsule's
  centre in third person) goes from in front of the plane of the door here to the plane or
  behind it, within the opening, with the pair open to at least half its swing. The swap has
  no fade: the player goes on from where the pair's map takes their feet, a grounded player
  set on the floor there (the map keeps the height above the frame's bottom, and the two
  floors need not sit alike under their frames: 9.2 units at the saloon's front door, 35 at
  its side door; the drawn height has already moved there on the walk up, below; log
  `seamless: arrival settled <dz> units onto the floor`), at their speed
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
- **The doorway's height blend** (`nvf_play::seamless::crossing` `blend`, `phys::step_lift`
  `StepLift::aim_doorway` and `feet_set`): through an open Walk pair, the player's drawn
  height changes from the floor here to the floor just past the plane on the walk up to the
  opening, not after the crossing. The floor beyond is looked for in the staged place's
  physics (`PhysWorld::walked_arrival`, the floor a crossing sets the feet on: the walkable
  support nearest the feet's height from half the character's height above to half its
  height below, never an actor or a moving body) at the feet's point of the opening (within
  its width less the capsule's radius, at their height over its bottom) carried by the
  pair's map `BLEND_PROBE` = 8 units past the plane. Walking towards the plane faster than
  `BLEND_TOWARDS` = 10 units/s, the drawn height aims at that floor in full within
  `BLEND_NEAR` = 16 units of the plane, fading to nothing over `max(BLEND_REACH,
  BLEND_PER_UNIT × the floors' height difference)` = max(96, 6 × difference) units beyond
  that and over the capsule's radius beside the opening (none above the opening's top or more
  than half its height below its bottom), times how far the pair is open (its openness over
  `OPEN_ENOUGH`, at most 1); walking away from the plane it aims at the floor here; slower,
  along the plane, or with the feet off the ground, the aim holds. A change of the aim up to
  `BLEND_GRADE` = 0.5 of the ground the feet covered that frame is drawn at once (a ramp
  walked over: about 9° at the saloon's front door, 14° at its steepest at the side door);
  the rest (the pair opening or shutting, the feet turning back, a step in the floor beyond)
  is eased as a step is. So the change is over before the plane: at the crossing the feet set
  on the floor entered move nothing drawn (`feet_set` takes the setting off the aim), and
  walking on from the door arrived at, nothing changes. With the settle eased after the
  crossing instead, the view sank on entering and rose the 9.2 units in half a second (the
  owner: "a small dip in the ground, like we sink a little bit right after walking in",
  2026-12-05). [design, #5771]
- After a walked crossing, while the player's feet are within 200 units in front of the
  door arrived at, the third-person camera slides along its boom to stay 8 units in front
  of that door's plane (at most 8 ahead of the boom's start), never behind the wall the
  player came through. [design, #5771]
- A pair's swings are chosen when it is ready, with one hinge for the pair: the near
  door's leaf hinges on one end of its opening and its partner's on the end the pair's map
  takes that end to (the near door's `+u` end with the far door's `-u` end), so the far leaf
  seen through the doorway stands where the near one would. A leaf's open footprint is the
  leaf turned a quarter turn to the side it opens to, kept 2 units inside the opening's
  sides and top, 16 above its bottom and 16 out from its plane (its first part sweeps
  through its own frame: jambs and trim lapping into the opening, the wall the door is set
  in, often a reference of its own such as a room's corner piece with the doorframe); it is
  blocked when it overlaps something fixed in its own place's world (the door itself,
  actors, moving bodies, the landscape and what a character walks through left out).
  - A building's door (a pair between an exterior and an interior) swings as a house's door
    does: always into the building, whichever side it is opened from (entering, the leaf is
    pushed away; leaving, it is pulled towards the player), hinged on the right seen by
    someone walking in from outside: the outside door on its `+u` end, opening to its back;
    the inside door, the same door seen from inside, on its `-u` end (its left seen from
    inside), opening to its front, into the room [owner 2026-12-04]. Only the inside leaf's
    footprint in the room is looked at: behind the outside door, in the exterior's own world,
    stands the building's shell (at the Prospector Saloon, the right swing was "blocked" by
    the saloon's own model 0x001055E0, behind its door in the exterior [observed: a run of
    2026-12-04, `fnvtool world refs`]). When it is blocked the door hinges on the left seen
    from outside, still swinging in (logged `seamless: door 0x… hinged on the left (seen from
    outside), swinging into the building: the right swing is blocked by …`).
  - Any other pair (two interiors) hinges on the near door's right edge seen from its front
    (`+u`), the near door opening to its back, behind the doorway, its partner to its front,
    into the room beyond, when both leaves' footprints are free; else on its left when that
    side is free (the log names what blocks the right).
  - When neither side is free no leaf swings and the pair goes through behind the fade,
    never swinging a leaf through a wall. A door with sequences hinges on that end of what
    its Open sequence moves (its frame left out), a single leaf on that end of its drawing
    (its collision on its collision's), on the face of the leaf towards the side it opens
    to, so that open it stands wholly beside the opening, its hinge edge against its jamb,
    none of it in the jamb or proud of the wall on the other side [owner 2026-12-04; face
    corrected 2026-12-05]. The face is the leaf's own, measured at its two edges
    (`fnv_world::doorway::hinge_bounds`): its handles stand out of both faces (the saloon
    door's 16 thick over a slab of 6), and hinged on their face the open leaf stood 5 to 6
    units off its jamb, a slit through to the place beyond (owner's playtest, 2026-12-05,
    the saloon and the Bison Steve doors) [observed: the models' shapes; the original's leaf
    nodes turn about the slab's face at its edge]. A double door has no hinge to
    choose: both its leaves open to the same side, each on the outer end of the two leaves'
    bounds on its side of the middle (logged `seamless: door 0x… swings both leaves to its
    front|back, each on its outer end: …`); the drawing's split is logged by the model
    (`<model>: double door drawn as two leaves: …`, or `… not split into its leaves (why)`),
    the collision's by `phys:`. A crossing keeps each leaf's swing (the sides trade places),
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
| height blend `BLEND_NEAR` / `BLEND_REACH` / `BLEND_PER_UNIT` / `BLEND_PROBE` / `BLEND_TOWARDS` / `BLEND_GRADE` | 16 / 96 / 6 a unit of difference / 8 / 10 units/s / 0.5 | seamless::crossing |
| walked-in camera front / reach | 8 / 200 | control.rs / seamless.rs |
| shot `MAX_CROSSINGS` | 2 | fnv-combat |

All [design, #5771].

## 8a. Placed view (`engine/nvforever/src/places.rs`)

The staged place is drawn by the view's own camera at its real place behind door A's
opening (door A: the current place's door of the staged pair; door B: its partner), and each
fragment a place-aware view draws is kept or cut by the place it belongs to and where it lies
against the opening. There is no second camera, no composite and no stand-in light.
`places.rs` holds the rules in Rust, line for line with the shaders' (bevy_pbr
`nvf_places.wesl`), and works out the rows they read (bevy_render `NvfPlaceMask`); the
vendored parts are listed in `engine/vendor/README.md` ("NVForever places"). Simulation and
physics keep each cell's own coordinates; only drawing is placed. [design, #5771]

1. **Placement** (`world.rs` `place_roots`, `staged_placement`). The current place's world
   root draws at `game_to_bevy()`; the staged place's at `bevy_map(map⁻¹) ∘ game_to_bevy()`,
   `map` the staged link's `PairTransform` (current place → staged place), so door B's
   opening lies on door A's. Written after the frame's crossing and staging
   (`apply_place_swap`, `stage_events`) and before transform propagation, only when it
   changes; with nothing staged both roots are `game_to_bevy()`. Readers of a drawn entity's
   own game position take it through its root (`place_to_game`, `game_to_place`;
   `nvf_play::seamless::PlaceFrames`, published after propagation). [design, #5771]
2. **Re-anchor at a crossing.** The same system in the swap's frame: the place entered
   becomes current (`game_to_bevy()`), the place left is placed by the link turned round. The
   camera (`nvf_play::seamless::swap`) and both roots jump by the same rigid transform that
   frame, so every drawn point keeps its place in the view; the screen-space histories still
   cut on `SwapCount`. Log: `seamless: <to> drawn as the current place (slot <slot>), <from>
   kept as the staged place (slot <slot>)`. [design, #5771]
3. **The mask.** Door A's opening `O` is its frame grown by `OPENING_MARGIN` at its sides,
   its top and below its sill, in the plane P whose front normal points into the current
   place; the staged place lies behind P. Each place-aware view (the main camera and the
   scope's lens: `PlaceEye`) tracks `E`, the place its eye is in; `X` is the other. A fragment
   is *through* when it lies on the side of P away from E's and the segment from the eye to it
   meets P inside `O`. **A fragment is drawn iff it is E's and not through, or X's and
   through.** Place code 0 (no place layer: the player's arms and body, the overlays; or
   `NO_MASK_LAYER`, rule 10) is always drawn, and lit as the place it is seen in (rule 10);
   while warming (rule 9) only E's place is drawn.
   Seen from the front, the room shows only through the doorway; door A's leaf and trim behind
   P are cut there and door B's, lined up and mirrored (§7), show instead; parts of the room
   that poke out of the building's shell, and its walls on door B's far side, never show.
   Shadow views carry no mask (their rows are zero): casters are per place already, and a cut
   inside a filtered shadow tap would bleed light round the doorway's edge. [design, #5771]
   - **E** is the current place while nothing shows. While the doorway shows, E changes only
     when the eye's way crosses P inside `O` (the eye on P counts as on E's side), and is
     relabelled at a crossing (the same place, now in the other role). When the doorway
     starts to show, and after a camera jump (the eye moved more than `JUMP` in a frame
     outside a crossing's frame: kill and VATS cameras), E is the staged place iff the eye is
     behind P, within the staged place's bounds (an interior: the box of its shown meshes in
     draw space; an exterior: unbounded) and not within the current interior's box. So the
     picture is continuous as the eye passes P inside `O`, whichever place the physics calls
     current: a crossing, chatter included, changes nothing on screen, and a third-person
     camera still outside after the player walked in sees the street around it and the room
     through the doorway. [design, #5771]
4. **Light** crosses the doorway only through its lit gap, each light keeping its own
   place's shadows: §10. [design, #5771]
5. **Ambient, fog and the rest per place.** Each fragment takes its own place's ambient
   light and fog: the current place's from the view's (`GlobalAmbientLight`, the camera's
   `DistanceFog`), the staged place's from the camera's `NvfStagedLight`, which `sky.rs`
   `staged_sun` fills on every camera with the mask from the staged place's light
   (`interior_light` from `StagedCellLighting`, or `exterior_light`), written only when it
   changes: of its fog the colour and falloff only, no haze and no aerial perspective. The
   haze and the aerial perspective look towards the first sun of the fragment's own place
   (haze.rs `nvf_fog_sun`: two places' suns are in the view); the ambient occlusion's contact
   shadow is the current place's sun's, none for a staged fragment. A fragment of the staged
   place takes none of the current place's own effects: physical lighting's environment map
   (it takes its own place's flat ambient instead), the RTGI volume, the sun-visibility maps
   (cloud and terrain shadows). The image-space grade is each place's own
   (`place_grade.rs`): a pass after the blur grades each pixel by the mask's rule on the
   surface the depth prepass holds there, the room seen through the doorway in the room's
   grade and the rest in the grade of the place the eye is in; the view-wide parts (eye
   adaptation's Target LUM and speed, the light glow) go over from one place's to the other's
   by the eye's distance to the doorway's plane. Over a staged interior, the light the
   transparent shapes add over the doorway (a lamp's light beam in front of the door, glows,
   smoke) takes the grade of the place the eye is in and only the room's surfaces the room's:
   a pass right after the transparent pass keeps the share of each pixel's light they added
   over the opaque frame, copied just before the transparent pass (`place_grade_share.wesl`).
   Until 2026-12-05 the Prospector's porch lamp beam lay over the open doorway at night in the
   room's orange grade, an orange-brown haze over the room (owner's screenshot); the same beam
   over the shut door takes the porch's grade. The room's own transparent shapes seen through
   the doorway take the eye's place's grade too, and over a staged exterior the split is not
   made (its terrain's texture layers and the sky's clouds and stars are drawn in the
   transparent pass). [design, #5771]
6. **Background and sky.** A staged interior's void (the doorway pixels its meshes leave
   empty) shows its fog colour, as its own view would clear to it: `place_backdrop.rs`'s
   backdrop, a quad under the main camera drawn at the far end (no prepass, no shadows, never
   frustum culled) on the staged slot's place layer, so the mask draws it only where the
   staged place shows. Its colour is the staged interior's clear colour (the outdoor one for
   an interior lit as outdoors); it is there from when a staged interior's Walk pair is ready
   to its release, a crossing that stages an exterior, or the row turned off. None for a
   staged exterior, whose sky stands behind the doorway: the sky's parts (dome, clouds, stars,
   moon) are centred on the main camera and turned by the exterior's placement
   (`exterior_view.rs` `SkyAnchor`; no turn while the exterior is current), and the staged
   sun turns with it (§10). They, the flat clouds and the cloud volume read slot A's code, so
   from indoors the mask draws them only through the doorway; the dome is shrunk to nothing
   while no camera sees the exterior. [design, #5771]
7. **Far plane** (`sky.rs` `interior_clip`, `placed_far`): while the doorway shows the
   staged place, the main camera's far plane is the larger of the current place's clip
   distance and the eye's distance to the opening, rounded up to `THROUGH_FAR_STEP`, plus the
   staged place's. [design, #5771]
8. **Cost.** A place-aware view holds the staged slot's place, water and decal layers
   (`place_layers::follow`) only while warming or while the doorway shows: with the doors
   shut nothing staged is drawn or clustered. While it shows, X's meshes whose box lies wholly
   outside the doorway's frustum (beyond P and within the pyramid from the eye through `O`'s
   edges, its sides only while the eye stands more than `CULL_SLACK` from P) leave the view's
   visible list after `CheckVisibility`; never `ViewVisibility`, so shadow views keep their
   casters, and never what has no box or is drawn unculled (the backdrop). So a staged
   exterior seen from inside costs what the doorway shows. With the row on, a place-aware view
   carries `NvfPlaceMask` all the time, so its pipelines take the `NVF_PLACES` key once and
   never change while playing (a key changed in play would specialise every mesh again, and a
   mesh whose pipeline is still compiling is not drawn); with the row off no view carries it
   and the pipelines are as before. [design, #5771]
9. **Warming** (`places::warms`). From when the staged pair is a ready Walk pair (its class
   final, not loading) until `pipeline_gate.rs` reports nothing compiling, after at least
   `WARM_MIN_FRAMES` frames and at most `WARM_CAP_SECS` real seconds (frames are not counted
   while the main menu holds the view), the views hold the staged slot and draw only E's
   place, so every staged mesh in view gets its pipelines before the door opens; nothing is
   through and nothing culled. Once per staged pair: a crossing turns it round and keeps it.
   The doorway then **shows** the staged place (`places::shows`) while the pair is opening or
   open, or while door A's clock is not back at rest closed (swinging shut, or left open
   behind a crossing), so the closing swing never shows what lies behind door A.
   [design, #5771]
10. **Straddlers.** While the doorway shows, the meshes of an actor's body (the box of all
    its shown drawn parts, never a draw-only copy) or of a `Straddler` (a shot's visual in
    flight) whose box crosses P inside `O`, and the door of E's place (door A while E is the
    current place, door B while it is the staged; the other door, lined up with it, leaves the
    views' visible lists), hold `NO_MASK_LAYER` besides their own layers: code 0, drawn whole.
    A body or a shot also holds both places' place layers meanwhile, so both places' lights
    cast it, and stays whole until its box is clear of P, or of `O`, by `STRADDLE_RELEASE`.
    What has code 0 (these, and the player's body and arms, which have no place layer) is lit
    as the place it is seen in (bevy_pbr `nvf_lighting_place`, places.rs `lighting_place`):
    the other place's lights, ambient light and fog where it is through the doorway, else E's.
    So an arm reaching through the doorway takes the room's light past P, a body beside the
    building keeps the street's, and the leaf swung in behind P is lit by the room before the
    crossing as after it (the crossing turns the plane and the roles round together; until
    2026-12-05 code 0 was lit as the current place, and walking in at noon the leaf went from
    sunlit to the room's light in the crossing's frame). While the doorway does not show,
    code 0 is lit as the current place. [design, #5771]

| Constant | Value | Where |
|---|---|---|
| `OPENING_MARGIN` | 2 | places.rs |
| `WARM_MIN_FRAMES` / `WARM_CAP_SECS` | 4 frames / 3 s | places.rs |
| `JUMP` | 64 | places.rs |
| `CULL_SLACK` | 0.5 | places.rs |
| `THROUGH_FAR_STEP` | 256 | sky.rs |
| `NO_MASK_LAYER` | 34 | place_layers.rs |

All [design, #5771].

Logs:

- `seamless: placed view warming for door 0x…`, `seamless: placed view warmed for door 0x…
  in <n> frames (<m> pipelines asked meanwhile)`, `seamless: placed view shows door 0x…
  (<dest>)` (door A; `<dest>` the staged place) and `seamless: placed view off` (places.rs);
- `seamless: eye in <place> (<why>)` when the main camera's E changes, `<why>` one of `the
  doorway shows it`, `through the doorway`, `the camera jumped`, `the doorway no longer
  shows`;
- `seamless: backdrop for door 0x… (slot …)` and `seamless: backdrop off`
  (place_backdrop.rs);
- `sky: the sky dome (with the sun disc and glare) shown through the open doorway` and `sky:
  the camera's far plane at <far> units (through the open doorway: the place beyond it drawn
  to its own clip distance)` (sky.rs; its later changes while the doorway shows at debug);
- `seamless: placed view through door 0x… open: the staged place's lamps light the floor past
  it up to <p> % (0x<lamp>, to <u> units past the sill); the current place's up to <q> % (…)`,
  `light no floor past it` for a place whose lamps reach none of it (place_trace.rs, once each
  time the doorway starts showing a pair; §10 "How far it reaches").

### Tracing a crossing frame by frame

With the places' debug log on, the placed view logs one line a frame
(`engine/nvforever/src/place_trace.rs`) from 10 frames before to 10 after each crossing, each
change of the view's phase or hold, of the place the main camera's eye is in, of the
directional lights that cast shadows, and of what is drawn whole across the doorway. Run with

```
RUST_LOG=info,nvforever::places=debug,nvf_play::seamless::swap=debug
```

(`nvf_play::seamless::swap=debug` adds the swap's own line: where the player and the camera
were carried from and to, and the turn). A line reads `seamless trace f<frame> (<what changed>):`
and then: the two places' slots; each world root as drawn (`current`/`staged`, slot, position
and turn); the main camera (position, heading, pitch, how far it moved since the last frame);
E and its place code; the mask's row 3 (current/staged codes, phase, E staged) and row 4 (the
lit gap's centre and half width, the code whose sun crosses), and `held` while the far side is
held behind the backdrop; the place-aware grade and the view-wide share; whether temporal
anti-aliasing kept or reset its history; each directional light (`Sun`, `StagedSun`, the arms'
light) with its place code, layers, aim and strength, and while it casts its cascades (count,
the nearest one's centre and texel size); which sun cascades were held from an earlier frame;
the lamps casting shadows; the staged place's lamps (how many, how many the views see, and the
one reaching furthest past the doorway's plane); how many meshes the doorway culling took out
of each view; the backdrop; the sky's turn; and what is drawn whole (by reference, with its
layers). With the level off its systems do not run.

`NVF_SEAMLESS_TRACE_SHOTS=<folder>` (with the trace on) also saves the traced frames, and every
frame while the eye is within 48 units of the doorway or something straddles it, as
`<folder>/f<frame>.png`, numbered as the trace lines. A measuring aid: a screenshot every frame
slows the frames down.

What the frames around a crossing showed, and what keeps them alike since (2026-12-05):

- **The sun's held cascades.** Sun shadows draw their farther cascades every second or fourth
  frame and give back the others (shadow_rate.rs). In the frame of a crossing every place moves
  with the camera, and a held cascade showed the casters where they were: walking out of the
  saloon at noon the street's far shadows were the frame before's for a frame (a strip of the
  street 6 % brighter for one frame). A frame in which a world root moves holds no cascade.
- **The staged place's light casts the Sun's shadows.** The staged room's own light cast
  none, so its shadows came on as the player walked in; the staged exterior's sun cast without
  the Sun's anchoring, reach and caster trim. The `StagedSun` now casts as the Sun casts for a
  current place of its kind, on the staged slot's place layer and the player's body's. A
  staged room's light keeps only the Sun's cascades out to the first whose blend into the next
  starts past the room's farthest point from the eye (`sky.rs` `staged_cascades`, the room's
  box made again every 30 frames): the cascades kept are the Sun's own, so the room's shadows
  are the same, and the ones dropped would only have drawn the room's casters again (from the
  saloon's porch it keeps 3 of 4).
- **Temporal histories.** Every crossing started the temporal anti-aliasing's and the
  upscalers' histories over, and the frames after it showed the unsmoothed jitter: with DLSS
  the picture changed 2 to 6 times as much as between other frames for six frames after a walk
  out. A walked crossing keeps them, the last frame carried by the crossing's map (`taa.rs`
  `CrossingRebase`); a crossing behind a fade still starts them over.
- **Bodies in the doorway.** An actor walking through was released from being drawn whole a
  frame at a time as its box touched the doorway's plane again (a flash of the other place's
  light over it), and lost its shadow from the place it left the frame it was handed over. It
  now stays whole until its box is clear of the doorway by a margin, and while whole keeps both
  places' place layers, so it casts in both places' lights.

[design, #5771]

### Exterior streaming, shots and actors

- **Exterior streaming** (`engine/nvforever/src/exterior_view.rs`): the exterior's distant
  content streams around the exterior's eye (the main camera outdoors; carried through the
  pair while the doorway shows the exterior; else the arrival at eye height), into the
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

- Water seen through the doorway shows the current place's reflection; the water's mirror,
  JIP's extra cameras and the minimap draw the current place only. Volumetric clouds,
  physical lighting's environment map, the RTGI volume and the sun-visibility maps (cloud
  and terrain shadows) are the current place's only (§8a rule 5). [design, #5771]
- Nothing beyond an open doorway can be activated or picked from the other side:
  activation and the console's pick look in the current place only. [design, #5771]
- The staged place has no room culling; the doorway culling (§8a rule 8) stands in for it.
  [design, #5771]
- Sunlight through the doorway is shadowed by the exterior's own geometry along its path;
  the building's shell is hollow in the data, so this matches the room [hypothesis, to be
  checked on seamless-door-from-inside's noon frame].
- A body or a shot straddling the doorway is lit fragment by fragment as the place it is seen
  in (§8a rule 10): each fragment takes one place's ambient light and fog, never a blend of
  the two across the doorway. [design, #5771]
- A body killed in the staged place falls as a ragdoll in that place's own physics, its bones
  drawn through the placement (`ragdoll.rs`); the kill camera finds and frames it there
  (`kill_cam.rs`). Staged actors get no dismemberment gore; radiation zones, gas and debris
  act in the current place only. [design, #5771]
- A staged object's animation sound key plays at full volume where the object is drawn,
  not at the doorway's share (`object_anims.rs`; §11). [design, #5771]
- Casings in flight at a crossing keep the current place's physics. [design, #5771]
- Bevy's own fog in-scattering from directional lights, rect lights, the deferred path and
  meshlets are not place-aware (`engine/vendor/README.md`, "NVForever places"); NVForever's
  fogs have no directional colour and it places no rect lights. [design, #5771]
- Light passes between the places only through an open Walk pair's lit gap (§10); an
  Instant pair passes none. [design, #5771]
- A doorway's passage never passes the landscape: where the landscape itself stands in a
  Walk door's opening, the player stops at it. [design, #5771]
- Additive and other blended unlit shapes in front of an open doorway are drawn over what it
  shows, as over a shut door: at the Prospector Saloon at night the porch lamp's beam
  (0x0016B5EB) veils the room seen through the doorway (its area 110.8 grey levels with the
  beam, 31.4 without, at 220 units out, 15° down; over the shut door 109.7 against 51.3).
  Kept as the data asks; how bright the original draws the beam is observer check
  5771-porch-beam. [owner 2026-12-05; observed: NVForever frames of 2026-12-05]
- The leaf drawn in the doorway is the door of the place the eye is in (§8a rule 10), so at a
  walked crossing it changes from one door's model to the other's in the crossing's frame,
  lit alike on both sides. Where the two doors differ, it shows: walking into the Prospector
  Saloon at noon, door A (105 wide, 144 high) gives way to door B (128 by 175, darker wood),
  the right quarter of the picture 5 to 14 grey levels darker from that frame on (21 before
  rule 10's lighting place, 2026-12-05). Showing door B's leaf from outside instead would move
  the change to when the door starts to open, in full view. [design, #5771; observed:
  NVForever frames of 2026-12-05]
- Not handled: two exteriors at once (worldspace gates), more than one staged place,
  co-op. [owner 2026-12-04]

## 10. Light through the doorway (rule 4; `engine/nvforever/src/places.rs`)

Each place keeps its own lights, and light crosses an open doorway for real: the room's
lamps light the porch through it, and the exterior's sun lights the floor just inside. No
stand-in light carries it. The rule is the shaders' (bevy_pbr `nvf_places.wesl`
`nvf_lit_through`, in `apply_pbr_lighting`'s point, spot and directional loops); places.rs
`lit_through` is its Rust twin. [design, #5771]

- **Its own place**: a light lights its own place's fragments as before; code 0 (what holds
  no place layer) counts as the place it is seen in while the doorway shows (§8a rule 10),
  else as the current place's. A light's place is the code of its layers
  (bits 8-9 of its flags in the render world, bevy_pbr `light.rs`). [design, #5771]
- **The other place**: a light lights a fragment of the other place only when the light is
  on its own place's side of P (the current place's in front, the staged place's behind),
  the fragment is on the other side, and the segment from the light to the fragment (a
  directional light: the ray from the fragment towards it) meets P inside the lit gap.
  Otherwise that light is skipped for the fragment and its shadow map is not read: a staged
  lamp beyond door B's wall, or on its far side, lights nothing here. [design, #5771]
- **The lit gap** (`places::lit_gap`, row 4 x and y of the mask): each door's opening
  narrowed by its leaves, each from its hinge by its width times the cosine of its turn (a
  single leaf as wide as the opening from its hinge end; a double door's two leaves, half as
  wide each, from both ends, leaving the middle), and of the two doors' gaps the part both
  leave. The turn is the pair's openness (`pair_openness`: the less open of its two doors'
  leaves by their clocks, as drawn and colliding; a door with no clock counts as shut), the
  hinge each door's own (door B's mirrored, §7; a door with no swing of its own takes its
  partner's leaves). Both doors shut: no gap, nothing crosses. Instant pairs never open, so
  they pass none. [design, #5771]
- **Which lights cross**: point and spot lights of either place (its placed lamps; in the
  current place also the player's flashlight and photo lights, which follow the current
  place's slot). Of the directional lights only the exterior's: row 4 z holds slot A's code
  while the pair joins an exterior, else 0. An interior's XCLL directional light, its
  stand-in for the room's general light, lights its own place only. [design, #5771]
- **Strength**: the light's own colour, intensity and falloff; no gain. [design, #5771]
- **Shadows** stay per place: each light keeps its own shadow maps with its own place's
  casters. A lamp's cube map in the room sees the room's walls and the open doorway, so the
  porch is lit through the opening and nowhere else; the exterior sun's cascades see the
  building's shell, hollow inside, so the floor inside is lit where the sun's ray passes the
  gap. Shadow views are never masked (§8a rule 3). [design, #5771]
- **The staged place's sun** (`sky.rs` `staged_sun`, `StagedSun`): while a mask holds the
  staged place (warming or shown), a directional light on the staged place's layer and the
  player's body's, turned by the placement as everything of the staged place is
  (`exterior_view::placement_turn`): a staged exterior's sun or moon, aimed every frame, or a
  staged interior's own directional light, each casting as the `Sun` casts for a current
  place of its kind (its shadow maps, cascades, anchoring, reach and caster trim), so a
  place's shadows do not change as it becomes the current one at a crossing. It carries no
  volumetric light and is never taken for the outdoor sun (light shafts, light in the air,
  cloud and terrain shadows are the current exterior's). It goes once no mask holds the
  staged place. [design, #5771]
- **How far it reaches**: a lamp lights the other place only as far as its own radius
  reaches past the gap. Each time the doorway starts showing a pair, place_trace.rs logs how
  much of one lamp's light each place sends onto the other place's floor past the sill, with
  the doors open (`floor_light`; §8a "Tracing a crossing frame by frame"). The Prospector
  Saloon's lamps barely reach its porch: the one lamp whose light reaches the opening,
  0x00107C94 (radius 256 + XRDS 46.1), lights the floor past the sill at most 5 % of its
  light, within 11 units of it, and the other 23 fall short of the opening; the porch lamp
  0x00171C96 lights the saloon's floor up to 24 % of its light at the sill, to 39 units in
  [observed: FalloutNV.esm records; computed]. Whether the original's lamps reach farther
  than their radii by our attenuation is observer check 5771-porch-light.
- Tests: places.rs and `place_light_tests.rs` (a lamp inside lights the porch through the
  gap and not through the wall; a staged lamp on door B's far side lights nothing; the sun
  outside lights the floor inside only where its ray passes the gap; shut doors pass
  nothing; an interior's XCLL light never crosses); nvf-shader-tests' `tests/nvf_places.rs`
  composes the shaders with `NVF_PLACES` on and off and validates them. [design, #5771]

## 11. Sound through the open doorway (`engine/nvf-play/src/seamless/hearing.rs`)

Each place keeps its own sounds, so nothing of the staged place was heard, not even with its
door standing open: the Prospector Saloon's radio started only once the player had walked
in, and a line said inside was out of hearing, "in another cell" [observed: smoke runs of
2026-12-04]. While the staged pair stands open, the staged place is heard through it.
[design, #5771]

- **Where**: a sound of the staged place is heard in the current place where the pair's map
  turned back carries it (`map.inverse().point(at)`): what is in the room beyond the far door
  is heard behind the door here, where the placed view draws it. The map keeps distances, so
  each sound falls off as it would in its own place. [design, #5771]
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

## 12. Gates

The owner (2026-12-05): "what about gates, they are a little different than doors but we
should support them too". What the masters' gates are, what support means for each kind, and
what the placed view does where no wall stands round the opening. [owner 2026-12-05]

### Survey

`fnvtool sim gates` lists the load doors that stand at a gate model, whose Open sequence
slides, lifts, rolls or tips a piece or swings several leaves, whose opening is wider than a
double door's, or whose base or model is named a gate; `fnv_world::gate::piece_motion` tells
each moving piece's motion from its pose at the start and the end of its model's Open sequence
(a turn of 15° or more about an axis within 0.9 of upright: a swing; about a level axis: a
roll when the piece also moves along the ground, else a tip; less turn and a move of 8 or
more: a lift when 0.7 of it is upward, else a slide). Of the DOOR flags, none of these gates
is Automatic or Hidden; 173 load doors carry Sliding, all of them doors whose Open sequence
slides, lifts or folds their panels. [observed: `fnvtool sim gates`, `sim seamless-doors`,
`world refs`, the ten masters, 2026-12-05]

| Gate | Load doors | What its Open sequence moves | Width × height (thickness) | classify today | Link |
|---|---|---|---|---|---|
| Freeside's north and east gates, Freeside's gate to the Strip | invisible markers (`forcefieldrightimpact01.nif`, sequences Forward, Backward, Left, Right): 0x00116420 / 0x00116424, 0x0011641F / 0x00116423, 0x00116425 / 0x0013BB0D | nothing; each stands 196-202 in front of a static `NVFreesideStripDoor` (`nvfreesidestripdoor.nif`, 1648 × 835 with its wall) whose own Open swings two leaves (NVFreeGateLFT01, NVFreeGateRGT01) and a latch, with the sound keys `DRSGateChainLink01Open`/`Close` | 437-483 × 290-321 | Instant: other sequences (0x0013BB0D: no frame) | WorldGate: WastelandNV ↔ FreesideNorthWorld; FreesideWorld ↔ TheStripWorldNew |
| The Strip's inner gates | invisible VStripDoorNorth, Middle1, Middle2, South | the same static gate, 142-154 behind them (1236 wide) | 460 × 306 | Instant: other sequences | SameWorld (TheStripWorldNew) |
| The Old Mormon Fort's gate | invisible 0x00133965 / 0x00133966 | nothing stands at them | 574 × 382 | Instant | WorldGate: FreesideFortWorld ↔ FreesideNorthWorld |
| The Fort's gates, the Legate's camp's | invisible FortMainCampGate / FortMainCampExteriorGate, NVCCInvisibleFortGate, VHDLegateCampGate | nothing; a moat wall's gate (`nv_moat-wall-gatedoor01.nif`, a scripted activator or static, no Open and Close) stands 320-360 away | 460-1149 × 306-764 | Instant: other sequences | SameWorld (WastelandNV) |
| Lonesome Road's road gate | 0x0400B45B (`clfencegateroad01.nif`) / invisible NVDLC04NukedNCRGateREF, 50 in front of an in-cell copy of the same gate (0x00176559) | two chain-link leaves, 294 and 273 wide, turned 100° in 3.5 s | 1033 × 354 (54) | Instant: marker / other sequences | WorldGate: NVDLC04NukeNCR ↔ WastelandNV |
| Sierra Madre's town square gate | NVDLC01TSKitGate01 0x0100B13B / 0x01004922, at one position in both worldspaces | two leaves, 90 wide, a quarter turn in 0.9 s | 191 × 207 (102) | Instant: size | WorldGate: NVDLC01EastTownN ↔ NVDLC01EastTownS |
| The junk walls' doors (the Westside's, Boulder City's) | JunkWallDoor (`junkdoor.nif`), 12 | one leaf swings | 137-267 × 203-358 (33-58) | Instant: size (11), sequenced (1) | WorldGate: WastelandNV ↔ WastelandNVmini (5 pairs), ↔ BoulderCityWorld (1) |
| Camp McCarran's sign gate | NVMcCarranSignGate, 2 | no sequences | 1202 × 499 (264) | Instant: size | WorldGate: WastelandNV ↔ WastelandNVmini |
| Freeside's bus doors | `ramshacklebusdoor02.nif` (2), `busdoor02.nif` (1) | no sequences | 176 × 154 (5) | Instant: size | WorldGate: FreesideWorld ↔ FreesideNorthWorld |
| Sierra Madre's gate | SierraMadreEntryDoor, NVDLC01MojaveGateRef (`nvdlc01_tskit-gate02.nif`) | no sequences | 448 × 222 (26) | Instant: size | ExteriorInterior |
| Big MT's tunnel gates | `metroexttunnelexitgate.nif`, 3 | no sequences | 457-503 × 391-430 | Instant: size | ExteriorInterior, InteriorExterior |
| Vault 22's gear door | `vault22geardoor.nif` / `vgeardoorr106cracked.nif` | no sequences | 301 / 493 | Instant: marker | ExteriorInterior |
| Vault 3's gear door | `vgeardoorr03b.nif` (no sequences) / `vgeardoorr108.nif` | inside: the gear door rolls 100° about its level axis while it moves 270 aside, a drill and a charge slide, 25 s | 306 / 896 | Instant: size | ExteriorInterior |
| Sliding doors: the vaults' (`vdoorsliding*.nif`, `vdoorslidingrr*.nif`), the utility doors (`utldoor01.nif`, `utldoorbg01.nif`), the Enclave's (`nvecvdoor*.nif`) | 173, flag Sliding | the vaults': the top lifts 146 and the bottom drops 25 in 1.33 s; the utility doors: track panels slide 74-114 aside while their panels fold, 1.67-3.33 s; the Enclave's: four panels slide 64 aside and the hub lifts 166, 1.67 s | 222-291 × 176-220 | Instant: flag | InteriorInterior 112, ExteriorInterior 30, InteriorExterior 28, WorldGate 3 |

The fence gates (`clfencegate01.nif`, `nv_fencepickburntgate01.nif`, ...), the slave pens'
and the Fort's arena gates and the Pitt gates are in-cell doors (no teleport): they open in
place as any door does, and seamless doors never touch them. [observed: `fnvtool sim
door-models`]

### What sets a gate apart from a door [design, #5771]

1. The gate drawn is often not the load door: the town gates' load doors are invisible
   markers in front of a static whose model holds the gate's Open and Close.
2. Two leaves and a latch, or panels that slide, lift, fold or roll: the generated quarter
   turn about one hinge (§7) fits none of them; their own Open sequence does.
3. Size: 430-1650 wide with their walls, where doors are 40-300.
4. No frame or wall round some of them: over a fence or round its posts the place beyond
   could be seen, not only through the opening.
5. Both sides outdoors: every gate in the masters that moves joins two exteriors (WorldGate,
   or SameWorld) but Vault 3's, whose outside door does not move: two suns, two skies, two
   landscapes.

### Support per kind [design, #5771]

1. **Played doors** (`DoorKind::Played`, `fnv_world::doorway::classify_played`): a door
   whose model's Open sequence slides, lifts, rolls or tips a piece (`gate::plays`), the
   Sliding flag then counting for nothing. Its pair's motion is its own Open and Close on
   their own timing and sound keys, there and back, as an in-cell door's: no hinge is chosen
   and no room to swing looked for (`pair::choose_swing`), as what moves stays within the
   model's own bounds. Its opening is its frame, `PLAYED_WIDTH_RANGE` 40-1280 wide and
   `PLAYED_HEIGHT_RANGE` 100-640 high; once drawn, the frame of its drawn shapes' bounds, not
   its record's (`stage::drawn_frame`), and the pair's map from those frames: a record's
   bounds can take in shapes the model hides, UtlDoor01's two past its right side
   (`door_temp10`, `Object281`), 249 wide with its middle 55 off where it is drawn 138 wide,
   which by the records' frames would put the player 111 beside the far door's hole and out
   of the world [observed: `utldoor01.nif`; a HELIOS One smoke run, 2026-12-05]. Its flags
   (but Sliding), other sequences and arrival marker count as a door's. A pair is Walk when
   both its doors walk (played, sequenced, leaf or double). Light crosses the lit gap as a
   leaf's (rule 4: the pair's openness, from the frame's `+u` end), sound by the pair's
   openness (§11). Played are 176 load doors of the masters: their sliding doors (the
   vaults', the utility doors', the Enclave's) and Big MT's dome doors
   (`nvdlc03_domedoorplain.nif`, two leaves sliding 84 apart, no flag). 162 of them are in
   Walk pairs (111 between two interiors, 51 between an exterior and an interior), 156 of
   those Instant before (the dome doors walked already, as sequenced doors); with the 6
   leaves and sequenced doors played doors open with, the doors of walk class go from 512 to
   674; 12 others are in pairs one of whose doors fails a rule (its marker, no frame, a flag)
   [observed: `fnvtool sim seamless-doors`, by the records' frames, 2026-12-05]. A
   gate whose leaves only swing is no played door: a double door when it is one's width
   (Sierra Madre's town square gate, 191), else wider than any (Lonesome Road's, 1033).
2. **A gate an invisible load door stands at** (`gate::stands_at`: the gate's frame, from
   its own bounds and facing the door's arrivals, at least as wide as the door's, within 15°
   of its facing, its bottom within the door's width, 400 before or behind its plane and 96
   above or below its bottom): the town gates. Planned with exterior to exterior pairs, not
   built: the gate reference would stand in for the door, its frame the pair's opening (P,
   `O`, the passage, the pair's map), its Open sequence played on the door's clock (keyed by
   the door) and drawn with a rig, while the player still activates the door; a pair whose two
   doors do not both stand at one would be Instant. Every such gate in the masters joins two
   exteriors.
3. **A gate that cannot move** (no Open sequence: Camp McCarran's sign gate, Sierra Madre's
   gate, Big MT's tunnel gates, Vault 22's gear doors, Vault 3's outside door, Freeside's bus
   doors): Instant, as today; a generated swing would turn the whole model with its frame and
   wall.

### The placed view where no wall stands round the opening [design, #5771]

- The opening `O` is the gate's frame (its full bounds, grown by `OPENING_MARGIN`), as a
  door's, and §8a rule 3 is unchanged: the far place shows through `O` only. Over and beside
  the gate (a fence round it, the air above a low gate) the near place's own landscape and
  objects are drawn, never the far place's: the near place is where the player stands, and
  two places' ground cannot share one space. Where both places lay out the same ground round
  the gate (sibling worldspaces on the same squares: Freeside's three, Sierra Madre's town
  halves, whose pair map is all but the identity), the near place's own continuation is what
  the far place would show; elsewhere a seam can show at `O`'s edges (§9).
- Door B's gate, lined up and mirrored through the pair's map, shows inside `O` and door A's
  is cut there; both play the same Open sequence on their clocks, so what shows through `O`
  moves as door A's would.
- A town gate's pair is measured on the gates, not on the invisible doors: with the doors'
  frames the space between door and gate (196-202 deep) would map to the far side of the
  far door, and the gate itself would never show.

### Exterior to exterior pairs: planned, not built

Two exteriors live at once is today's §9 limit; the owner (2026-12-05): later, as a pull
request of its own after this one. Every moving gate but the sliding doors needs it (the town
gates, Lonesome Road's road gate, Sierra Madre's town square gate, the junk walls' doors).
The form proposed [design, planned]: the far exterior is staged as a place of its own in slot
B or C, its loaded cells round the arrival only (its landscape, objects, water and actors),
lit by its own sun turned by the placement (`staged_sun`) and with its own ambient and fog;
no distant land, distant objects, grass or sky of its own. The current exterior's sky is drawn
unmasked while such a pair shows its far side (both share the game's clock; Freeside's gates'
pair maps turn by 0°, the Strip's by 6°). At a crossing the two exteriors trade slots (the
entered one's entities retagged to A), the sky takes the entered worldspace's climate and the
distant content its worldspace's, built after the crossing (the distant view fills in over the
following seconds). The smoke scenario `seamless-gate-freeside` waits for it (known failing).

### Not supported, and why

- Exterior to exterior pairs (the town gates, Lonesome Road's road gate, Sierra Madre's
  town square gate, the junk walls' doors): planned, a later pull request (owner
  2026-12-05).
- SameWorld gates (the Strip's inner gates, the Fort's, the Legate's camp's): the far side is
  the same worldspace 85-150 behind the gate, and same-worldspace teleports keep the loading
  screen (owner 2026-12-04).
- The Old Mormon Fort's gate: nothing stands at its invisible doors to open.
- Gates without an Open sequence (kind 3), and Vault 3's gear door, whose outside door has
  none.

| Constant | Value | Where |
|---|---|---|
| `TURN_MIN_DEG` / `TRAVEL_MIN` / `UPRIGHT_AXIS` / `LIFT_SHARE` | 15° / 8 / 0.9 / 0.7 | fnv-world gate.rs |
| `PLAYED_WIDTH_RANGE` / `PLAYED_HEIGHT_RANGE` | 40-1280 / 100-640 | fnv-world doorway.rs |
| `GATE_REACH` / `GATE_SIDE` / `GATE_LEVEL` / `GATE_FACING_DEG` | 400 / 64 / 96 / 15° | fnv-world gate.rs |

All [design, #5771].

## 13. Openings: doors that draw nothing but darkness (`fnv_world::opening`, `seamless/opening.rs`)

The owner (2026-12-05): the black doors and the force fields placed upright are openings; walking
in crosses, and E on one goes through at once behind the short fade. [owner 2026-12-05]

Some load doors are no door in the picture at all [observed: the models' blocks and textures,
2026-12-05]:

| Model | Why it shows nothing | Load doors that are openings |
|---|---|---|
| `forcefieldrightimpact01.nif` (the invisible doors of several bases: NVInvisibleDoor, NVCGInvisibleCaveDoor, NVDLC04RoadTunnelDoor02, …) | its two drawn shapes' material alpha is 0, blended by alpha (NiAlphaProperty 0x120D, 0x100D); only its impact sequences show it | 59 |
| `forcefieldrightimpact02.nif` | by the same rule (not looked at shape by shape) | 2 |
| `nvdlc02invisiblecavedoor.nif` (Zion's cave mouths) | blended by alpha (0x10ED); every vertex of each shape lies on one texture coordinate of `NVDLC02_Graffiti_Survivalist01.dds` (128 by 256, DXT5), whose alpha is 0 there and in the texels round it | 39 |
| `nvdlc04invisiblecavedoor.nif` | its shapes' material alpha is 0, blended by alpha (0x10ED) | 1 |
| `blackdoor.nif` (black curtains in doorways, `architecture\barracks\`) | one opaque shape textured `blackdoor.dds` (64 by 64, DXT1), black in every texel, emissive black, specular black | 19 |

Of these 120, 97 are on links with an interior and 84 of those are in Walk pairs. The other 13
have a partner that fades: three a black curtain placed leaning, one a hatch, one a cave door
whose face leans 63° off upright, one a tunnel gate with no Open sequence (Big MT's
`metroexttunnelexitgate.nif`), and seven a door that swings or plays (cave doors
`cavedoor01.nif` 3, utility doors `utldoor01.nif` 2, `offdoorbig01.nif`, a craftsman room door).
Seven doors of these models are no openings: the three leaning curtains, one lying flat in a
floor (0x0013E419) and its partner whose arrivals stand 880 to the side (0x0013E41D), the cave
door whose face leans (0x020098E0) and a force field 92 by 56 (0x0300DC81). [observed:
`fnvtool sim seamless-doors`, FalloutNV.esm and its five story and weapon masters, 2026-12-05]

- **What an opening is** (`opening::shows_nothing`, read by nvf-assets `door_look` in the
  renderer and by `fnvtool sim seamless-doors`): a door whose model draws something, and every
  shape it draws at rest (hidden shapes, editor markers and helper shapes left out) is invisible
  or black. Invisible: its alpha scales what it draws (`opening::alpha_scales`: blended with the
  source factor SRC_ALPHA, or alpha tested against a threshold above 0) and its material alpha,
  or its base texture's alpha wherever its texture coordinates reach, is under one byte step.
  Black: its base texture is black wherever its coordinates reach and it gives no light of its
  own. Where the coordinates reach is read with the texels a bilinear tap takes round each one
  (`fnv_dds::region::texel_max`, on the finest mip level holding no more than 4096 of them).
  Never by a file name. [design, #5771]
- **Its frame** (`opening::opening_frame`): the front face of its drawn box. One of the box's
  axes stands upright within `UPRIGHT_MIN` (an invisible door may be placed turned, its model's
  own up along the ground); of the other two the thinner is the face's normal, towards the
  arrivals, and the longer its width; the origin is that face's bottom centre. What the door
  draws then lies behind the doorway's plane, where the placed view cuts it from either side
  (§8a rule 3). No upright axis: "not upright"; the upright axis the box's thinnest: "lying" (a
  black hole in a floor). An opening is 40-2560 wide by 100-1536 high, its arrivals in front of
  it within 1024, no more than 512 past either side and from 256 under its bottom to 256 over
  its top (`classify_opening`). The two openings of a pair are fitted to each other
  (`opening::fitted`): both as wide and as high as the narrower and lower, each about its own
  centre and bottom, as nothing (no leaf, no jambs) keeps the player to the narrower one.
  [design, #5771]
- **Its pair**: two openings walk (`opening::opening_pair_class`); an opening beside a door that
  swings or plays goes through behind the fade: through the opening the far door's closed leaf
  would show, and E on an opening does not open it. [design, #5771]
- **Standing open** (`seamless/opening.rs`): nothing swings and nothing is drawn with a rig.
  Ready, the pair stands open while the eye is within `STAGE_NEAR` (800) of the near opening,
  and is ready again beyond `SHOWN_AWAY` (1000), so that it can be released as any other beyond
  `STAGE_FAR`. Standing open, both doors are open at rest on the door clock
  (`Doors::register_opening`): the doorway's passage, the walked crossing, the light through
  the doorway (the whole opening: there is no leaf) and the sound read them as an open pair;
  an opening's clock never follows the simulation's open flag, sounds nothing and is not told to
  the scripts. While it stands open, and while a crossing through it fades, neither door's
  collision is solid (`PhysWorld::set_ref_solid`): the invisible wall it stands for is the
  doorway; otherwise it is solid again. E on its door goes through at once behind the short
  fade (`Staged::ready_door`, `Staged::begin_opening`). Logged: `seamless: door 0x… draws
  nothing but darkness: an opening, framed at its front face, …`, `seamless: openings 0x… and
  0x… stand open`, `… are no wall while they stand open`. [design, #5771]
- Does the original let the player walk into a cave mouth's invisible door? Observer check
  5771-walk-into-cave-mouth.

## 14. Doors that keep the fade (`fnv_world::door_shape::fade_exception`)

The owner (2026-12-05): ladders, sewer lids, floor hatches and cellar doors, and doors placed
leaning, keep the short fade (no loading screen): the original shows its loading screen as E is
pressed on such a door, and nothing in the data shows the player climbing or stooping through
it. `fnvtool sim seamless-doors` lists such pairs under `by_exception`, by the door's model's
own up (a door is modelled standing, a lid or a hatch lying, so a lid stood up in a wall is
still a lid): lying (45° or more off upright), or upright and modelled as a lid (less high than
0.6 of its narrower width) or a ladder (more than 2.5 times higher than its wider width), the
pair is "climb (fade)"; leaning (more than `UPRIGHT_MIN` allows, less than 45°), "leaning
(fade)". A door that draws nothing but darkness, whose model may be placed turned and still
stand as an opening, is judged by its face instead (`face_fade_exception`: the two longer axes
of its drawn box, the more upright of them its up). A pair one of whose doors climbs is labelled
climb. The engine needs no rule of its own: such doors are Instant already. [owner 2026-12-05;
design, #5771]

Elevators and the Legion's tent fade too (owner 2026-12-05: "elevators take the short fade,
like ladders", neither swinging nor sliding; "the Legion tent stays a fade"), by their door's
model (`door_shape::model_fade_exception`): the elevators' door models `hotelelevatordoor01.nif`,
`hotelelevatordoor02.nif`, `nvlucky38elevatordoor.nif` and `nvdlc01elevatordoor01.nif` (every
DOOR record using them, 16, is named as an elevator's: "Elevator", "Elevator Door", "Vault
Elevator", "Suites Elevator", and opens with `DRSElevatorHotelOpen`), 39 load doors on links
with an interior; and `cl_tentdoorloadch01.nif`, the whole tent drawn as the door (327 by 326 by
208, named "Tent Flap"), 1 pair. Classify takes them as Instant before any double-door split;
the survey labels their pairs "elevator (fade)" and "tent (fade)", before climb and leaning.
[owner 2026-12-05; observed: `fnvtool sim door-models`, `esm decode`, 2026-12-05]

On links with an interior, 86 load doors are in climb pairs (the sewers' ladder ends
`utlhallbgendsewerexlad01.nif` 19 and lids `sewerlidexit01.nif` 19, Big MT's cellar doors
`dlc03cellardoor.nif` 7, the satellite dish hatches 4, the tunnel doors 4, Hoover Dam's hatches
7, ladders `metladderload01.nif` 3, the basement doors 4, ...) and 18 in leaning pairs (the
Divide's scrap metal doors 8, its pipe doors 4, three black curtains and their force-field
partners). [observed: `fnvtool sim seamless-doors`, 2026-12-05]

### Survey after the frames from drawn shapes (§3), openings (§13) and these labels

| | count |
|---|---|
| class walk / instant / classic (all 1378 load doors) | 1042 / 206 / 130 (674 / 574 / 130 at c254bda86) |
| kind leaf / sequenced / played / double / opening / instant | 475 / 276 / 181 / 126 / 120 / 200 |
| doors on links with an interior that do not walk | 208: 86 climb (fade), 18 leaning (fade), 102 others |

The 102 others are the rows of the classify rules (size, marker, flag and their partners: the
wide doors not split into leaves, the gates without an Open sequence), the seven pairs of an
opening and a door that moves (§13), the Legion's tent entrance `cl_tentdoorloadch01.nif` (the
whole tent is the door model; 1 pair), the Lucky 38's small elevator door pair 0x0017797A /
0x0017797B (its arrivals 451-800 above the opening: "marker") and two shack doors scaled 1.1,
26 thick by their drawn shapes ("not a single leaf"). [observed: `fnvtool sim seamless-doors`,
2026-12-05]
