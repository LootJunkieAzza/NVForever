# How far do the Prospector Saloon's lamps light the floor towards its front door at night?

Priority: P3
Needs: any save that can reach Goodsprings; unattended (the time set to 23:00, the camera put at
two poses, lamps disabled and enabled again by console, screenshots); no add-on
Spec: #5771, [seamless-doors.md](../../design/seamless-doors.md) §10 "Light through the
doorway", [world.md](../../spec-notes/world.md) §8 (placed light radius)

With the Seamless doors row on, an open seamless door lets each place's lamps light the other
place through the doorway's lit gap, each with its own colour, strength and attenuation, the
light falling to 0 at the lamp's radius as 1 − d²/r² [design, #5771 rule 4; the attenuation
a hypothesis, nvforever `lights.rs`; the light at an actor follows the same curve within
about 5 of the original's: observer check 93, job o29_light]. The smoke scenario
seamless-door-light expects the Prospector Saloon's lamps to light the porch in front of its
open door at 23:00. They do not, in ours: the porch in front of the doorway is the same with the
door shut and open, to 0.01 grey level (mean of the porch floor before the sill, frames of
2026-12-05) [observed].

The lamps' reach, from the records [observed: FalloutNV.esm, `fnvtool esm decode`; a placed
light's radius is its base's DATA radius plus the reference's XRDS, world.md §8]: the saloon
(GSProspectorSaloonInterior 0x00106185) has 24 LIGH references. Door B, 0x0010618E at (64,
−884, 3456), has its opening's centre at (128, −881, 3544), 128 wide and 175 high, the room on
its +y side [observed: the opening NVForever takes from the door's model, logged when the pair
is staged]. The four nearest to it by their light's edge:

| Reference | Base | Radius (base + XRDS) | Colour, fade | At | Nearest point of the opening |
|---|---|---|---|---|---|
| 0x00107C94 | OurLadyHopeRedAmbient 0x000B7B8D | 256 + 46.1 = 302.1 | (99, 65, 1), 1.0 | (−96, −768, 3648) | 197 |
| 0x00107CFE | OurLadyHopeRedAmbient 0x000B7B8D | 256 + 89.5 = 345.5 | (99, 65, 1), 1.0 | (430, −560, 3646) | 400 |
| 0x0016CD72 | OurLadyHopeRed 0x000B7B82 | 256 − 41.3 = 214.7 | (251, 149, 36), 1.0 | (281.3, −603.0, 3584.0) | 292 |
| 0x00107CFF | BasementLightKeyNeutral 0x000695C0 | 200 + 19.8 = 219.8 | (173, 170, 160), 1.9 | (117.7, −575.7, 3604.9) | 305 |

Only 0x00107C94 reaches the opening. By the curve above and through the outside door's
opening as the placed view lays it on door B's sill (0x0010636F's, 105 wide and 144 high, with
2 units of margin), it lights the floor outside at most 5.5 % of its own light, on a strip
within 11 units of the sill [computed from the records]. The other way round, the porch lamp
ExtLightWarm 0x00171C96 (base 0x00171CE0: radius 200 + 37.8, colour (254, 209, 73), fade 2.2)
lights the saloon's floor up to 23.7 % of its light at the sill and to 39 units in
[computed].

The original never opens this doorway, but it shows how far these lamps reach towards the door
inside:

1. In GSProspectorSaloonInterior at 23:00, put the camera 200 units inside door B's opening,
   at (128, −681) and the player's eye height, facing the door (heading 180), looking about 30°
   down so that the sill and the floor before it fill the lower half of the picture. Take a
   frame. Then disable 0x00107C94 (`prid 00107C94`, `disable`) and take another; then
   0x00107CFF and 0x0016CD72 as well, another; enable all three again.
2. Outside at 23:00, put the camera 220 units in front of the outside door's opening, at
   (−67766, 3398) and the player's eye height, facing the door (heading 0), 15° down
   (seamless-door-light's shut frame). Take a frame, then one with the porch lamp 0x00171C96
   disabled.

Report the frames and the floor's grey levels at the sill and 32 and 64 units inside it (1),
and on the porch floor before the sill (2). If the floor at the sill inside darkens with the
lamps off, the lamps reach farther than their records' radii by our curve, and an open doorway
would light the porch: seamless-door-light's expectation would then hold, and our attenuation
or radius reading is short. If it does not, the open doorway leaves the porch as it is with
the door shut, as ours does. Frame 2 compares the porch's own light with ours.
