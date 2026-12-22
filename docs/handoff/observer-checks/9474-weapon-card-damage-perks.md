# Does the Pip-Boy weapon card's DAM include Calculate Weapon Damage perks?

Priority: P3
Needs: a save with the Honest Hearts DLC, the 9mm Pistol (`WeapNV9mmPistol`, 0x000E3778)
in the inventory and the console; a person at the keyboard or an unattended capture of
the ITEMS > WEAPONS card
Spec: #9474, `engine/nvf-play/src/pipboy/items.rs` `card_damage`

Grunt (`NVDLC02Grunt`, HonestHearts.esm 0x0100F677) has one entry: Calculate Weapon
Damage times 1.25, on the Weapon tab, while the weapon is in the FormID list
`NVDLC02PerkGruntWeapons` (0x0100F676). The 9mm Pistol and the Service Rifle are in that
list [documented: HonestHearts.esm]. Cowboy works the same way for its own weapons.

Ours: in combat Grunt applies. A 9mm hit on Easy Pete goes from 9.20 to 11.50
[observed 2026-12-21: smoke `perk-grunt-dlc-list`, `combat: perks on … attacker
[NVDLC02Grunt]: weapon damage 9.20 -> 11.50`]. The weapon card's DAM is figured before
perks, armour and criticals (`card_damage`), so it stays the same after Grunt is taken.
A player read that as Grunt doing nothing (#9474).

In the original: open the 9mm Pistol's card in ITEMS > WEAPONS and note DAM (and DPS).
Then `player.addperk 0100F677` (Honest Hearts' index may differ: `help NVDLC02Grunt` or
the perk's form ID with the load-order index), close the console, and open the card
again. Report both figures. Repeat with `player.removeperk` to see whether they go back.
If DAM goes up (about × 1.25), the card counts Calculate Weapon Damage perks and ours
should too; if it stays, ours matches and only the card's note needs saying so.
