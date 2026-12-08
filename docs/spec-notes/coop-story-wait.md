# Co-op: a guest is offered a teleport to a host waiting on them

The host's talk with a story NPC is held until every other player is near
(`Game::story_gate`). The host's corner already says whom it waits for. This note covers
what a guest sees.

- The host sends the hold in its scene (`SceneView::waiting`): the NPC and the ids of the
  players not near it, measured again each send (`Game::story_wait_live`), so a guest that
  came near drops out at once. `net::VERSION` 203.
- A guest named in it, while playing (no menu, no loading screen), sees a banner in the
  invitation's style: "<HOST> IS WAITING FOR YOU" with "[Hold Y] Teleport to the host" (the
  invitation's accept key, the controller's North button). An invitation on screen goes
  first. It cannot be declined and goes when the wait ends or the guest is near.
- The offer is taken by holding that key for 1 s (`STORY_HOLD_SECONDS`) [design]: on a
  controller North is also Jump by default, and a tap must not move the guest.
- Taking it sets the same summon a host script's move gives (`Repl::summon`), taken by
  `coop::leash`, which puts the guest beside the host in its place.
- `STORY_WAIT_LIVE` = 20 s [design]: a hold the host last asked for longer ago is no
  longer offered (the host walked away); an NPC's greet asks every update, so it lasts as
  long as that, however long the host's own banner for the greet shows (`NPC_WAIT_SHOWN`).
- The prompt text and the key layout are [design]: guests get a prompt when the host waits
  for them in dialogue.
