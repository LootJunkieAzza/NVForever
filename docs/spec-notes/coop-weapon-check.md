# Co-op weapon checks

What the host's game does when a casino's guard asks the player to hand over weapons, and what
each guest gets of it. No form numbers are listed here: the checks are found in the load
order's scripts at run time (`fnv_game::coop::weapon_checks_of`), by the call that puts the
player's items of a form type into a container (`RemoveAllTypedItems`).

- A check hands over the items of one or more form types; its calls of one type are
  alternatives (a list picked by the player's Sneak) and calls of different types all apply
  [hypothesis: read from the scripts' calls in the load order; no play check of a multi-type
  gate has been made].
- A whole-gear strip (`player.RemoveAllItems <container>`: the Hidden Valley bunker's, as the
  escort's box or the capture line takes the player's gear, and Dead Money's bunker trap) is no
  weapon check. Its party is only the guests in the host's place that share quest progress with
  the host, counted where the host's player stood before the frame, since the bunker's box takes
  the gear and moves the player to the floor below in one script run [observed: the load
  order's script records; design, owner 2026-12-11: with shared progression a guest is stripped
  with the host]. A guest playing its own story keeps its gear [design].
- Each member gets its own back with the host's: when the strip's container gives the host's
  back (Dead Money's way out), or when the host's player opens the container. Hidden Valley has
  no give-back script: the deal with the Elder enables the footlocker and the player loots it
  [observed: FalloutNV.esm script records]. A player opening a strip container that holds its
  own gets it back there too, so a guest whose host reloaded or never opened it is not stuck
  [design].
- A solo load of a guest's save made after Hidden Valley's strip keeps it (it comes back at the
  footlocker) only when the character shared quest progress in Still in the Dark, its own world
  is past the strip (VMS55 stage 1 or 2 done) and can open the footlocker (it is enabled, or
  stage 10, whose line enables it, is still ahead). Otherwise the load gives the gear back
  [design, owner 2026-12-09: strip kept on a solo load only with shared progression at that
  quest state, so nobody is soft-locked].
- A guest's own weapons are kept in the checkpoint container and given back when the guest
  leaves the place or the host's story gives them back [design].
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
