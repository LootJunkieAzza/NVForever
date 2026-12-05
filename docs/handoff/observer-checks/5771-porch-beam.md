# How bright is the Prospector Saloon's porch light beam over its shut door at 23:00?

Priority: P2
Needs: any save that can reach Goodsprings; unattended (the time set to 23:00, the camera put at
one pose, the beam disabled and enabled again by console, screenshots); no add-on
Spec: #5771, [seamless-doors.md](../../design/seamless-doors.md) §9 "Known limits",
[nif.md](../../spec-notes/nif.md) "Emissive multiplier of unlit shapes",
[world.md](../../spec-notes/world.md) §8 (external emittance)

The porch lamp of the Prospector Saloon hangs a light beam in front of the outside door: the
reference 0x0016B5EB, base FXLightBeamBrtW02 0x0002EAC3, scale 0.13, at (−67762, 3466, 8571),
152 units in front of the door's opening, its emittance (XEMI) InvertedDaylightWarmRegionNV
0x00171CDF [observed: FalloutNV.esm, `fnvtool esm decode`]. Its model
(`meshes\effects\ambient\fxlightbeambrtw02.nif`) draws the beam as an unlit shape on
`textures\effects\FXSoftGlowBeamMulti.dds`, blended SRC_ALPHA / ONE (additive), external
emittance on (shader flag bit 29), material emissive white × 2.5, full within about 10° of
facing the camera and gone past 80° [observed: `fnvtool nif decode`; nif.md]. The region's
weather has black sunlight by day and (255, 207, 117) at night, and in game the beam is
invisible at noon [observed: world.md §8, the owner's screenshot].

NVForever draws it by the rules for additive unlit shapes. In an HDR view (the light glow on)
an unlit shape is drawn as bright as its emissive light, so this beam adds 2.5 times its
texture's light at night [hypothesis: nif.md "Emissive multiplier of unlit shapes"]. Its fan
hangs between the porch and the door. With NVForever's default graphics at 23:00, the camera
220 units in front of the door's opening and 15° down, the door's area in the picture averages
109.7 grey levels (sRGB) with the beam and 51.3 with it hidden (`--hide fxlightbeam`) on the
shut door, the Seamless doors row off. Through the open door (row on) it is 110.8 against 31.4:
the beam veils the room seen through the doorway, the owner's "haze" [observed: NVForever
frames of 2026-12-05]. Whether that is as bright as the original's beam is not known.

1. At 23:00 (`set gamehour to 23`), stand on the porch 220 units in front of the outside door
   0x0010636F, at (−67766, 3398), facing the door (`player.setangle z 0`), looking 15° down
   (`player.setangle x 15`), so the door fills the middle of the picture. Wait a few seconds
   and take a frame.
2. Then `prid 0016B5EB`, `disable`, and take another frame from the same place; `enable` it
   again.
3. Optional: the same two frames at 12:00 (the beam should not show by day).

Report the frames, and the mean grey levels of the door (the leaf between its frame, sill to
lintel) and of the porch floor in front of it, with and without the beam. If the original's
beam lifts the door about as much as ours (from about 51 to about 110), our beam is as bright
as the data asks, and the veil over an open doorway stays. If it lifts it much less, our rule
for unlit shapes in HDR views, or the external emittance's strength, overstates this beam, and
the fix goes into nif.md and the shaders for every beam like it, not into the doorway.
