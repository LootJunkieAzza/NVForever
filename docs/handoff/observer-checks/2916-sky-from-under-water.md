# How much of the sky shows from under water, by depth?

Priority: P3
Needs: unattended, god mode; screenshots
Spec: #2916, [world.md](../../spec-notes/world.md) §6 "Under-water colour"

Ours: under water the sky takes the camera's under-water fog at its own distance, past the
fog's far plane, so it is the fog's colour alone [hypothesis]; what tells the surface from
the water is only the surface's own drawing. The original's one frame from just below a
surface (The Pitt's river) still shows the clouds faintly.

In the original, `NVWastelandClear`, 12:00, Lake Mead in WastelandNV cell (28, 16), HUD off,
clock stopped, the eye 20, 60, 180 and 400 units below the surface:

- a frame level, 45 degrees up, and 85 degrees up at each depth, facing north, and one
  45 degrees up towards the sun;
- the same 85 degrees up frame at 60 units with `NVBlackMountainWeather` (a cloudy sky) and
  at 23:00;
- whether clouds or the sun can be told in any of them, and the display colour in the middle
  of the up frames, and of the brightest and the darkest patch.
