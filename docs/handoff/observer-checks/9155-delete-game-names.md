# Which names do xNVSE's DeleteGame and DeleteGameName pass, and when?

Priority: P4
Needs: a person at the keyboard with xNVSE and a small test plugin; no particular save
Spec: #9155, [ext-events.md](../../spec-notes/ext-events.md) §2.2

The extender's event list says DeleteGame passes the deleted save's "full file name" and
its length, DeleteGameName its "relative file name" and its length [documented: NVSE
Event Handling]. It does not say whether the full name is an absolute path, whether the
relative one keeps the `.fos` extension or a `Saves\` prefix, whether the length counts
the terminating character, or whether the handlers run before or after the file is gone.
NVForever passes the absolute path, the name inside the saves folder with its extension,
the length in characters, and fires after the delete [design].

1. A plugin with a quest script that, in `GameMode` once, registers two handlers:
   `SetEventHandler "DeleteGame" (begin function {string_var s, int n} ... end)` and the
   same for `DeleteGameName`, each printing `s`, `n` and `FileExists`-style evidence of
   whether the file still exists (any extender function that checks a path), with
   `PrintC` to the console.
2. Make a manual save named `Delete Me`, then delete it from the load menu.
3. Open the console and read the four printed lines.

Report:
- the exact strings DeleteGame and DeleteGameName passed, and the two numbers;
- which of the two ran first;
- whether the file still existed when the handlers ran.

This settles the [design] choices in ext-events.md §2.2 (the DeleteGame paragraph).
