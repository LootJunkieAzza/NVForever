# Riding creatures: scripts that walk an actor and keep the player on it (#9434)

Two mods make creatures rideable by script alone: Um Mounts III (`UmMountsIII.esp`) and
Illyism's rideable creatures ported to New Vegas (`IllyismRideableCreaturesNV.esp`). Neither
calls a function the engine lacks or has as a stub [observed: `fnvtool script stubs` over
FalloutNV.esm and the two plugins]. What their scripts ask of the engine, and what
NVForever does with it, is below. Sources: the two plugins read with `fnvtool esm`,
`fnvtool script decompile` and `fnvtool script run` (headless), the mods' own skeletons
(`fnvtool nif decode`), and a player's play logs of 2026-12-14 and 2026-12-15 (the Windows
build under Proton).

## 1. What the two mods' scripts do [observed: `fnvtool script decompile` and `script run`]

- **Illyism's mounts.** Activating one and choosing to ride restrains it and puts the player
  30 units over its place with SetPos, an axis a call, every frame. While W is held it asks
  `FastForward` of the mount. A and D turn mount and player together (SetAngle); Space ends
  the ride. Its first riding frame put the player at six places in turn (x, then y, then z,
  before the mount's own).
- **Um Mounts III.** Buying a mount places it (PlaceAtMe) at the stable's marker.
  Activating it disables the controls and keeps the player at a bone of the mount with
  SynchronizePosition: the mole rat's `Bip01 Spine1`, the bighorner's `Bip01 Spine2`, the
  giant ant's `Bip01 Tail` (15 units under it), the giant cazador's `Bip01 Tail3`. Each
  skeleton has its bone [observed: `fnvtool nif decode`]. While W is held it asks `Idle`
  and then `Forward` of the mount, every frame. D turns mount and player. The dismount
  first syncs the player to a node the mount does not have, then puts them 105 units
  beside it with SetPos, and gives the controls back.
- **The giant cazador flies.** While it is ridden its script sets its gravity multiplier
  (SetActorGravityMult) to 0.2 while it runs (Shift and W), 1 otherwise; while it runs and
  B (or a pad button) is held, below a height limit, it raises it 2 units a frame with a
  SetPos of its own Z. The other three mounts' scripts do neither.

## 2. A movement group walks its actor

- [hypothesis] The original moves an actor that plays a movement group (`Forward`,
  `Backward`, `Left`, `Right` and their `Fast` runs) by its clip's root motion, restrained
  or not: both mods move their mounts with nothing else, and the original's creatures move
  at their clips' root-motion pace (actors.md §8.10).
- **Built** (`nvforever` `actor_groups.rs`, `fnv_game::anims::ScriptMove`, `fnv_ai`
  `Ai::scripted_walk`, `residents.rs` `PhysMover::walk_by`): such a group, on an actor whose
  locomotion set has that clip with root motion, walks the actor that way from its heading,
  at its stance's walking or running speed (the speeds its AI walks at) times the clip's
  pace against the gait's forward clip, bounded to 0.05 to 8 [design: the bounds], by the
  character controller (it collides and follows the ground), with its AI on or off and
  restrained or not. Its package waits meanwhile. It is drawn by its own locomotion, so a
  backward or sideways walk plays the clip its step calls for. The walk lasts until `Idle`,
  another group or `SkipAnim` is asked, `Reset3DState` runs, or the actor is no longer
  drawn; then its character stops once and its AI goes on. `IsAnimPlaying` answers the
  group meanwhile. Before, the clip played in place in the idle slot.
- [hypothesis] Each `PlayGroup` replaces the one before at once, so of an actor's requests
  taken in one frame only the last counts. Before, Um Mounts III's `Idle` then `Forward`
  made `Forward` wait behind the fading `Idle` every frame, and the clip never played.
- **SetAngle of an actor a group walks turns its walk** [design]: it is not a move by
  script, which sets the actor's AI afresh and takes its character away (a rider's turn
  keys call it every frame). SetPos, and SetAngle of any other actor, are as before.
