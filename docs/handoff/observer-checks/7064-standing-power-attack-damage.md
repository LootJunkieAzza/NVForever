# Does a standing power attack deal more damage than a directional one?

Priority: P1
Needs: any save with a melee weapon and an unarmed hand free; a person at the keyboard; the
console; a target that does not move or fight back (a placed creature or NPC made
unconscious or set to not fight, or a TargetDummy-like static actor; see below).
Spec: #7064; [combat-rules.md](../../spec-notes/combat-rules.md) §10.1 (power attacks).

What NVForever does now: base damage × `fDamagePowerAttackBonus` (2.0 in FalloutNV.esm) for
a power attack in every direction, for the player and NPCs, melee and unarmed. The GECK
wiki lists the directional settings `fDamagePowerAttackStandBonus` (3.0),
`fDamagePowerAttackForwardBonus`, `…BackBonus` and `…SideBonus` (2.0 each) as unused
[documented: GECK wiki Unused Game Settings]; that the one remaining setting covers every
direction is [hypothesis]. Before #7064 a standing power attack did 3.0× and the others
2.0×, so the answer decides whether a standing power attack loses a third of its damage.

In the original:

1. Pick a fixed weapon with no random damage parts: a Lead Pipe or a Knife, perks that
   change melee damage removed (`player.removeperk`), no chems, full condition
   (`player.setweaponhealthperc 100` or a fresh one from `player.additem`).
2. Spawn a target with plenty of health that will not fight back, e.g.
   `player.placeatme <a Brahmin base id> 1`, then on it `setav aggression 0` and
   `setav confidence 0` (or `setunconscious 1` if hits still register on an unconscious
   actor; write down which you used).
3. Write down its health (`getav health`) before and after each hit, from the console with
   the target selected. Do each hit three times, waiting for the target to settle between
   hits:
   - a normal swing standing still (no direction key held);
   - a standing power attack (attack button held, no direction key);
   - a forward power attack (forward held), a backward one, a sideways one (left or right).
4. Hit unseen by nobody's sneak bonus (stand in plain view) and mark any critical hit (the
   HUD's message or the sound), then do one more of that kind.
5. Optional: set `fDamagePowerAttackStandBonus` to 10 (`setgs fDamagePowerAttackStandBonus 10`)
   and do one standing power attack. If the damage jumps, the setting is read after all.

Report per hit kind: the health lost each time, which lets the ratio power ÷ normal be read
for standing and for each direction.
