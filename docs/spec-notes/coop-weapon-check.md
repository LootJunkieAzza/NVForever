# Co-op weapon checks

What the host's game does when a casino's guard asks the player to hand over weapons, and what
each guest gets of it. No form numbers are listed here: the checks are found in the load
order's scripts at run time (`fnv_game::coop::weapon_checks_of`), by the call that puts the
player's items of a form type into a container (`RemoveAllTypedItems`).

- A check hands over the items of one or more form types; its calls of one type are
  alternatives (a list picked by the player's Sneak) and calls of different types all apply
  [hypothesis: read from the scripts' calls in the load order; no play check of a multi-type
  gate has been made].
- Dead Money's bunker trap strips the whole gear with `RemoveAllItems`; that is not a weapon
  check: it makes no party and no hand-over for guests [hypothesis: the same reading of the
  scripts; the strip filter has no test against the data yet].
- A guest's own weapons are kept in the checkpoint container and given back when that guest
  itself is outdoors again, as the original game does for its player; the host leaving does not
  arm a guest still inside. A player that is no guest any more gets everything back [design], except Dead Money's strip and gear when its shared progress claimed the bunker stage (NVDLC01MQ01 stage 5) and not the way out: its own world then stands at that quest state and its own way out gives them back [design, owner 2026-12-09].
- A guest coming into a place with a weapon check on its own hands over at the door on the
  host's verdict: the host hears the guest's place change and decides from where its own player
  is or is travelling to [design].
- A guest that joins, or drops and joins again, is checked by the same rule for the place it
  stands in once it has been taken beside the host; the place of its own save before that is
  not counted [design].
- The host's choice carries to its party: the guests in the place when the host answers the
  guard hand over with it, and so does one that comes in while the greeting plays; one that
  comes in later, the host's player still inside and disarmed, hands over at the door on the
  host's verdict. With the host's player inside and not checked (not asked yet, or it has its
  own back), a guest coming in keeps its own until the host answers [design].
- A guest that really leaves a host's game (it leaves the lobby, goes to the main menu, quits,
  loads another save, the host ends the lobby or the link is gone) inside Dead Money's checkpoint
  gets its items back with the rest, before its leaving autosave is written: the strip's own
  give-back is the host's story, which a game that is no guest never plays. The add-on's gear the
  host's story handed it (the collar, the jumpsuit) goes first [design].
- A solo load of a guest's save made inside the Sierra Madre keeps the strip and the collar
  (the items come back at the way out, as in the base game) only when the character shared quest
  progress there and its own world is at that state: NVDLC01MQ01 stage 5 done, NVDLC01MQ03
  stage 100 not done. Otherwise its own world has no way out to play, so that load gives
  everything back, the add-on's gear off, and nobody is soft-locked [design, owner 2026-12-09: strip kept on a solo load only with shared progression at that quest state, so nobody is soft-locked].
- The run a load starts while its carried join is not answered yet gets nothing back, and the run
  that handed its lobby to it neither; a run whose join failed is treated as a solo load
  [design].
- Single player is unchanged: this runs only with the co-op effects set (the host in a session).
- The wire part (the door verdict, `Effect::DoorCheck` tag 13, and the state bit `more_flag::JOINING`)
  is the required negotiated feature 5189 (the issue #5467 fixes) revision 1 (`engine/nvf-coop/features/casino-weapon-check.wire`),
  so a game without it cannot join a lobby that has it, and the net version is not touched
  (see coop-net-core.md) [design].
