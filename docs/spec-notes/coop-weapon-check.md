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
- A guest's own weapons are kept in the checkpoint container and given back when the guest
  leaves the place or the host's story gives them back [design].
- A guest that really leaves a host's game (it leaves the lobby, goes to the main menu, quits,
  loads another save, the host ends the lobby or the link is gone) inside Dead Money's checkpoint
  gets its items back with the rest, before its leaving autosave is written: the strip's own
  give-back is the host's story, which a game that is no guest never plays. The add-on's gear the
  host's story handed it (the collar, the jumpsuit) goes first [design].
- Only a real leave does that. A solo load of a guest's save made inside the Sierra Madre keeps
  the strip and the collar: the items come back at the way out, as in the base game. The run a
  load starts while its carried join is not answered yet, and a run whose join failed, are no
  leave either; a run that was never in a host's game gets back only its casino weapons [design,
  owner 2026-12-09].
- Single player is unchanged: this runs only with the co-op effects set (the host in a session).
