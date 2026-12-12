# Co-op: an enable parent far from what it shows

A placed reference with an enable parent is shown or hidden by its parent, wherever the
parent lies [hypothesis: GECK wiki "Enable Parent"; `fnv_sim::World::is_enabled`]. The
parent is often a persistent marker in another cell, so in co-op the host's world has to
reach a guest through it even when the guest is nowhere near it.

## 1. The data: Broc Flower Cave

All [observed: `fnvtool world refs --cell RatCaveINT` and `fnvtool esm decode`,
FalloutNV.esm]:

- `RatCaveINT` (CELL 0x00103F5E, interior, "Broc Flower Cave") holds 11 Giant Rats (ACRE,
  base CREA `VSpawnGiantRatTier3RatCave` 0x0017283F, for example 0x00104011) and 11
  Rodents of Unusual Size (ACRE, base CREA `NVRatCaveROUS` 0x00162B3D, for example
  0x00162B41). None is initially disabled.
- Each rat's enable parent is the XMarker 0x00162B3F with the opposite flag; each Rodent's
  is the same marker without it. No leveled list or condition picks between them.
- 0x00162B3F is persistent and initially disabled, and its own enable parent is
  `WildWastelandEnabler` (REFR 0x000ED563, persistent, initially disabled).
- 0x000ED563 is placed in the interior cell 0x000ED50F, a holding cell no player visits.
- `WildWastelandQuestScript` (SCPT 0x000ED510) enables 0x000ED563 while the player has the
  Wild Wasteland trait (PERK 0x000ED568) and disables it again when the trait is gone.

So a player without the trait meets the rats, and a player with it meets the Rodents.

52 placed references follow 0x000ED563, directly or through a marker: 23 in Broc Flower
Cave, 7 in Searchlight Church Basement, 2 in Nipton, 1 in Fields' Shack, 1 in Cottonwood
Cove's camp and 18 in exterior cells [observed: `fnvtool world refs --interiors` and
`--world WastelandNV`, FalloutNV.esm, enable-parent chains counted].

## 2. What NVForever did (before the fix)

The host sends a guest the changes of the references in the guest's area (its interior
cell, or 9000 units around it outdoors), and a guest's digest covers the same area
(`engine/nvforever/src/coop/replication.rs`). 0x000ED563 is in no player's area, so:

- With the trait on the host only, the host's enable of 0x000ED563 never reached the
  guest. The guest kept its own rats, which the host's world has hidden, so nothing moved
  them, and the host's Rodents, shown only through their parent, stayed hidden on the
  guest while they fought both players [observed: two-player playtest, issue #7652].
- With the trait on the guest only, the guest's own quest script enabled 0x000ED563 and
  nothing put it back.

## 3. What NVForever does now

The area a guest hears of also holds every changed enable parent (or a parent's parent)
of a reference in the area, wherever it lies (`hears_of`). The host's change log sends
them, and a guest's digest carries them, so the host's flag wins both ways: the guest's
own script's change is found out of step and sent again.
