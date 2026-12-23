# Spec note: a calling reference for the base form a function takes

Some extender functions take a base form (an activator, a placeable water, a base
container) as an optional argument, and also have a calling reference. Written without
the argument, they act on the calling reference's base. Found with Bottle the Water,
which asks the reference under the crosshair for its water (#9344).

## 1. What the documents say

- [documented: the GECK wiki syntax lines, as `schemas/script/functions.json` holds
  them]
  - GetActivatorWaterType, GetActivatorSoundActivate and GetActivatorSoundLooping have a
    calling reference, and their one parameter (`activatorOrPlaceableWater`, `activator`)
    is optional.
  - SetActivatorWaterType has a calling reference; its `activator`, after the water
    type, is optional.
  - BaseAddItem has an optional calling reference, a container
    (`[container:reference]`), and an optional `baseContainerForm` after the item and
    count. BaseRemoveItem has the same calling reference, but its row lists the base as
    needed.
- [documented: xEdit wbDefinitionsFNV.pas PWAT DNAM; [activators.md](activators.md)
  §9.1] A placeable water's water type is the second field of its DNAM. It has no WNAM.
- [observed: 2026-11-25, `w6d9_30_activator_water_prompt_radio_and_sounds` and
  `w6d9_34_container_respawns_sounds_baseitems_and_drop`, see
  [activators.md](activators.md) and [ext-jg1.md](ext-jg1.md)] The getters, the setter
  and BaseAddItem/BaseRemoveItem with the form written. The case with none written has no
  probe yet.

## 2. Behaviour implemented

- [hypothesis, from the syntax lines] With the argument left out, the function acts on
  the calling reference's base, the running script's own reference when none is written
  before the call. An argument written wins. A reference given as the argument stands
  for its base.
- [design] GetActivatorWaterType reads a placeable water's DNAM water type, and
  SetActivatorWaterType writes it, through the same effective record accessor as an
  activator's WNAM (`nvse::record_value` and the field overrides). So the next query
  reads what the setter wrote. PWAT joins `data::FIELD_SIGS`, so its fields can be read.
- [hypothesis] BaseRemoveItem with no base takes the calling reference's, as
  BaseAddItem's row allows. Its own row lists the base as needed, so the original may do
  nothing there instead.
- Unchanged: what the player drinks ([activators.md](activators.md) §9 and §9.1) still
  reads the record's water, for an activator as for a placeable water. GetCrosshairWater
  still finds only an activator's water (§"Object water under the crosshair").

## 3. A mod that needs it

[observed: Bottle the Water (Nexus mod 83913), the source text (SCTX) of its plugin's
script, read 2026-12-18] It calls GetActivatorWaterType on the reference under the
crosshair with no argument, for activators and for placeable water. With the calling
reference ignored, NVForever answered no water, and the mod never found a source.