- **The official masters' scripts walk no actor this way** [observed, 2026-12-22:
  `fnvtool sim playgroup-calls --schema schemas/fnv <Data> FalloutNV.esm DeadMoney.esm
  HonestHearts.esm OldWorldBlues.esm LonesomeRoad.esm GunRunnersArsenal.esm ClassicPack.esm
  MercenaryPack.esm TribalPack.esm CaravanPack.esm`, then the same plugins' SCRI, NAME,
  XLKR, TNAM and CTDA subrecords read for the calls it leaves open]. 791 of their 978
  `PlayGroup` and `IsAnimPlaying` calls play a movement group. Those whose object the tool
  names play it on 217 activators, 3 doors, a talking activator, a container, a piece of
  furniture and one NPC_, Dead Money's casino hologram dealer (`0x0100F40D`, one
  reference). The dealer's script, which a roulette activator carries too, plays `Forward`
  only when something other than the player activates it, and no record of the masters
  does: the three scripts that name that reference set its subtitles or enable and ghost
  it, and nine references have it as their enable parent. Of the 45 units the tool leaves
  open, 4 scripts play the group on themselves (`GetSelf`), and only activators carry
  them; 5 scripts and 15 Dead Money terminals' items play it on a linked reference, or on
  that one's own, which is an activator or a static wherever their carrier is placed; one
  Dead Money dialogue end script plays it on its speaker, a talking activator by its
  condition; and 20 object scripts are carried by no record. So, with the masters alone,
  the walk moves no actor [inference: from the counts above].

## 3. The player's moves in one frame

- [hypothesis] SetPos is applied at once, one axis a call. **Built**
  (`nvf-play` `script_events.rs`): the player travels only to the last place a frame's
  scripts put them. Before, each call was a travel of its own, through places that mix the
  old and the new axes.

## 4. A rider a script keeps on a mount

- [hypothesis] An actor's collision holds up whoever stands on it, and the mods are made
  for that. NVForever's characters do not stand on each other's blocks, so a hold stands in
  for it [design] (`nvf-play` `ride.rs`, the travel branch of `script.rs` `run_scripts`,
  `player.rs` `step`).
- **Onto a mount.** A script's move of the player, in the same place and within 256 units
  of them, onto a living actor's block (from 8 units over the block's bottom to 32 over its
  top, within 16 of its radius) is made exactly and at once, with no travel and no loading
  screen [design: the reach and the margins]. The nearest such actor is taken.
- **Kept at a mount's node.** When the last tick's SynchronizePosition kept the player at a
  living NPC's or creature's node, the game says which actor and where
  (`fnv_game::Game::player_synced_to`). The player's move to that place (within 0.5 units)
  is onto that actor, with no block test and no reach [design]: Um Mounts III's giant
  cazador keeps its rider at its tail, about 60 units behind and 105 up from its root at
  its scale 2 [observed: its skeleton], outside its block once it walks. The game decides
  this in its tick, with the played world (`jip13_tick`): the engine asks after the
  scripts' frame, when the game holds a stand-in world without the references scripts
  made, and each mount Um Mounts III sells is one [observed: NVForever's own source,
  `script::with_world`].
- **Held there.** Until the first physics step after a frame with no such move, the
  player's character is carried by the mount's character at the offset the move gave from
  that character's feet (held where put when the mount has none), and does not fall, play
  the jump loop, get pushed out of the mount's block or move by the controls.
- **Off it.** A move within 1 second of the last one onto a mount, in the same place and
  within 256 units, puts the player at once on the ground under it [design: the window];
  that is both mods' dismount.
- [observed: play log 2026-12-14] Before this, getting on moved the player out of the loaded
  area behind a loading screen and they fell from there; once on, each move forward was
  taken for a dismount and the next frame's move was a travel.

## 5. SynchronizePosition's kept places and an actor's nodes

