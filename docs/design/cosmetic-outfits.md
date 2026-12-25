# Cosmetic outfits

NVForever's own feature, not in the original [design, #9876]. Code:
`engine/nvf-play/src/pipboy/cosmetic.rs` (the switch, the choice, the key, the save),
`engine/nvforever/src/player_body.rs` `equipped` (the drawn body), `engine/nvf-coop/src/outfit.rs`
and `engine/nvforever/src/coop.rs` `send_outfit` (co-op). Tests: the unit tests of those
modules, the smoke scenarios `cosmetic-outfit`, `cosmetic-outfit-key`,
`cosmetic-outfit-save-write`, `cosmetic-outfit-save-load` and `cosmetic-outfit-coop`.

## What and why

A player in character wants to look the part without giving up armour. With the switch on, a
carried piece of apparel can be shown in place of what is worn. What is worn stays worn.

## The rule [design]

- **Choosing**: on the ITEMS page, the key (C at first) on the selected (or pointed at) piece
  of apparel shows it; the key on a shown piece stops showing it. Shown pieces read "[Look]"
  after their name. One piece to a body slot: a new choice takes the place of those it shares
  a slot with.
- **Drawing**: a shown piece is drawn in place of the worn pieces it shares a slot with, in
  both views. Other worn pieces are drawn as before, so a hat shows over real armour and an
  outfit under a real helmet.
- The Pip-Boy and its glove (non-playable items) are always drawn.
- A shown piece that would take off a worn suit covering the body without covering the body
  itself (a hat over a suit with its own helmet) is not drawn, or the body would be bare.
- **Carried only**: a piece no longer carried is not drawn; carried again, it is.
- **Everything else follows what is worn**: protection, weight, wear, effects, footsteps and
  faction disguise.
- A choice is the player's own, kept in the save (`cosmetic_outfit`, FormIDs moved with the
  load order). A save without the part has none.

## Co-op [design]

A player's state lists what it wears, and the host reads its disguises from that
(`fnv_game::coop_standing`), so the outfit goes on a lane of its own: feature `9876` revision
`1`, optional. The body is the player (`u8`), a wrapping sequence number (`u16`), a count
(`u8`, at most `MAX_WORN`) and that many ARMO FormIDs (`u32`), all little-endian. It lists the
whole drawn outfit; an empty one means "as worn".

It is sent when it changes, at most four times a second, and again every two seconds, so a
lost packet or a late guest is made good. The host takes only a guest's own outfit, drops
forms its game cannot wear, and passes it to the other guests. A peer without the lane draws
the worn armour.

## The switch

`cosmetic-outfits`, Gameplay › Rules, off by default. Off, nothing is drawn, sent or marked
and its key does nothing; the choice is kept. NVF Features may suit it better: that is the
owner's call.

`cosmetic-outfit-key`, below it, is the key: C at first, or another letter the ITEMS page has
no use for and no controller button presses there. A letter bound to a control that acts with
the Pip-Boy open (push to talk, chat, the Pip-Boy's own) cannot be chosen.

## Not done

- Hiding a worn piece with nothing in its place.
- A controller button.
