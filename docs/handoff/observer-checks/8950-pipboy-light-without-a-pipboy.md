# Does the Pip-Boy light switch on while the player wears no Pip-Boy?

Priority: P3
Needs: a new game (Doc Mitchell's house), a save from later in the game, a person at the
keyboard, the console; a screenshot of each answer that lights something.
Spec: #8950; the module notes of `engine/nvf-play/src/flashlight.rs`.

What NVForever does now (`nvf_play::flashlight::may_switch`):

- The light switches on only while the player wears an item in the Pip-Boy's body slot
  (`nvf_play::pipboy::wears_pipboy`), by the Menu Mode hold, the Toggle Light key or a
  script's `TogglePipBoyLight 1`; switching it off is always allowed [hypothesis: the light
  is the Pip-Boy's own `PipboyLightEffect` shape, so with none worn there is no light].
- With no Pip-Boy worn, a long hold of Menu Mode switches nothing and opens the inventory
  when let go, which the Pip-Boy control lock holds at a new game [design].
- The scripts' `DisablePlayerControls` Pip-Boy flag does not hold the light [design: the
  GECK wiki's DisablePlayerControls says the flag stops the Pip-Boy interface, and says
  nothing of the light].

In the original:

1. Start a new game. In Doc Mitchell's house, before he hands over the Pip-Boy, hold the
   Pip-Boy key for two seconds. Does the light come on?
2. Right after VCG01 gives the Pip-Boy, while the Pip-Boy controls may still be locked (if
   there is such a moment), hold the key again. Does the light come on?
3. On a later save with the light off, run `player.UnequipItem 00015038`, then hold the key.
   Does the light come on? Then `TogglePipBoyLight 1` from the console: does it light?
4. Equip the Pip-Boy, switch the light on, then run `player.UnequipItem 00015038`. Does the
   light stay on, and can the key switch it off?

Report yes or no for each.
