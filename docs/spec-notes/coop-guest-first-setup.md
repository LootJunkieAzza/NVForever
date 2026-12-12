# Co-op: a guest who reaches a place before the host

Co-op is host-authoritative: the host's world runs every script, trigger and AI, the guest's
game replicates it, and each other player is a stand-in actor in the host's world
(`fnv_game::Game::coop_actors`, `nvforever::coop::stand_ins`). This note is about what the
host's world sets up when only a guest has come.

## What already worked [design]

- A guest away from the host adds its cell (an interior; the 5 x 5 cells outdoors) to
  `Game::coop_cells`. `set_loaded` then treats it as newly loaded: levels, outfits, OnReset
  and **OnLoad of every scripted reference in it** run once, as for the host's own arrival
  (`Game::set_coop_cells`, `load_with_coop`). The residents of the cell join the AI
  (`Residents::take_cells`) and their packages are chosen.
- A cell already loaded because a guest is there loads nothing again when the host walks
  in, so its OnLoad blocks do not run twice.

## What did not [design, the bug]

Trigger volumes. `script_trigger::actors` listed the host's player and the NPCs and creatures
placed in the loaded cells. A stand-in is a dynamic reference, in no cell's placed list, so
no guest ever set off a trigger volume in the host's world, whoever else was there. A trigger
that places an ambush, enables a patrol or starts a scene for the player's arrival waited for
the host.

## The rule [design]

Who counts as the player in a trigger volume depends on what its script does, which the
engine reads from the script itself (as for random encounters,
`fnv_game::coop`'s encounter notes):

| Trigger script | Set off by | Why |
| --- | --- | --- |
| Names no quest, calls no story function (stage, objective, quest state), starts no quest, calls nothing on the player, and enables, packages, sets fighting, asks dead of or sets variables on nothing the story's quest scripts, stage results or dialogue results name: a **setup trigger** | Any player's step into a placed volume. The stand-in's step stands for the player (`Begin OnTriggerEnter player` takes it, as does `StartCombat player` from it, `GetDistance`, `GetInCell`) | It only sets the world up. Waiting for the host leaves the place half set up for whoever is there. |
| Anything else (a story trigger) | The host's own player only | The story is the host's: the progress rule of `docs/design/coop-shared-progress.md` and the story gate (`Game::story_gate`) hold the same way. A guest's step moves no quest. |
| A model's trigger (bear trap, tripwire, pressure plate) | Each game's own player | Springing hurts the one who stepped; the guest's own game does it. |

Setup runs once: the players are one side in a setup trigger. Its OnTriggerEnter runs for the
first player in, and its OnTriggerLeave for the last one out (`Game::another_player_in`), so a
host who arrives where a guest already set it off does not run it again, as if the host had
come first and the guest after. A player who leaves and later re-enters runs it again, as a
solo player's re-entry does [hypothesis: the original gives every entry its block].

A trigger's OnLoad/GameMode siblings need no rule: they are not tied to the player and run in
the host's world for the loaded cells.

## Facts about the Bison Steve Hotel [hypothesis: read from FalloutNV.esm records with a throwaway reader, not a committed probe]

- The hotel is the cells BisonSteve01 (ground) and BisonSteve02 (upper), reached from Primm
  by a door of the exterior cell. Quest "My Kind Of Town" (nVPrimmDeputyConv).
- Its Powder Gangers (LvlPowderGangerGunNVBisonSteve01, ..Flamer, ..Sleeping) are placed
  actors with no enable parent and no script gating them: they stand there from the start,
  with patrol and sandbox packages from the base. Their one script (PrimmPowderGangerScript)
  has an OnLoad block that disables a dead actor or kills one when the town was freed. They
  are hostile to the player in both games, so the shots at a guest alone in the hotel are the
  original's behaviour; what a guest-first arrival lacked was every trigger of the cell and
  anything else keyed to a player's step, not the actors.
- The elevator's button script answers a player's own activation (the guest's game runs it) and
  the quest's script reads and sets quest variables and objectives: story, the host's.
