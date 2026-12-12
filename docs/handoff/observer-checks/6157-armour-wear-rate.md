# How much condition does the player's armour lose to a hit, and from which damage?

Priority: P1
Needs: any save outside a fight, with the player wearing body armour and a helmet; a
person at the keyboard; the console. No add-on (JIP LN must not set
SetDamageToArmorMaxPercent: check `GetDamageToArmorMaxPercent` reads 1 if JIP is loaded).
Spec: #6157; `docs/spec-notes/combat-rules.md` §17 (Armour wear).

What NVForever does (`fnv_combat::condition::armor_wear`):

- A hit that deals damage takes `fDamageToArmorPercentage` (0.35 in FalloutNV.esm
  [observed: `fnvtool esm decode`]) of its damage **before armour** (with the critical
  bonus and ammunition effects, without the body part multiplier) off the armour it lands
  on, as health points; the player's armour only [hypothesis: the setting's role, from its
  name]. What the armour's DT and DR stopped plays no part. A 30-damage hit takes 10.5
  points; a settler's outfit (health 100) is gone after about ten of them. Players report
  armour worn to nothing in one fight (#6157).
- Each piece loses at most JIP's SetDamageToArmorMaxPercent share of its base health to
  one hit, 1 (no cap) until a script sets it [documented: GECK wiki
  SetDamageToArmorMaxPercent; observed: jip-records-7.md §5]. Whether the unmodded engine
  has a lower ceiling of its own is the question in step 4.
- Leads to test, none citable as fact [hypothesis: third-party claims, unverified; found
  2026-12-12]: a Nexus mod page (nexusmods.com/newvegas/mods/97255) says the wear is
  computed from the worn armour's DT and DR rather than from the damage alone; a Nexus
  forum thread ("Armor condition damage formula", forums.nexusmods.com topic 7104301)
  gives a piecewise rule found by testing, with less wear when the hit does not pass the
  DT; the Fallout wiki says armour degrades when the attack exceeds its DT.

In the original, with god mode off and the player healed between hits
(`player.restoreav health 1000`):

1. Put on armour that stops little (e.g. a settler's outfit, `player.additem`, equip it)
   and note `player.GetEquippedCurrentHealth 2` (upper body) and `player.GetAV
   DamageThreshold`.
2. Let one NPC with a known weapon (e.g. a 10mm Pistol, `GetWeaponDamage` on the weapon
   form) shoot the player in the torso 10 times (count hits by the Health drop). Read
   `player.GetEquippedCurrentHealth 2` after each hit, or at least before and after, and
   the Health lost to each hit.
3. Repeat 2 with the same NPC and weapon but in armour whose DT stops most of each hit
   (e.g. combat armour or T-45d power armour).
4. One very large hit on the body: health topped up, the armour at full condition, a
   frag mine or `player.PlaceAtMe` of a large explosion beside the player. Read upper
   body and head condition before and after, to see whether one hit can take more than a
   fixed share of base health.
5. A hit on the head only (a helmet and body armour worn, an NPC with a scoped rifle or a
   VATS head shot from a companion): did only the head piece's condition
   (`GetEquippedCurrentHealth 0` or the helmet's slot) drop?
6. Report, for each hit: weapon damage, Health lost, condition before and after, the
   armour's DT and DR. That says whether the loss follows the damage before or after
   armour, what share of it, and whether a default ceiling shows.
