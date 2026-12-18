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
- Offset T (FreesideNorth = WastelandNV + T) between opening centres:
  T ≈ (19082.7, −110106.8, −3327.5) [observed]. Land heights across the
  opening agree within 1–9 units at the centre, 40 within 900 out; no water.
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

## 3. Model

- Actors keep their real worldspace/cell/position in the sim. T is applied
  only at rendering, physics, detection and the nav walk-through.
- The far world is the existing seamless "staged place", under the staged
  root, translated by ∓T, seen only through the near opening (a portal
  camera, §5).
- Crossing the opening plane flips the world (player or NPC) with the
  existing place swap, a pure translation in place of the XTEL teleport.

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
- Walk-through: `seam::walk_through` flips the world when the feet pass the
  opening plane, once armed: the feet must have stood `SEAM_ARM` (16) units in
  front of the plane since the last flip, or be `SEAM_DEEP` (64) behind it
  (a load or teleport), so feet resting on the plane do not flip the world
  back and forth [design]. The near door's script runs without travel, and
  `Game::complete_seam_crossing` does not bring followers along. Eye
  adaptation is rebased, not reset.
- Several seams: East and North join the same two worldspaces, so every
  lookup goes by door (`Seams::offset_via`), and `Seams::joined` and the
  detection's `seam_pick` take the seam whose openings are nearest. Each
  offset maps opening centre to opening centre; the North and Strip openings
  are 0.10–0.11 rad off a half turn, so at their edges the two planes
  disagree by about 28 units, which stays inside `SEAM_DEEP` (no flip back)
  [design]. A door whose own bounds are empty (the Strip side's) takes its
  partner's at its own scale.
- Lighting at the walk-through: the sky keeps its weather, its fade and the
  image space, takes the new worldspace's weather lists for later changes,
  and is not rebuilt (the gates' climates differ only in their weather
  lists [observed]); the region weather's instant snap on a world change is
  not taken. Log: `sky: seam into …: weather … kept` [owner 2026-12-18:
  lighting unchanged on walking in].
- NPCs: seam doors are on the nav graph (`NavGraph::seams`), and the walker
  walks straight through. Same-space checks (StartCombat, alert, followers,
  GetDistance) consult `Seams::joined`.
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
  of it are not drawn. It renders only while the opening is in view.
- A quad in the opening, 8 units behind the gate's plane from the camera,
  shows that texture where it lies on screen and writes depth there. The
  near world in front of it (the gate's posts, its open leaves, the
  chain-link) covers it; the near world behind it is hidden. Only the main
  camera draws the quad (its own layer).
- Layers in a seam: the cameras that go with the player draw the near slot
  only; the sun and the other lights that go with the player light both
  places, so light and shadows run on across the boundary [owner
  decision]. The sky dome, its clouds, the stars and the moon are seen
  from both slots (`SeamSky`). An NPC or creature within the band of the
  opening (`SeamStraddle`) is on both slots, so each view draws its part on
  its own side of the plane.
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
  light, sun visibility, the shared sun cascades, fog, and with the
  Enhanced/Physical rows ambient occlusion, the aerial LUT, the GI volume
  and skin scattering. Measured at the same pose against the main view
  (`NVF_PORTAL_PARITY=1` draws the near world through the portal): within
  0.5 % in the default preset [observed]. The far world's grass, imposters,
  distant objects, distant trees and distant lights are drawn too, under
  the staged root, and traded at the walk-through, so nothing is built
  again there.
- Known gaps [design]: post effects (bloom, light shafts, auto exposure,
  the grade, heat haze) are the main camera's and apply once to the whole
  frame, the opening included; temporal anti-aliasing and upscalers see
  the quad's motion, not the far scene's; volumetric clouds and the
  medium's air are drawn in the main view only (the portal draws the flat
  clouds and the distance fog); SSGI and SSR run on the main view only;
  far water through the opening reflects only the sky (the mirror camera
  follows the near world); the reflection cube is the main camera's only;
  a scope's lens and JIP extra cameras show the near world only.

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
