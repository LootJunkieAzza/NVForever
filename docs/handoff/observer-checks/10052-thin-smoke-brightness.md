# How bright are the swamp gas and the chimney smoke, by day and at night?

Priority: P2
Needs: unattended; any save; screenshots, HUD off.
Spec: #10052, `docs/spec-notes/nif.md` §6 "Alpha blend of unlit shapes" (particle systems).

NVForever scales a blended particle's colour by its alpha, less the deeper the system's
squares lie on one another [hypothesis, fitted to a blend in display values]. That makes
the pistol's dust and the missile's fire look like the original's, and these two much
brighter than before: a tan cloud by day, a grey one at night [observed in NVForever].

Steps, in WastelandNV with weather NVWastelandClear forced, waiting 15 s at each place, then
four frames 2 s apart:

1. Swamp gas: feet at -47031, -27775, 5535, heading 0, pitch 12 down; hours 12 and 23.
2. Chimney smoke: feet at -75825, 69900, 6250, heading 0, pitch 15 up; hours 12 and 23.

Report the frames' paths, and for each the display colour of the thickest part of the cloud
and of the same place without it.
