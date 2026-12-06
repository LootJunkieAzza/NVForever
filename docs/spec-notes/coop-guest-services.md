# Spec note: services a co-op guest may use

Tags as in `nif.md`: `[documented]` cites a page or file, `[observed]` says what was
looked at, `[hypothesis]` is a reading that nothing has confirmed yet, `[design]` is
NVForever's own rule. Implementation: `crates/fnv-game/src/coop.rs`
(`Game::guest_lines`), `crates/fnv-game/src/coop_services.rs` (the doctors), tests
`crates/fnv-game/tests/coop_guest_services.rs` and `coop_guest_doctor_data.rs`.

Rule [design]: in default co-op a guest may talk to vendors and to generic service NPCs
(casino chip dealers, doctors, repairmen and the like) and uses their services in its
own game, with no quest dialogue; each service has to work for the guest all the way
through. Party mode lifts the quest restriction and is a separate change.

## 1. How the original marks a service

- **A service is a dialogue line, not an NPC flag.** What reaches the player is a line
  whose result script opens the menu or does the work. The vendor service flags of an
  actor's AI data (Repair, Recharge, Training and the categories it sells,
  `docs/spec-notes/vendor-services.md`) describe what a vendor stocks; they do not by
  themselves put a choice in a conversation [observed: FalloutNV.esm, a repairman's repair
  line is an ordinary line of its dialogue topic whose result script opens the repair
  services menu. 2026-12-06, FalloutNV.esm alone, probe: the data test
  `a_guest_talking_to_a_masters_doctor_is_offered_only_services_and_goodbye`
  (`crates/fnv-game/tests/coop_guest_doctor_data.rs`) prints "10 repair lines, 1 crafting
  lines, 68 service lines, 548 guest lines"].
- **Repair** [documented: GECK wiki ShowRepairMenu; `schemas/script/functions.json`,
  opcode 0x117A, "script_calls": 15]: the calling actor's Repair skill is used, and the
  caps paid go to that actor. Implemented by `functions::misc::show_repair_menu`,
  `crate::repair`.
- **Crafting at a vendor** [documented: GECK wiki ShowRecipeMenu;
  `schemas/script/functions.json`, opcode 0x1250]: opens the recipe menu of a category.
- **Barter, Caravan** [documented: GECK wiki ShowBarterMenu, ShowCaravanMenu]: already a
  guest's before this note. **Chip exchange**: a line that both removes and adds items,
  one of them a casino chip [observed: FalloutNV.esm casino cashiers].
- **Doctors** [observed: FalloutNV.esm; the same facts as the header of
  `coop_services.rs`]: a doctor's rad removal line sets a stage of a doctor quest and takes
  the caps; its result at that stage restores the player's radiation. A heal or addiction
  cure line sets the doctor's own Variable01 (1 heal, 2 cure) and takes the caps, and the
  doctor's object script then holds the player's controls, fades the screen and, after a
  few seconds, sets the quest's stage that heals or cures. The doctor quests have no
  objectives and their stages only see to the player.

## 2. What a guest is offered [design]

`Game::guest_lines` is the set of dialogue lines a guest may choose:

1. lines whose begin or end script opens the barter, Caravan, repair or recipe menu, or
   exchanges chips;
2. the doctor service lines (`Services::lines`: lines whose scripts only set a stage of a
   doctor quest, set the speaker's actor value, take the payment, said by a doctor);
3. until nothing more is added, lines whose choices (TCLT) offer a topic holding such a
   line, or whose topic links ("add topics", NAME) add one. The second matters for shops:
   a keeper's "what do you sell" line reaches the barter line only by adding a topic that
   adds the barter topic, with no choice between them [observed: FalloutNV.esm, the Novac
   gift shop's keeper: the top-level "what do you sell" line adds a "guns" topic, whose line
   adds the topic whose begin script opens the barter; the data test asserts the three
   lines are guest lines]. Before, such a keeper offered a guest only Goodbye, so the guest
   was given no Talk prompt at all.

Everything else a speaker has is the host's: a guest's choices are cut to this set plus
Goodbye (`Game::guest_choices`). Lines that call `ResetHealth` by themselves are not in
the set: a quest's reward heal is the story's.

## 3. Who it acts on [design]

The guest's game runs the chosen line's scripts itself (`Game::run_info_result`), where
the player is the guest's character: caps leave the guest's inventory, rads and health
change on the guest, and the repair menu lists and mends the guest's own items and takes
the guest's caps. The doctor's object script that a guest's line sets going runs in the
guest's game for a while (`Game::guest_own_refs`); the host's doctor is never told and
the host's player is never touched. The doctor is a placed actor, whose scripts the
guest's game otherwise leaves to the host's world (`Game::host_runs_script_of`); a doctor
a guest's line has set going is the exception, so its procedure runs (it runs once the
conversation is over, as the game is held while it goes on). What these scripts change of the guest's items and
spells is the guest's own, not the host's story (`Game::guest_service`).

## 4. Not covered here

- Services that change the player's face or name (barber, plastic surgeon, name menu)
  [hypothesis: they act on the guest's own character the same way, but the new
  appearance is not yet shared with the other players, so they stay the host's].
- Quest dialogue with service NPCs (a doctor's own story lines): Party mode.
