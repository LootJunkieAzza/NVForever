# Can the player walk into a cave mouth's invisible door without pressing E?

Priority: P3
Needs: any save that can reach Zion Canyon (Honest Hearts); a person at the keyboard (walking
into the mouth, then pressing E); screenshots; no add-on
Spec: #5771, [seamless-doors.md](../../design/seamless-doors.md) §13 "Openings"

Many load doors are no door in the picture at all: an invisible door standing in a cave mouth
or a tunnel's end (`nvdlc02invisiblecavedoor.nif`, `nvdlc04invisiblecavedoor.nif`), a force
field's door drawn fully transparent (`forcefieldrightimpact01.nif`), a black curtain in a
doorway (`blackdoor.nif`). The invisible cave door's model has collision: a box on its node
`InvisibleCaveWall` and a packed triangle shape on `InvisibleCaveDoor`, both drawn with
alpha 0 [observed: the model's blocks, 2026-12-05]. With the Seamless doors row on, NVForever
makes such a door an opening: once its far side is staged and ready and the player is within
800 units, its pair stands open, the place beyond shows through the mouth, the door's
collision is off and the player walks in; E on it goes through at once behind the short fade
[design, #5771]. With the row off, the box blocks the mouth and E travels with the loading
screen, as for any load door [hypothesis: the original does the same].

In the original:

1. In Zion Canyon, walk straight into the cave mouth of the invisible door 0x02008E08
   (NVDLC02InvisibleCaveDoorEnter, at (10515, 35267, 5811) in NVDLC02ZionCanyon, leading to
   the interior cell 0x02008A43) without pressing E. Take a frame where the walk stops.
2. Then aim at the mouth: take a frame of the activation prompt, if one shows, and press E.

Report whether the walk stops at an invisible wall, and how far from the mouth (the frame of
step 1); whether touching the door does anything; what the prompt names; and whether E shows
the loading screen. If the walk stops at a wall and only E goes through, the opening walks
where the original stops the player; the row is NVForever's own and keeps it so (owner
2026-12-05). If walking in already goes through in the original, the opening matches it.
