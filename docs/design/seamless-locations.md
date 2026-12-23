# Seamless locations (#8713)

Walk into Freeside through its gates with no loading screen, no black and no
cut. This extends seamless doors (docs/design/seamless-doors.md) to Freeside's
three worldspace gates. NVForever's own design; the original shows a loading
screen at each gate [observed: docs/spec-notes/loading-screens.md §4a].

## 1. Owner decisions

- New settings row "Seamless locations", off by default, needs Seamless doors.
  [owner 2026-12-17]
- Co-op sessions keep the classic gate (loading screen), as seamless doors
  keep classic doors in co-op. [owner 2026-12-17]
- Companions and followers walk through the opening themselves; they do not
  appear beside the player. [owner 2026-12-17]
- East gate only to start [owner 2026-12-17]; then all of Freeside's gates,
  their chain-link gates swinging open outward, NPCs walking in and out,
  shots reaching NPCs in town, and the lighting unchanged on walking in
  [owner 2026-12-18].
- These gates override, for them only, seamless-doors.md §1/§8: "two
  exteriors are never live at once" [owner 2026-12-04] and "gates fade to
  black" [owner 2026-12-05]. [owner 2026-12-17]

## 2. Data facts (fnvtool over FalloutNV.esm) [observed]

- Outside door 0x0011641F (base 0x00169593, script 0x0015650B) in
  WastelandNV 0x000DA726; inside door 0x00116423 (base 0x00169595, script
  0x0016957C) in FreesideNorthWorld 0x0012D94D. Invisible forcefield doors,
  same OBND, scale 0.42 outside / 0.40 inside; openings 482×321 and 460×306
  units; rotations differ by exactly π.
- The two worldspaces are separate layouts: no rotation+translation maps
  WastelandNV statics onto FreesideNorthWorld's; city walls lie 300–1,500
  units apart even next to the gate. Only the openings can coincide, so the
  far world is seen only through the opening (a portal), never drawn whole.
- Offset T (FreesideNorth = WastelandNV + T): in plan between the gate
  passages' centres (below), in height between the forcefield doors'
  centres: T ≈ (19075.6, −110146.6, −3327.5) [observed]. Land heights across
  the opening agree within 1–9 units at the centre, 40 within 900 out; no
  water. The two gate models do not sit at one height over their floors
  (outside the floor at the crossing is level with the gate's base, inside
  12 units under it [observed: physics floor at the walk-throughs]), so the
  height cannot match both; the forcefields' keeps the floors within 5 units
  at the centre, the gates' would step them 12. (First keyed wholly to the
  forcefield doors' centres, T ≈ (19082.7, −110106.8, −3327.5); the plan was
  rekeyed to the gates' passages 2026-12-19.)
- Climates NVDefaultClimate 0x0008809B vs NVUrbanClearClimate 0x00174006:
  sun/glare/stars/TNAM identical, weather list differs; both worlds use
  image space 0x0008809D. FreesideNorthWorld has its own music and ONAM.
- Scripts that must still fire: outside door sets
  `VFreeformFreeside.BeenToFreeside = 1`; inside door (player use) sets
  `hired = 0`, `EvaluatePackage` on six bodyguards,
  `VFreeformFreeside.HaveBodyguardNow = 0`. Four scripts test
  `GetInWorldspace FreesideNorthWorld`, so the player must really be in that
  worldspace past the opening.
- Navmesh door triangles 273819 (0x0015EA62) outside / 175418 (0x0012DF7F)
  inside, joined by a `DoorEdge`; Follow packages already plan through doors.
- The other two gates (same forcefield door model and OBND unless noted):
  North, 0x00116420 in WastelandNV (scale 0.41) and 0x00116424 in
  FreesideNorthWorld (0.38), rotations 3.042 apart (0.10 rad off π); Strip,
  0x0013BB0D in TheStripWorldNew 0x0013B308 (0.46; its base
  VFSStripGateToFreeside has an all-zero OBND) and 0x00116425 in
  FreesideWorld 0x0010BEEA (0.40), rotations 3.03 apart. North and East both
  join WastelandNV and FreesideNorthWorld, about 9,000 units apart.
- The gate in each opening is STAT 0x00167F06 `NVFreesideStripDoor`: East
  0x00169450 (WastelandNV) / 0x0016AE37 (FreesideNorthWorld), North
  0x00169401 / 0x0016AE0A, Strip 0x001693CE (TheStripWorldNew) / 0x0016AFD3
  (FreesideWorld). Its model's "Open" sequence turns both leaves
  (`NVFreeGateLFT01` hinged at x −268, `NVFreeGateRGT01` at x +283, each a
  keyframed body) a quarter turn towards the model's +y, which for every gate
  is its own world's arrival side: the Mojave's and the Strip's gates open
  outward, Freeside's three into town [observed: fnvtool nif decode, ref
  rotations].
