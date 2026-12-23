# Explicitly cleared cloned form lists as JIP actor wildcards

- [documented] JIP's actor-or-list filter accepts a form list, and an empty list
  means any actor for SetOnPlayGroupEventHandler and SetOnAnimActionEventHandler.
  Sources: public API catalogue `schemas/script/functions.json` and
  [JIP event notes](jip-events.md), section 1; public pages
  <https://geckwiki.com/index.php?title=SetOnPlayGroupEventHandler> and
  <https://geckwiki.com/index.php?title=SetOnAnimActionEventHandler>.
- [documented: repository source f30fb730] TempCloneForm records an alias/original
  relation. ListClear materializes an empty session list keyed by the alias.
  The current JIP wildcard gate checks only the alias's authored signature, so it
  cannot recognize that explicitly cleared cloned FLST as a list. The ordinary
  membership comparison then has no members and the handler silently matches no
  actor. This is a source-proven mismatch; no native execution is claimed.
- [design] Resolve the declared alias chain for the wildcard's type check, without
  changing callback registration, order, argument delivery, removal or membership
  matching. Honor the actual materialized list state, not the original's members,
  when ListClear/ListAddForm has supplied one. Wrong record types and unresolved
  alias origins must not become empty-list wildcards.
- [design] An unmaterialized clone must not become a universal filter merely
  because the current ordinary list reader does not inherit its original's
  contents. Full copied-list membership and the timing of original/clone edits
  are separate work. This candidate must preserve the nonempty-original negative
  boundary instead of claiming that feature is implemented.
- [design] A local, allocation-free alias walk is bounded by the actual clone-map
  size plus the terminal lookup. It refuses an unresolved or cyclic graph rather
  than introducing an unbounded walk in event dispatch. It adds no arbitrary
  clone-depth threshold and does not rewrite the global unclone API. Public
  TempCloneForm's ordinary acyclic chains keep their full type-resolution path;
  this is not a claim of an observed cyclic mod graph.

## Owned controls and limits

Authored controls register actual source-compiled AnimAction handlers, fire the
same actor/action event through Game::jip_event, and observe their callbacks beside
a valid neighboring registration. They compare ordinary empty, cloned-cleared
empty, a longer alias chain, materialized nonempty clone and wrong-type filters.
An untouched clone of a nonempty original must not become universal. Fixtures
contain no installed mod scripts or game assets.

[design] Registration must return success through its real source API. A different
literal action must not run either handler, and callback counts must distinguish
the selected registration from its valid neighbor. Tests do not expose private
registration fields just to inspect them.

This does not identify an unknown-lambda callback, implement copied-list
membership, repair cloned combat-style assignment, change saves, or establish
complete mod/native compatibility. Fixture presence alone is not a passing result.

[observed: private CPU qualification with pinned Rust/Cargo 1.99, iter profile,
one build job and test thread, locked/offline] Exact f30 original/candidate
`jip_events.rs` and the identical final six source fixtures/support were used with
real Game in a private test host within validation checkout 54830c0d09c912201de0687f37dc2a236b087fd1.
Original production passed four tests and failed two at assertions; candidate
passed all six, with none ignored or filtered. The failed tests stopped at their
first failing assertions, so later inner assertions are not claimed executed.
Strict lint of the private fixture target passed. This was neither the canonical
test target nor a pristine whole-f30 workspace run. Production-library lint,
broader suites, automatic event production and native/game/GPU acceptance were
not qualified. The separate zero-animation-code change was absent in both phases.
An earlier invalid PlayGroup/private-field fixture was corrected before any
build and remains separately retained as unexecuted preparation evidence.

[design] The fixture uses AnimAction's literal integer action filter to keep
PlayGroup keyword interpretation outside this repair. It does not exercise an
automatic animation producer; manually dispatching a real Game event does not
establish that playing an animation will produce that event in the client.

## A cloned list to the functions that take an item or a form list (#9343)

- [documented: GECK wiki AddItem and RemoveItem notes, as `functions/items.rs` cites
  them] A form list given as the item applies the count to each item in it; the same
  item reader serves GetItemCount and GetEquipped. ListGetCount, ListToArray and
  AddFormToFormList take a form list, and the extender functions below take an item or
  a list, by their parameter names in `schemas/script/functions.json` (`formOrList`,
  `itemOrFormlist`, `objectRefOrList`, `baseFormOrList`, `messageOrList`,
  `terminalOrList`, `item/list`, `activator/list`).
- [observed in this code] A clone's GetType already reads 85 (a form list): the script
  host's `form_sig` follows `unclone`, as do the event filters' list matching
  (`list_members`) and the wildcard above. The functions below asked the record table
  for the form's type instead. A clone made at run time has no record there, so they
  took the clone for one item: GetItemCount of a cleared and refilled clone read 0,
  ListGetCount read 0, and ForEach over it stopped the script ("neither a form list nor
  a container").
- [hypothesis, fit to a mod] The original counts, gives, takes and walks a clone's own
  entries in these functions. Stimpak Hotcontrol 2.0 (Nexus mod 79120) clones a form
  list, clears it, adds the stimpaks its INI names with ListAddForm, and asks the
  player's GetItemCount of the clone before its hotkey uses one. The published mod works
  in the original, and it has no other way to find a stimpak. No probe has checked it in
  the original yet.
- [design] One check, `functions::refs::is_form_list`: an FLST record, or a
  TempCloneForm copy of one through `unclone`. Every function that takes an item or a
  form list asks it, and reads the clone's entries with `list_members`:
  - GetItemCount, AddItem, RemoveItem and GetEquipped (`functions/items.rs`);
  - ListGetCount, GetNumItems and ForEach (the script host's `members`);
  - AddFormToFormList, ListToArray, SetMessageDisabled, AssignKeyword and
    RemoveKeyword, ToggleItemUnique, GetEquippedItemRefForItem,
    ShowBarterMenuBlacklist and ShowBarterMenuWhitelist, GetHasContact and
    GetHasContactBase, MarkActivatorAshPile and SetTerminalUIModel.
- Left as it is: a weapon's ammo list (`nvse_items.rs`). It comes from the record's
  NAM0, which no script function writes, so it is never a clone. A clone nothing has
  cleared or filled still has no entries here (copied-list membership, above, is
  separate work).
