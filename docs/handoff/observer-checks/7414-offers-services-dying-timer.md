# Does a killed vendor's package clear when fDyingTimer runs out, and never come back?

Priority: P3
Needs: console capture of a vendor sampled every frame (as #7414's), unattended; a plugin or
`SetGameSetting fDyingTimer 5` for the second run; no particular save
Spec: #7414, [vendor-services.md](../../spec-notes/vendor-services.md) §3

What we know [observed: 2026-12-11, #7414]: `CliffBriscoeREF` (`0x0008CD28`) read
`GetOffersServicesNow` 1 just after `KillActor` while his package was still `0x000CD214`,
and 0 about 2.2 s after the kill once `GetCurrentPackage` read `00000000`; fDyingTimer is
2 s in FalloutNV.esm. Ours since #7414: the package lasts exactly as long as the actor is
dying (fDyingTimer, the same moment OnDeath runs, #7372), then the dead actor has no
package and none is chosen again [hypothesis].

1. Kill Cliff with `KillActor` and log, every frame, `GetOffersServicesNow`,
   `GetCurrentPackage`, `GetDead` and the game time from the kill. Report the frame where the
   package turns `00000000` and its time from the kill (2.0 s, or later by how much).
2. Do the same with `fDyingTimer` set to 5 before the kill. Does the package now clear at
   about 5 s? If it still clears at about 2 s, the clearing is not fDyingTimer's and our
   rule needs another cause.
3. After the package has cleared, wait an in-game hour (or change cells and come back)
   and log the same values once more: does a dead vendor ever read a package or
   `GetOffersServicesNow` 1 again?
