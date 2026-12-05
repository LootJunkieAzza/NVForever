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
  `PlaceSlots.current` changes, which every crossing does. [design, #5771]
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
   `NO_MASK_LAYER`, rule 10) is always drawn; while warming (rule 9) only E's place is drawn.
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
   (cloud and terrain shadows). Exposure, eye adaptation and grading are the view's.
   [design, #5771]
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
    flight) whose box crosses P inside `O` hold `NO_MASK_LAYER` besides their own layers:
    code 0, drawn whole and lit as the current place, while their place layers still decide
    their shadows. It goes once they no longer straddle or the doorway no longer shows. What
    has no place code to lose (the player's body and arms) is left alone. [design, #5771]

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
  to its own clip distance)` (sky.rs; its later changes while the doorway shows at debug).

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
- A body or a shot straddling the doorway is lit as the current place while it straddles
  (§8a rule 10). [design, #5771]
- Ragdolls are not built for bodies in the staged place: a body killed there falls
  animated (its ragdoll waits for its place to be current, `ragdoll.rs`). Staged actors get
  no dismemberment gore; radiation zones, gas and debris act in the current place only.
  [design, #5771]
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
- Not handled: two exteriors at once (worldspace gates), more than one staged place,
  co-op. [owner 2026-12-04]

## 10. Light through the doorway (rule 4; `engine/nvforever/src/places.rs`)

Each place keeps its own lights, and light crosses an open doorway for real: the room's
lamps light the porch through it, and the exterior's sun lights the floor just inside. No
stand-in light carries it. The rule is the shaders' (bevy_pbr `nvf_places.wesl`
`nvf_lit_through`, in `apply_pbr_lighting`'s point, spot and directional loops); places.rs
`lit_through` is its Rust twin. [design, #5771]

- **Its own place**: a light lights its own place's fragments as before; code 0 (what holds
  no place layer) counts as the current place's. A light's place is the code of its layers
  (bits 8-9 of its flags in the render world, bevy_pbr `light.rs`). [design, #5771]
- **The other place**: a light lights a fragment of the other place only when the light is
  on its own place's side of P (the current place's in front, the staged place's behind),
  the fragment is on the other side, and the segment from the light to the fragment (a
  directional light: the ray from the fragment towards it) meets P inside the lit gap.
  Otherwise that light is skipped for the fragment and its shadow map is not read: a staged
  lamp beyond door B's wall, or on its far side, lights nothing here. [design, #5771]
- **The lit gap** (`places::lit_gap`, row 4 x and y of the mask): `O` narrowed from the
  hinge side by a leaf as wide as `O` times the cosine of its turn. The turn is the pair's
  openness (`pair_openness`: the less open of its two doors' leaves by their clocks, as
  drawn and colliding; a door with no clock counts as shut), the hinge the pair's (door A's
  leaf's, else door B's mirrored, §7). Both doors shut: no gap, nothing crosses. Instant
  pairs never open, so they pass none. [design, #5771]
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
  staged place (warming or shown), a directional light on the staged place's layer, turned
  by the placement as everything of the staged place is (`exterior_view::placement_turn`): a
  staged exterior's sun or moon, aimed every frame, with the `Sun`'s shadow maps and
  cascades; a staged interior's own directional light, without shadows. It carries no
  volumetric light and is never taken for the outdoor sun (light shafts, light in the air,
  cloud and terrain shadows are the current exterior's). It goes once no mask holds the
  staged place. [design, #5771]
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