- The seam's opening is the gate model's passage at its leaf hinge plane
  (local y = 71.5), not the forcefield door's rectangle. At that plane the
  arch's inner faces stand at local x −275.7 and +290.0 (centre 7.5) and its
  underside over the middle is at local z 571.7, well above the leaves' top
  (z 322) [observed: the model's triangles]. The forcefield rectangle (482 ×
  321 at the east gate) is narrower and lower than that passage (566 × 571),
  so the portal quad on it had its edges in the open passage: between the
  quad's sides and the jambs the near world's own ground past the plane
  showed (straight lines bounding the Mojave ground), and the near gate's
  leaves past the plane were cut at the quad's edge; and keyed to the
  forcefields the two passages lay 20 units apart in depth and 35 across, so
  the far gate did not continue the near one [observed: owner's playtest
  2026-12-19]. Keyed to the passages, each world's frame is its own arch's
  opening and the two coincide in plan under T (the gates are a half turn
  apart about the passage centre; north and Strip a few degrees off, as
  their forcefields are). The arch is symmetric about the passage centre's
  vertical plane within a few units [observed], so the half turn maps the
  passage onto itself: each view shows its own gate's half on its side of
  the hinge plane and the other world's half beyond it, the two meeting in
  the same cross-section.

## 3. Model

- Actors keep their real worldspace/cell/position in the sim. T is applied
  only at rendering, physics, detection and the nav walk-through.
- The far world is the existing seamless "staged place", under the staged
  root, translated by ∓T, seen only through the near opening (a portal
  camera, §5).
- Crossing the opening plane — the gate passage's hinge plane (§2) — flips
  the world (player or NPC) with the existing place swap, a pure translation
  in place of the XTEL teleport.

## 4. Parts

- The seam table (`fnv_sim::seam::Seams`): door pairs, the offset both ways,
  and `joined`, which answers cross-space questions only within `SEAM_REACH`
  (8192) of each door. nvf-play builds it from the placed doors
  (`nvf_play::seamless::seam`, `SEAM_DOORS`); fnv-game and fnv-ai only read it
  (`Game::seams`).
- The row `seamless-locations` is in NVF Features > World Interaction. It is
  greyed while Seamless doors is off.
- Staging: `stage_rule` lets a `WorldGate` be staged only when it is a seam
  pair. The far world streams under the staged root with its own worldspace,
  its own distant LOD (`lod::StagedLod`) and the seam translation.
- The view through the opening: a portal camera (section 5). The gate's own
  props stay where they are: the far world shows through the gap and through
  the chain-link [owner 2026-12-18: keep the fences].
- Walk-through: `seam::walk_through` flips the world when the feet are
  `SEAM_HYST` (8) units behind the opening plane (the gate passage's hinge
  plane) within the opening, and puts them down at least `SEAM_HYST` in front
  of the entered world's plane (`seam::landing`): one band 16 units wide, so
  feet resting on the plane do not flip the world back and forth [design].
  There is no arming. The first rule had the feet walk 16 units in front of
  the plane before the next crossing counted, or stand 64 behind it; between
  the two, feet that turned back into the opening just after a flip stopped
  at the gate model's static plug collision, 51 units behind the plane, and
  flipped nowhere: an invisible wall in front of the portal [observed: the
  owner's playtest 2026-12-19; a start 5 units behind the plane and a walk
  on: 47 units walked, no flip in 2 s, in both worlds]. Each flip is logged
  with its frame, worlds, feet and plane distances before and after. The
  near door's script runs without travel (the
  player's activation of a seam gate moves nobody and enters no cell, as a
  deferred seamless door's does), and `Game::complete_seam_crossing` does not
  bring followers along. Eye adaptation is rebased, not reset.
