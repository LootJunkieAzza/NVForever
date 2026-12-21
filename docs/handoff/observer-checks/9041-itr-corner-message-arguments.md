# What does ITR:OnCornerMessage send, and when?

Priority: P3
Needs: any save; unattended; ITR NVSE 2.3.0 installed (xNVSE 6.4.9).
Spec: #9041, docs/spec-notes/ext-itr.md "ITR:OnCornerMessage".

NVForever sends six arguments on the frame after a corner message is queued: the text, a
type of 0, the icon path (`""` for none), a sound path of `""`, the seconds, and a meta
value of 0, with no calling reference [hypothesis; the shape is from ELMO 1.2.0's handler,
observed]. MessageExAlt's messages are not sent [hypothesis].

In the original, register a handler that prints all six arguments
(`Begin Function {string_var text, int type, string_var icon, string_var sound, float seconds, int meta}`)
and the frame number, then:

1. `MessageEx "probe"`; `MessageExAlt 5 "alt probe"`; a `ShowMessage` of a message record
   with an icon and a display time; pick up an item; complete a quest objective.
2. Report, for each, whether the handler ran, in which frame relative to the call, and the
   six values (in particular what `type` and `meta` hold, whether an empty icon or sound
   is `""` or something else, and whether a sound is ever passed).
3. Whether a duplicate `MessageEx "probe"` run twice in a row is sent twice.

## Answer in part, 2026-12-20 (capture job o48a_itr_corner_and_version_9040_9041) [observed]

Fallout: New Vegas 1.4.0.525, xNVSE 6.4.9, JIP LN 57.30, the 10 official masters, the owner's ITR NVSE DLL (it registers `itr-nvse` 20203, check 9040), save nvftest.
A handler `SetEventHandler "ITR:OnCornerMessage" (Begin Function {} …)` that counts its
calls, then each call below from the console, with the count read in the same frame, 1, 2
and 62 frames later:

| Call | Count after it | When |
|---|---|---|
| `MessageEx "probe"` | +1 | already in the same frame |
| `MessageExAlt 5 "alt probe"` | +1 | same frame |
| `MessageEx "dup probe"` | +1 | same frame |
| the same again | +1 | same frame |
| `player.AddItem f 7` | +1 | same frame |
| `SetStage VMS22 90` (Quest completed) | +1 | same frame |

- ITR sends OnCornerMessage **in the frame the message is queued**, before the call returns
  to the script, not on the next frame as NVForever does.
- **MessageExAlt's message is sent too**: NVForever's "MessageExAlt's messages are not
  sent" differs.
- A duplicate `MessageEx` run twice in a row is sent twice. AddItem's notice and the quest's
  "completed" notice are sent.
- Not read: the six argument values. Handlers that stored them did not compile in the
  capture's script compiler (a typed parameter list with locals or JIP AuxVar writes of
  them); a person at the console with `PrintToConsole` in the handler reads them.