- **A kept place brings no teammate** [hypothesis: kept places are not a MoveTo]:
  `fnv_game::functions::refs::put_ref_kept` moves the reference as `put_ref` does, without
  `Game::bring_teammates`. Before, each exterior cell a rider crossed brought the player's
  companions beside them.
- **An actor's node counts its place once** [observed: NVForever's own source]. The mirror
  (`nvforever` `nif_mirror.rs` `mirror_game_impl`) told an NPC's or a creature's rig root at
  its entity's own transform, which holds the reference's place, and the script side
  (`fnv_game::nif_blocks::node_place`) added the reference's place again. The root is now
  told in the reference's own frame, as the player's was: its place in the game's space
  comes from its entity and those above it up to the world root (`game_space`). This was
  wrong in every world answer about an actor's nodes: GetNifBlockTranslation,
  GetNifBlockTranslationAlt and GetNifBlockRotationAlt in world space, SynchronizePosition
  and MoveToNode to an actor's node, FireWeaponEx from one, PlaySound3DNode at one, and
  JohnnyGuitar's node distances. In the play log of 2026-12-14 the sync put the player at
  the cazador's place turned by its heading and added to itself, 116 units up.

## 6. A script's step of a walking actor

- [hypothesis] The original's SetPos moves an actor's character and leaves its movement as
  it was: the giant cazador takes off in an upward arc while it runs (a player's report,
  2026-12-15).
- **Built** (`fnv_game` `functions::refs::placed_by_script`, `Game::nudged`; `nvforever`
  `residents.rs` `take_nudged`; `nvf-play` `PhysState::nudge_npc`): a SetPos that moves an
  actor a movement group walks (§2) by 64 units or less (`NUDGE_REACH`) [design: a step,
  not a trip] is kept as how far it moved it, a frame's steps added up, and its character
  moves that far from where it is: its fall starts again from there (vertical speed 0), its
  pace and air state are kept, so its walk goes on, in the air too, and it is drawn on from
  where it was drawn. Steps that add up past the reach before they are taken are a move, as
  one SetPos that far is. A longer SetPos, or one of an actor no group walks, starts its AI
  afresh from there, as before.
- [observed: play log 2026-12-14] Put at the place the SetPos gave, the cazador went back
  each frame and rose straight up in jerks: a group's walk stores the actor's position from
  its character, a frame behind the physics, so each frame's GetPos read a lagging place.

## 7. SetActorGravityMult, and a fall at less than full gravity

- [documented: the function list, `schemas/script/functions.json`, from the GECK wiki page]
  SetActorGravityMult sets the multiplier of an actor's gravity. **Built**
  (`nvf-play` `player.rs` `sync_actor_gravity`): it is a gravity layer on the actor's
  character, the player's too; 1, or none, takes it off; code mods' own gravity layers
  stay. Before, the multiplier was only stored.
- **A fall counts at the gravity it was fallen at** (physics.md §6.12; `nvf-play` `falls.rs`
  `Falls::step_under`): each physics step of a fall adds its drop times the character's
  gravity multiplier. At 1, every character without a multiplier, the count is the height
  alone, as before. A script's step (§6) starts the actor's fall again from there.
  [hypothesis] The original measures a fall by how fast it lands, or as if: the cazador
  glides down at 0.2 and lives in the original (a player's report, 2026-12-15), where here
  it died of a landing counted from the top of its flight, 2,362 units [observed: play log
  2026-12-15]. At full gravity the two measures agree.

## 8. A vendor's stash from another plugin

See barter-menu.md §5.2: Um Mounts III sells its mounts' deeds from a sack in Chet's store
that Chet owns and that no faction, merchant container or script links to him. Such a
container counts when a mod placed it, not the base game or an official add-on.

## 9. Not covered

- A rider's own collision with the world while held is the mount's.
- The cazador's climb is its script's own, 2 units a frame, so it is faster at a higher
  frame rate [hypothesis: as in the original, where the script also runs each frame].
- Neither mod was played on this branch: the play logs above are of the same changes on a
  fork (NVUW-Forever) built on 0.9.2.