- The walk-through's frame: the camera and both places move into the entered
  world's coordinates, so that frame draws every sun shadow cascade afresh
  (a held cascade's matrices are the old coordinates', which left the far
  cascades unshadowed for a frame), and the camera's GlobalTransform is set
  with its Transform, so the systems after the swap in the frame (streaming,
  the grass's reach) find the camera where they find the place (the near
  grass was culled for a frame) [observed 2026-12-19, smoke frames of the
  walk-through's own frame].
- Several seams: East and North join the same two worldspaces, so every
  lookup goes by door (`Seams::offset_via`), and `Seams::joined` and the
  detection's `seam_pick` take the seam whose openings are nearest. Each
  offset maps opening centre to opening centre; the North and Strip openings
  are 0.10–0.11 rad off a half turn, so at their edges the two planes
  disagree by about 33 units. A crossing there can land behind the entered
  plane; `landing` moves it straight out to the band, up to 33 units, so
  the landing never crosses straight back [design]. A door whose own bounds
  are empty (the Strip side's) takes its partner's at its own scale.
- The nearest seam is staged (`stage::nearest_within`, the existing dwell for a change):
  the first of the table within reach was, so walking from the east gate to the
  north one the far side stayed at the east gate's offset, and the north gate's
  opening showed sky [observed: static audit, 2026-12-19]. A seam's other gate into
  the same far world is another place (`Staged::stage` releases the one staged), as
  its far side is another part of that world at an offset of its own.
- What the second gate's copy and the hand-over cost the main thread [observed
  2026-12-22: span profile, then the state stream's `main_ms` on a normal build, the
  test home at 1280×800, East and North in and East out, two runs each against the
  build before]. After a walk-through at the East or North gate the view-only copy
  through the other gate is staged again: its distant land rebuilds within 1 ms a
  frame (`lod::VIEW_REBUILD_BUDGET_MS`; with the 4 ms of the others it filled each of
  ~14 frames), and the NPCs of a copy's cells are drawn once their parts, textures and
  FaceGen tint are made on worker threads (`world::draw_waiting_actors`,
  streaming-hitches.md §2); drawn at once, each cost its frame 10–35 ms. The
  crossing's frame went from 20.7–25.4 ms to 17.1–20.5 ms, the worst of the next 40
  from 25.8–36.0 to 24.3–27.0, and their time over walking from 156–226 ms to
  116–144 ms, against 10.5–14.6 ms a frame walking. The hand-over trades the two
  copies in one frame (`world::promote_view`), both copies' layers re-tagged
  (`place_layers::tag`, ~11 ms): 55–61 ms while the full-size twins of the imposters
  near the openings were hidden and judged again at the new openings, 41–43 ms
  without [observed 2026-12-22: the Freeside town walk, two runs each]. The next
  frame's physics no longer sorts the far world's persistent references again
  (`PhysState::set_world`): 26.4–27.3 ms before, 15.5–17.1 now.
- Heights: each seam's offset has one height, which the flip (feet + offset) and the
  staged root's parent both read, so the walk and the picture agree. It is the
  forcefields' centre to centre plus a floor trim (`seam::SEAM_FLOOR_TRIM`) measured
  from the physics floors at the walk-throughs both ways: north +21.5, Strip +25.9,
  east none. The floor put down on less the feet carried was +14.8 in and −28.1 out at
  the north gate and +25.8 and −26.0 at the Strip's (the eye popped by that in the
  frame of the crossing, and the far floor stood that far from the near one in the
  picture), against −5 both ways at the east gate [observed: smoke logs, 2026-12-19].
  With the trims it is −6.7 in and out at the north gate and −0.1 in and −3.6 out at
  the Strip's, and a walk in and back out puts the feet down within 0.5 units of where
  they started at all three. Every seam crossing logs `seamless: crossing step ±n.n`:
  where the feet were put down against where they were carried, the floor's shell
  included (−4.4 and −4.4 at the east gate, −5.9 and −6.0 at the north, +0.6 and −0.1
  at the Strip's); the gates' walk-in and walk-out scenarios bound it under 10.
- The Strip gate is locked (door 0x00116425: level 255, key 0x00119875) until the
  greeter lets the player in, and its script runs the first-entry setup only then
  [observed: fnvtool over FalloutNV.esm]. A seam whose gate is locked against the
  player, by the live reference (a script's or the console's unlock counts, and the
  key in the pack), is held shut (`Seams::set_closed`, `seam::hold_locked_seams`;
  Main's ruling 2026-12-19): it answers no query, so it is an ordinary door: not
  staged, no walk-through, the gate leaves shut and the forcefield slab kept, the
  prompt and the lock message, and the nav graph's door as closed as any locked one.
  It opens in the same session once unlocked, with no reload. Logs: `seamless: seam …
  held as a door: its gate is locked`, `… opens: its gate is unlocked`. East and
  North are not locked and unchanged.
- The Strip-side gate (0x001693CE) stands at scale 0.9: its passage is 254.7 units
  wide against Freeside's 283. A crossing and a nav walker use the narrower of the pair,
  so feet that cleared one jamb are not put down inside the other's collision.
- Lighting at the walk-through: the sky keeps its weather, its fade and the
  image space, takes the new worldspace's weather lists for later changes,
  and is not rebuilt (the gates' climates differ only in their weather
  lists [observed]); the region weather's instant snap on a world change is
  not taken, and no weather roll replaces the carried weather while the seam
  joins the two worlds (`SkyState::seam_hold`; the entered world's lists
  take over once the seam ends). Log: `sky: seam into …: weather … kept`
  [owner 2026-12-18: lighting unchanged on walking in].
- The far side loads for the game: while a seam is staged, the cells around
  the far world's cell beyond the opening (`Game::seam_cells`, set by
  `seam::load_far_side`) are loaded with the player's, so their OnLoad and
  GameMode blocks run while the far side is drawn, as a cell's do when its
  3D loads. At the walk-through the area left stays loaded as the far side
  (`Game::complete_seam_crossing`): nothing loads anew, and no OnLoad runs
  again, at the opening. Without it the east gate's night lamps (SCPT
  0x00174E2F: OnLoad arms the GameMode block that disables them by day) were
  lit through the opening at noon and went out in the frame of the
  walk-through [observed 2026-12-18, smoke frames]. Log: `seamless: the far
  side around cell 0x… loads for the game (seam)`.
- No autosave at a walk-through: it is continuous walking, and the save's
  snapshot stalled the frame at the opening (115 ms measured at the east
  gate) [design]. Travel behind a loading screen or a seamless door still
  autosaves.
