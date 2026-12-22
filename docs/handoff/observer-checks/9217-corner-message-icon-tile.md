# Does a script's change to the corner message's icon tile stay while that message shows?

Priority: P3
Needs: any save; unattended; JIP LN NVSE and ShowOff xNVSE installed (xNVSE 6.4.9);
ideally the Pop-Up Message Icons mod's files, to see how it picks its icons.
Spec: #9217, docs/spec-notes/hud.md §14.11 ("Messages"), docs/spec-notes/ext-showoff.md
(SetShowOffOnCornerMessageEventHandler).

NVForever writes `HUDMainMenu/Messages/*:2`'s `filename` when a corner message comes on and
leaves it alone while that message shows, so a script's SetUIString on it holds until the
next message; it sends every corner message the engine shows (critical hits, challenges,
items added, "is unconscious") to the corner-message handlers, on the frame after it is
queued [hypothesis; #9217, #9041].

In the original:

1. Register `SetShowOffOnCornerMessageEventHandler 1` with a handler that prints its
   arguments and the frame number, and in the same handler
   `SetUIString "HUDMainMenu/Messages/*:2/filename" "interface\icons\message icons\glow_message_vaultboy_happy.dds"`.
2. Score a critical hit, complete a challenge, pick up an item, `MessageEx "probe"`.
3. Report, for each: whether the handler ran and in which frame relative to the message;
   the arguments; whether the drawn icon is the handler's for the whole message or goes
   back to the message's own (and after how many frames); what `*:2/filename` reads one
   frame and one second after the handler set it.
4. If the mod's files are at hand: which functions it calls and on which event, so the
   engine can be checked against the way it actually works.
