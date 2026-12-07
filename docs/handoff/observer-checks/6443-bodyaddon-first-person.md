# Do armor parts in BodyAddOn1–BodyAddOn3 show arm-weighted shapes in first person?

Priority: P2
Needs: first-person screenshots in original FNV; any save with console access
Spec: #6443, [actors.md](../../spec-notes/actors.md)

Ours since #6443 (`fnv_actor::first_person::show`): armor and armor-addon parts keep the
precedence `UPPER_BODY` (`Show::Arms`) > `LEFT_HAND | RIGHT_HAND | PIPBOY` (`Show::Whole`)
> `BODY_ADDON_1 | BODY_ADDON_2 | BODY_ADDON_3` (`Show::Arms`), so combined hand/Pip-Boy
parts such as vanilla `ARMA 0009FB03` (`RIGHT_HAND | BODY_ADDON_3`) stay `Show::Whole`
while pure `BodyAddOn1`–`BodyAddOn3` parts enter `Show::Arms` so their arm-named or
arm-partitioned shapes draw in first person and non-arm torso shapes stay excluded
[hypothesis].

In original Fallout: New Vegas, from any save in first person:

1. Equip a vanilla armor or armor addon that sets `BodyAddOn1`, `BodyAddOn2`, or
   `BodyAddOn3` (for example an outfit carrying `ARMA 0009FB03`, and any vanilla or
   test armor whose `BMDT` sets only `BodyAddOn1`/`BodyAddOn2`/`BodyAddOn3` with
   arm-weighted and torso-weighted shapes).
2. View the player's arms in first person with hands lowered, with fists/a weapon raised,
   and with the Pip-Boy raised; compare against third person to confirm which shapes are
   present on the mesh.

Report for each equipped piece which arm-weighted shapes are or are not visible in first
person, whether non-arm/torso shapes on the same `BodyAddOn1`–`BodyAddOn3` mesh stay
hidden, and whether combined `RIGHT_HAND | BODY_ADDON_3` parts (`ARMA 0009FB03`) draw
their whole mesh in first person.