- The clock goes on through a walk-through. A change of place the script runtime was not
  told of is a loading screen's: for the two frames after it `run_scripts` holds
  `Game::loading`, so no game time passes, no GameMode, quest or OnLoad block runs, the
  residents stand still (`residents.rs`), nobody fires (`npc_combat::fight`,
  `use_weapon::shoot`), the AP does not regenerate and `Begin MenuMode 1007` blocks run
  [observed: the state streams of six walk-throughs, 2026-12-21: `time_s` stood still in the
  frame of the crossing and the next]. A walk-through has no loading screen, so `apply_swap`
  hands the runtime the place with the cell (`Runtime::crossed_seam_into`) and no frames are
  frozen [design]. The cell entered, the near gate's script, `GetInCell` and
  `GetInWorldspace` (the simulation's player cell) and the music, region and acoustic
  changes (read from `Location` each frame) are what they were and do not wait for it.
  The original has no seamless crossing; at a load door it shows a loading screen and its
  time does not count [observed: layer5-captures.md §8.3 e]. That a walk-through runs the
  blocks of a cell entered in play, with no `MenuMode 1007` frames, is an assumption
  [hypothesis]. Door travel and every other change of place keep the freeze.
- The player keeps their speed through a walk-through: it is a translation of
  the world they are in, not a door. The character is handed over with its
  speed, and put down by the arrival rule only while it stands on the ground
  (`SwapArrival::carried`, `PhysState::swap_place`); off the ground (a jump,
  a fall) it is carried as it was, with its air time and the heights it
  keeps, and not landed at the opening. The first version stopped the player
  and landed a jump there [observed: the owner's playtest 2026-12-19: no air
  momentum through the portal; `player view: landed` 25 ms after the flip].
- The frame of a walk-through is cheap: nothing is read, decoded or built in it
  that the approach could do. The entered world's persistent-reference index
  comes from the cache the staged world built (`WorldData::set_world`), not
  from reading about 6,000 records again (the way out of Freeside); each
  side's sky (the climate's weather lists, its regions' lists and their
  image-space adapters, some forty record decodes: 1 ms into Freeside, 4 ms
  out of it) is made while the seam is staged, a frame apart, and the
  crossing takes the entered world's (`worldspace::SeamSkies`; the sky it
  replaces still decides the weather shown, the clock and the rolls); the
  staged place's cells take their fade ranges as they load
  (`fade::fade_staged_cells`, 3 ms for every mesh of 25 cells at the
  crossing), and the staged space's placed-sound index is built while it is
  staged (`world_sounds::object_sources`, 2.3 ms for WastelandNV's list); the
  actor read-ahead lists its ring a few frames after the crossing
  (`readahead::RING_HOLD_FRAMES`). The steps of the flip are profile spans
  (`seamless::apply_swap`, `seamless::render_swap`, `world::set_world`,
  `sky::climate_swap`, `phys::swap_move` …) so a hitch at the opening names
  its cause; moving both places' root transforms alone costs the frame
  nothing measurable [design; observed 2026-12-19, owner's INI: the flip
  frame about 1.8 times the median frame, 1.3 to 2.8 over 16 runs of the four
  gates].
- NPCs: seam doors are on the nav graph (`NavGraph::seams`), and the walker
  walks straight through. A way's leg to a seam door ends 32 units in front
  of the opening on its centre line (`fnv_nav::path::SEAM_APPROACH`), where
  the walker takes over: ended at the door triangle's centre (180 to 260
  units back at the east gate), every new way of a chase sent the actor back
  there and it went to and fro before the opening for seconds [observed:
  owner's playtest 2026-12-19]. Same-space checks (StartCombat, alert,
  followers, GetDistance) consult `Seams::joined`.
  A resident that walks through a seam keeps its body: it goes under the other
  root as it is (`ChildOf`, its layers marked to take the new slot,
  `residents::drive`), where it used to be despawned and drawn afresh, which
  put its weapon away and took it out again as if it had used a door
  [observed: owner's playtest 2026-12-19].
- Fire, smoke and steam: both places are alive, so both burn. A seam's staged
  place is an exterior drawn through the opening; its placed fires, smoke and
  steam (add-on nodes and placed models) emit there as the current place's do,
  and nothing starts at the walk-through (a seamless door's staged place keeps
  its emitters quiet [design, #5771]). Each place's particle systems hang
  under that place's own root and serve its emitters only (`Key::root`):
  systems shared by every node of an ADDN were made for whichever place served
  them first and stayed under its root across the crossing, so the entered
  place's fires were drawn in the other world's coordinates and slot, which is
  not at all [observed: the walk-in smoke test, 2026-12-19: Freeside's burning
  barrels had no flame after the walk-in, nor through the opening]. The roots
  trade markers at the flip and the systems stay where they are. Log: once for
  each source, root and place, `particles: add-on node N: drawn in the staged
  place (layers …)`, then `… in the current place` after the walk-through.
- Detection: far actors within `SEAM_REACH` of the opening take part. A sight
  line with an end beyond the opening is split where it crosses the opening
  (`DoorFrame::crossing`), and each part is cast in its own world's
  collision. A line that meets the plane outside the opening is blocked
  [design].
- Shots: far actors within `SEAM_FAR_SIDE` (2000) of the opening have hit
  volumes in the staged collision world (`hitvol`). The rays of shots and
  projectiles (`combat::SeamThrough`) that pass through the opening continue
  in the other world, and a hit there counts against the far actor's real
  reference [design].

## 5. The view through the opening (portal camera)

Owner 2026-12-18: the per-shader mask was replaced by a portal camera, and
the gate's props stay. With the row off none of this exists: no portal
camera is active, no quad is drawn, and every layer is as before [design].

- Near and far: the main view draws only the world on its own side of the
  opening, the "near" one; a second camera (`portal.rs`, before the main
  camera) draws only the "far" one into a texture. The camera counts as
  behind the opening only inside a tunnel through it (128 units beside the
  opening, 1,024 behind it), so a third-person camera that lags behind the
  player after a walk-through still shows the world it is in, and the
  opening plane's far reaches elsewhere decide nothing (`place_layers::SeamView`).
- The portal camera has the main camera's place, lens and fog, and an
  oblique near plane on the opening, so the far world's parts on this side
  of it are not drawn. It renders only while the opening is in view, and only
  into the opening's rectangle on screen (its viewport and an off-centre
  sub-view of the main camera's lens); its culling frustum is rebuilt from
  that sub-view, so what is seen only through an off-centre opening is not
  culled. `NVF_PORTAL_FULL_VIEW=1` draws the whole screen instead, to compare.
- A quad in the opening, 8 units behind its plane from the camera, spanning
  the whole passage (jamb to jamb, the arch's underside over the middle)
  plus a 24-unit margin, shows that texture where it lies on screen and
  writes depth there. The margin puts the quad's edges behind the jambs and
  its top behind the arch, where the near gate's own solid parts hide them;
  the near world in front of it (the gate's posts, its open leaves, the
  chain-link) covers it, and the near world behind it is hidden. Only the
  main camera draws the quad (its own layer). The main pass keeps the quad's
  own depth for hiding what stands behind the gate plane. The far world's
  depth, normals and motion go into the main view's prepass at the opening
  (`portal/far.rs`, `portal_far.wesl`) only while the volumetric clouds draw
  [design]: the medium's trace marches the cloud volume from that prepass, one
  ray per pixel, and without the far depth the opening's pixels hold the quad's
  wall 8 units away, which the trace takes for ground. With the row off the
  pass does not run, and ambient occlusion, light shafts, the air, depth of
  field and temporal anti-aliasing at the opening see the gate plane's depth
  [observed 2026-12-23: the pass's pipeline was never queued before, as its
  render-world query looked for a main-world marker; it matched nothing].
  Measured for everyone (`NVF_PORTAL_FAR_DEPTH=all` against the default, clouds
  off, the East, North and Strip gates, the portal drawing the near world
  through `NVF_PORTAL_PARITY=1` for the standing views, the walk-ins frame-aligned
  as above; the owner's quality, 4x MSAA or TAA) [observed 2026-12-23]: the
  opening's mean |Δ| (of 255) between the two builds with the sun shafts on
  is 0.003, 0.025 and 0.000 (East, Strip, North), with the light in the air
  on 0.022, 0.036 and 0.31 (North's two builds with the air off differ by 0.34
  as well: run to run); Quality ambient occlusion darkens 1.7 % of the opening
  with the pass against 1.2 % without, 1.7 % beside it (East, standing; not
  measured standing at the other two), but across the walk-ins it appears or
  vanishes on 0.05-0.8 % of the view either way (appears / vanishes, without
  the pass then with it: East 0.22 / 0.06 and 0.05 / 0.20; North 0.31 / 0.15
  and 0.14 / 0.13; Strip 0.20 / 0.82 and 0.54 / 0.15), no better. 4x MSAA
  shows no artifact (the two builds differ by 0.04-0.09 over the view in the
  parity pose, 0.18-0.61 in the plain one, which is the fire's particles and
  the grass). Under TAA the walk-ins' frame-to-frame change over the view
  goes from 2.1 to 4.2 (East) and 1.7 to 3.6 (North) per shot and the picture
  from |Laplacian| 6.6 to 8.1 and 7.2 to 8.8 (the far side's own walk: 5.8
  and 6.6), though the middle of the opening alone changes less at Strip (0.85
  to 0.67) and more at East and North (0.90 to 1.17, 0.48 to 0.57). The pass is
  left as it was, on only while the clouds draw: it brought no measurable gain
  to the other effects and, under TAA, more change and a harder picture;
  far actors moving in the opening and depth of field were not measured
  apart. The quads themselves (the light in the air's openings) are written
  whenever a portal is on, clouds or not: only the pass is gated. `NVF_PORTAL_FAR_DEPTH=0`
  skips both, `quads` writes the quads without the pass, `all` runs the pass
  whenever a portal is on (measurement only). From 306613841 until this
  change the quads were written only while the clouds drew, so with the
  clouds off the light in the air's openings were empty and the main view
  composed its air over the opening as well, on top of the portal's own (its
  log line said the openings were "left to this view") [observed 2026-12-23];
  what doubled is the stretch from the eye to the gate plane, the quad's depth
  [from the code]. Standing at the East, North and Strip gates (same pose, two
  runs each) the opening's air factor (on / off) was 1.055, 1.048, 1.073 with
  the quads gated and 1.055, 1.066, 1.072 without, the builds 0.13-0.5 of 255
  apart in the opening, as two runs of one build are (0.2-1.1): that stretch is
  short at those poses.
- The portal views' temporal jitter and mip bias [observed 2026-12-23]: the
  portal cameras carry `TemporalJitter` and `MipBias` while the main camera
  does (`portal.rs` `view`), but only the main view's are written each frame
  (the upscaler's `prepare`, or `taa.rs`); the portal views' stay at
  offset (0, 0) and bias 0 in every mode (a log line from the render world,
  `NVF_PORTAL_JITTER_LOG=1`, under FSR Quality: main view jitter (0.25, -0.17), bias -1.59
  at 853 x 533, the portal view (0, 0), 0.0 at 1280 x 800; under TAA the same, bias -0.5).
  So the opening is drawn unjittered at full target size, resolved by the
  main view's TAA or upscaler as one more sample position, with a mip bias 0.5-1.6
  above the main view's. `portal/far.rs` `follow_jitter`, which should copy
  them scaled to the target, never ran (it filtered the render world by main-world
  markers); it now finds the views by their render entities and runs with
  `NVF_PORTAL_FOLLOW_JITTER=1`. Measured on, against off (standing at each gate,
  16 frames, the opening's interior; the far side's own view as truth), TAA:
  sharpness |Laplacian| East 15.5 off, 11.6 on, truth 10.6; North 16.1, 11.9,
  11.6; Strip 19.2, 13.4, 10.0 (closer to truth on); frame-to-frame |Δ| East
  0.135, 0.581, truth 0.342; North 0.410, 0.838, 0.630; Strip 0.158, 0.711,
  0.381 (off is calmer than truth, on is 1.3-1.9 times truth); FSR Quality
  |Laplacian| East 10.8, 10.6, truth 12.1; North 11.6, 11.0, 13.3; Strip 12.2,
  11.2, 11.8 (no gain) and |Δ| 0.108, 0.146, truth 0.156 (East; North 0.170,
  0.409, 0.310; Strip 0.139, 0.203, 0.159). The walk-in's swap pair varies
  more between two runs (East TAA, on: 1.65 and 3.68; off: 3.79 and 4.30) than
  between the arms. Left off: the sharper picture is closer to the truth under
  TAA only, and costs flicker above it; DLSS is not on this machine (its files
  are not in the dlss folder), so it is untested. The followed offset is the
  main view's scaled by the target's size over the main pass's: Bevy applies a
  view's jitter in its own viewport's pixels (for a portal its rect, in target
  pixels) and the quad reads the portal's texture at each main-pass pixel's
  place, so that offset moves the opening's content as far on screen as the
  main view's jitter moves the world around it [from the code]. Why the
  followed opening flickers more than the truth under TAA, where the ratio is 1
  and the offset the main view's own, is not found. A smaller offset (scaled by
  the rect instead of the target, tried in measurement and not kept) gave,
  under TAA, standing, the portal drawing the near world, frame-to-frame |Δ|
  0.243, 0.294, 0.207 (East, North, Strip) against the direct view's 0.270,
  0.253, 0.278 and the target-scaled 0.314, 0.436, 0.357, but |Laplacian|
  10.7, 12.1, 10.5 against 7.2, 6.8, 7.6 (target-scaled 8.8, 9.9, 8.6;
  unfollowed 8.1, 9.1, 8.7): less jitter, calmer and harder. Still off.
- Layers in a seam: the cameras that go with the player draw the near slot
  only; the sun and the other lights that go with the player light both
  places, so light runs on across the boundary [owner decision]. Sun
  shadows: each view takes only the casters of the world it draws, every
  cascade, the portal with the main camera's cascade matrices and maps of
  its own; the player's body and anyone straddling the opening cast in both.
  So the street seen through a gate has the shadows it has after walking in,
  and the place left keeps its own when looked back at. A walk-through
  moves every cascade's anchor with the offset, so the texel grid stays on
  the ground. With the casters of every loaded world in every view, the
  displaced copies of the other worlds cast across the street and the
  entered world's own shadows appeared only at the crossing [observed: frame
  pairs at all three gates both ways, 2026-12-21: shadow appearing or
  vanishing at the crossing 2.6–31 % of the view before, at or below a
  walking frame pair's after]. `NVF_SEAM_SHADOWS=shared` gives every view
  every world's casters again, to compare. The sky dome, its clouds, the
  stars and the moon are seen from both slots (`SeamSky`). The volumetric
  clouds' field and their plane move with the walk-through's render jump
  (`cloud_shadows.rs` `seam_anchor_step` across, `seam_ground_step` up), so
  the sky's clouds stay where they were [observed 2026-12-23, row on, the
  shot of the swap frame against the one before it: 0-1.3 % of the sky's
  pixels changed by more than 10 % at the five walks with a pair, against
  23-48 % at the East and North gates with the field moved across alone;
  graphics-enhanced.md §3.23]. An NPC or
  creature within the band of the opening (`SeamStraddle`) is on both
  slots, so each view draws its part on its own side of the plane.
- The sky parts (clouds, stars, moon) carry a large sort bias so they draw
  first; their pipelines take no depth bias from it (`sky.rs`
  `SkyDisplay::specialize`). Under the portal camera's oblique near plane the
  sky's depths are large, and that bias pushed the blended layers behind the
  opaque dome: no clouds were seen through the gates [observed: owner's
  playtest 2026-12-19].
- Blended shapes (smoke, fire, glows) fade where they meet the surface behind
  them by the distance between the two along the view (`nif_material.wesl`
  `soft_fade`). Under the portal camera's oblique near plane the projection's
  depth row is not (0, 0, 0, near): the far world's depths lie near 0 and
  depend on the pixel, so `near / depth` is no distance there. The fade took
  it for one, and Freeside's smoke columns drew as columns of dots against the
  sky through the north gate [observed: owner's playtest 2026-12-19, IMG18;
  2026-12-22 at the north seam pose (scenario 24200), the mean |Laplacian| of
  the sky above the gate 24–34, 9–15 with the distances taken through the
  view's own depth row as now, 5.5–11 with the row off (no portal)]. The
  imposters near an opening and their full-size twins (the Freeside sign) are
  drawn as with no seam: hiding them while a seam was staged, for those dots,
  changed nothing the dots did, and the sign vanished whenever the north gate's
  seam was staged, at the hand-over to that gate too [observed 2026-12-22:
  frames before and after the hand-over, scenario 24500's pose].
- The gates (`SEAM_GATES`, the six gate props of §2) are drawn and collide
  as doors that open in place. While the row is in effect they stand open
  at rest, from the start, after a load and when the row is switched on: no
  swing and no sound [owner 2026-12-18: "we shouldn't have to open the
  gates"]. With the row off they stand closed at rest, as the original's
  static. All open outward, away from Freeside [owner 2026-12-18]:
  Freeside's three, whose "Open" swings into town, take that pose mirrored
  through the gate's plane, for the drawn nodes and the keyframed bodies
  alike. Open, the leaves stand 21–66 units beyond the opening's jambs.
- The forcefield door in each opening carries a solid slab across it (one
  keyframed hull, [observed: fnvtool collide objects]); it is left out of
  both worlds' collision while the row is in effect and built again when it
  is switched off (`seam::forcefield_skipped`).
- The portal view has the main view's in-material lighting: image-based
  light, sun visibility, the sun cascades' matrices, fog, and with the
  Enhanced/Physical rows ambient occlusion, the aerial LUT, the GI volume
  and skin scattering. The occlusion and skin passes turn the portal's
  depth into distances through its own projection
  (`portal::depth_distance_terms`): the near plane at the gate changes the
  projection's depth row, and `near / depth` put the street a few units
  from the eye, so the lighting matched none of the occlusion's texels and
  the opening had no occlusion (East gate, Quality, the portal drawing the
  near world: 0.1 % of the opening darkened against 1.7 % beside it; 1.3 %
  since) [observed 2026-12-22]. Under temporal anti-aliasing or an
  upscaler it takes the main camera's jitter and mip bias, and samples by
  the ray, so the opening shows its part of the image at the upscaler's
  render size. Measured at the same pose against the main view
  (`NVF_PORTAL_PARITY=1` draws the near world through the portal): within
  0.5 % in the default preset [observed]. The staged seam's far world has its
  grass, imposters, distant objects, distant trees and distant lights too,
  under the staged root, traded at the walk-through, so nothing is built
  again there; the view-only seam through the other gate draws its cells
  only.
- The light in the air (row `volumetric-light`, `medium_air*`) through the
  opening is composed in the portal view, on the far world's own light:
  each active portal camera carries the main camera's `AirCamera` with a grid
  of its own (`medium_air_grid.rs` `follow_portal_air`, `portal_grid`: the
  main grid's slices over at most 96 columns), so the grid, filter and
  composite passes run in the portal view, on the portal's own sun cascades
  (the far world's casters), over its sub-view's rays and through its oblique
  lens (the composite reads its depth through `portal::depth_distance_terms`).
  The main view's composite passes the opening's pixels through (a pixel whose
  depth samples all lie at or behind the quad's plane, at most 12 units in
  front of it: `air_in_opening`), so the air is composed once there, and a
  gate leaf, fence or post in front of the opening is composed in the main
  view. The air's constants, share, fog and light direction are the main
  camera's; the local lamps and ground haze (Physical lighting) stay the main
  view's. Not done: a portal view reads neither the terrain shadow map (made
  from the current world's heights, `sun_heightfield.rs`) nor the cloud shadow
  image, so the air through the opening is shadowed by the far world's
  cascades alone. Measured with the row on, the sun low, the six walk-ins and
  walk-outs [observed 2026-12-22: frames 40 units before the plane, 20 units
  before it and 20 past the far door with the row off as the truth; mean
  |Δ ln R| of the air's effect]: the crossing changed the view by 0.021-0.038
  before, 0.006-0.022 now, against 0.006-0.024 for 40 units of walking; one
  case, out of Freeside to the Strip, still changes 2.4 times as much as its
  walk (the opening's air 0.048 against 0.033 after the crossing). TAA, FSR and
  4x MSAA give the same at the East gate.
- Known gaps [design]: post effects (bloom, light shafts, auto exposure,
  the grade, heat haze) are the main camera's and apply once to the whole
  frame, the opening included; far actors moving in the opening carry the
  camera's motion only, not their own, for temporal anti-aliasing and
  upscalers, and the opening is drawn unjittered, at mip bias 0, whatever
  the main view's jitter and bias are (the entry above: following them is
  measured and left off; under TAA the opening is then harder and calmer than
  the far side's own picture, and flickers more than it with them); the
  volumetric clouds through the opening are composed by the
  quad (the entry below), not drawn by the portal; SSGI and SSR run on the main view only;
  far water through the opening reflects only the sky (the mirror camera
  follows the near world); the reflection cube is the main camera's only;
  a scope's lens and JIP extra cameras show the near world only.
- The volumetric clouds (row `volumetric-clouds`) through the opening
  [design; measured 2026-12-23]: while the volume draws, the portal camera
  stops drawing the weather's flat cloud layers (`portal.rs` `portal_clouds`,
  in the frame `hide_flat_layers` moves them for the main view and the far-depth
  pass has drawn the opening), and the quad adds the medium's far buffer, the
  volume the main view's trace marched, premultiplied over the pixels where the
  far view shows sky (its prepass depth cleared or at `sky::SKY_DEPTH_FROM`,
  tested per MSAA sample). The sky there is therefore the main view's volume,
  the dome's sun, stars and moon beneath it. When the portal turns off, a few
  frames before the swap, 0-3.3 % of the sky's pixels change by more than 10 %
  (82-96 % while the opening drew the flat layers); at North in two pairs
  70-160 ms earlier still change 4.4 % (a few cloud patches brighten for some
  frames, cause not found). A proxy drawn in the portal camera's own view was
  tried first and showed no cloud (cause not found); it is not in the tree.

## 6. Actors across the opening

- Far actors within `SEAM_REACH` of an opening are simulated at full rate
  (the staged streamer's cells count as loaded in their own worldspace).
- Their feet are placed on their own world's ground (foot IK casts in the
  staged collision, translated by the seam's own offset).
- Combat: alert distances, goals and posts across a seam are measured in
  the target's world (`Seams::joined`); a fighter's anchor moves with the
  frame at a walk-through (`npc_combat::frame_shift`); a gunman fires
  through the opening (`shot_clear_seam`); creatures that cannot open
  doors still walk through a seam (it is walked, never opened).
- What "NPCs fade in as you walk into the Strip" is: the gate door's own `OnActivate`
  script (SCPT 0x00119787 on 0x00116425), which the walk-through runs, moves the arrival
  crowd with `MoveToMarkerWithFade` and enables others with a fade. Behind the original's
  loading screen that is presumably not seen [hypothesis]; here, 13 bodies drawn ~760 frames earlier dither from
  full to nothing over frames 0..+87 (2 s, `nvf_play::fade`) and back in from +88, and
  five more fade in from +12..+21. Walking out of the Strip shows none, and the East gate's
  walk-in no script fade at the crossing [observed: state stream schema 5 (`rig.presence`),
  frames and log, 2026-12-23, owner's ini]. The door script only starts quest 0x00151E2B;
  the moves and enables are SCPT 0x0016A99B's GameMode runs while that quest runs: all
  the `MoveToMarkerWithFade` calls in one run, then one Disable or Enable per run, 15
  runs [documented: fnvtool script decompile]. At a seam walk-through that batch is now
  instant (`nvf_play::fade`, `SEAM_INSTANT_SECONDS`): a fade starting within 1 s of the
  game's clock after the crossing, for a reference in the place entered, draws its end
  state in the frame it starts, and the simulation hold behind it ends at the next tick
  (a `MoveToMarkerWithFade` moves then, its meshes drawn where they stood until it does;
  a held `Disable` disables then), so the crowd is already placed and functioning on
  arrival. Fades outside that window or place (0x0016473A, GSVictorDisabledRef, is a
  Goodsprings creature, not in the Strip), and every classic-door fade, are timed as before
  [design].
- Apart from that the far NPCs appear, they do not fade: the staged copy's cells go in
  fully drawn (`fade_levels` stayed empty on the staged and view streamers), and a body is
  drawn by one of two paths that give it no fade range of its own: a placed actor with no
  AI is parked in `Streamer::waiting` until its cell is in and its parts are read
  (`world::draw_waiting_actors`); an actor the AI runs is drawn by `residents`
  (`nav::show_actor`) under the place root, not under its cell, once its cell is in
  `Streamer::loaded`, within the frame's spawn budget and once its parts are read.
  Staging begins only with no loading screen up (`stage::stage`, 5 Hz), so a run through
  a gate that starts the moment the game does finds the copy still filling: 36-50 frames
  for its cells and NPCs, the nearest (628 units behind the Strip's opening) 3-4 frames
  after the first cell, the last 7-12 frames before the crossing [observed: as above].
