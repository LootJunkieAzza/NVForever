# Seamless locations (#8713)

Walk into Freeside through its main (east) entrance with no gate, no loading
screen, no black and no cut. This extends seamless doors
(docs/design/seamless-doors.md) to one worldspace gate. NVForever's own design;
the original shows a loading screen at the gate
[observed: docs/spec-notes/loading-screens.md §4a].

## 1. Owner decisions

- New settings row "Seamless locations", off by default, needs Seamless doors.
  [owner 2026-12-17]
- Co-op sessions keep the classic gate (loading screen), as seamless doors
  keep classic doors in co-op. [owner 2026-12-17]
- Companions and followers walk through the opening themselves; they do not
  appear beside the player. [owner 2026-12-17]
- East gate only to start. [owner 2026-12-17]
- This gate overrides, for this gate only, seamless-doors.md §1/§8: "two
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

## 3. Model

- Actors keep their real worldspace/cell/position in the sim. T is applied
  only at rendering, physics, detection and the nav walk-through.
- The far world is the existing seamless "staged place", under the staged
  root, translated by ∓T, masked per fragment to the near opening.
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
- Aperture mask: vendored bevy_pbr binding 57 (`aperture.wesl`,
  `aperture.rs`). Each mesh carries a place slot, and actors halfway through
  the opening are exempt. The main view's prepass discards too, so the near
  place's depth does not hide the far place through the opening. The views
  carry the mask only while the row is in effect (`ApertureOn`): with it off,
  every pipeline is as without the feature. Shadow passes are not masked, so
  the far street's shadows stay continuous [design].
- The gate itself: the chain-link gate in each opening (`SEAM_GATES`,
  0x00169450 and 0x0016AE37, `NVFreesideStripDoor`) is disabled while the row
  is in effect, so the opening is a gap to walk through, and enabled again
  with the row off [owner 2026-12-18].
- Walk-through: `seam::walk_through` flips the world when the feet pass the
  opening plane. The near door's script runs without travel, and
  `Game::complete_seam_crossing` does not bring followers along. Eye
  adaptation is rebased, not reset.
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
