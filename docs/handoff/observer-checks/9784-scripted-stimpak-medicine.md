# Does a Stimpak cast by a script heal with the player's Medicine?

Priority: P2
Needs: any save outside Hardcore, unattended; Lonesome Road for the last step
Spec: #9784, [aid-items.md](../../spec-notes/aid-items.md) §4

`player.CastImmediateOnSelf` of an ingestible: ours gives it the potency (Medicine or
Survival) and the perk factors of a normal use, and makes no addiction roll [hypothesis: a
comment in Lonesome Road's auto-inject quest script].

With `player.SetAV Medicine 100` and health well below its maximum, log `player.GetAV
Health` before and in the next frames after each of:

1. `player.EquipItem Stimpak` (the use, for comparison);
2. `player.CastImmediateOnSelf Stimpak`;
3. the same cast at Medicine 0, and at 100 with Better Healing;
4. `player.CastImmediateOnSelf NVDLC04AutoInjectStimpak`, with Lonesome Road.

Report the health gained by each. The cast scales if step 2 gives what step 1 gives, and
does not if it gives the same amount at both skills.
