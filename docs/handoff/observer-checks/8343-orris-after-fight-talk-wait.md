# How long does Orris stand still after his talk at the ambush?

Priority: P2
Needs: G.I. Blues (VMS19) with Orris hired, a save just before his detour; a person at the keyboard to follow him, or the player moved along; sound on or IsTalking
Spec: #8343, [packages.md](../../spec-notes/packages.md) §3 and §4

Ours: `VFSOrrisREF` finishes `VFSOrrisAfterCombatDialogPackage`, which the third thug's OnHit
gives him, stays 14.4 s on it reading DONE (`ai::FINISHED_SCRIPT_PACKAGE_HOLD`, taken from two
packages that are no Dialogue ones), then up to 10 s more until his next package choice, and
only then takes up `VFSOrrisDetour03Package` [hypothesis for a Dialogue package]. A Dialogue
package that talks to another actor than the player goes at once (#9161) [hypothesis]. That
does not cover him: his package (PACK 0x00118AAD) talks to the player, and neither a
duration nor Continue If PC Near keeps him on it [observed: FalloutNV.esm, `fnvtool ai
show`, 2026-12-25].

Follow him through the ambush and stay within about 300 units of him. From his third shot
until he walks off, sample about 14 times a second on him: `GetIsCurrentPackage` of both
packages, `GetCurrentAIPackage`, `GetCurrentAIProcedure`, `IsTalking`, his position. Three
runs, and one more in which the player stays 1,500 units away after the talk.

Report:
1. The seconds from the sample `IsTalking` falls to 0 to the one his package changes, and
   to his first step.
2. What the procedure reads in between (17 DONE, or 43 DIALOGUE_ACTIVATE).
3. The seconds between his shots at the three thugs.
