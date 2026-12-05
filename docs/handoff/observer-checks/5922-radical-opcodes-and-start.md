# Which commands do the unnamed kNVSE and xNVSE opcodes radical! calls register, and when does RadicalInit run?

Priority: P3

Needs: the original game with xNVSE 6.4.9, kNVSE 37 and radical! 2.2 (Nexus 99854:
`Radical.esp`, `Radical.bsa`, `NVSE\Plugins\Radical.dll`, `Radical.ini`) installed;
unattended; `nvse.log`; any save (`nvfstrip`).

Spec: #5922; the answer goes into `schemas/script/command_opcodes.json` (its `source`
line) and the module comment of `crates/fnv-game/src/radical.rs`.

radical!'s 82 compiled scripts (no source text) call opcodes that no `nvse.log` read so
far names [observed: the owner's install logs kNVSE only to 0x3928, and xNVSE logs no
core commands]:

- kNVSE: 0x392B (17 calls), 0x3930 (10), 0x3932 (79), 0x3933 (25), 0x3934 (165), 0x3936
  (21), 0x3937 (6), 0x393B (23), 0x3949 (7), 0x394E. Mostly in the clip and pose scripts
  (`RadicalCoastState`, `RadicalRestPose`, `RadicalOllie`, `RadicalAirEntryLoop`).
- xNVSE: 0x1605 (12 calls), 0x1606 (11).
- 0x7F00-0x7F0F (about 70 calls, e.g. 0x7F07 23, 0x7F04 18, 0x7F0B 10), past every range
  the table knows; whoever registers them, `nvse.log`'s RegisterCommand lines should
  name them.

NVForever now [observed in the code]: the scripts run from their bytes (route 1,
extender-compat.md §5.2), but these opcodes have no name, so each of their calls is
skipped and gives 0.

NVForever also calls `RadicalInit` (while `Radical.esp` is loaded) after a new game
starts and after each load, and reports `GetPluginVersion "Radical"` at 9999 [hypothesis: `RadicalInit` registers its loop
with SetGameMainLoopCallback flag 8, "removed on load", so something must start it again
after every load; it returns under version 20].

In the original:

1. Run `GetCommandOpcode` on candidate names (kNVSE's and xNVSE's pages list the commands
   added after kNVSE 37 and xNVSE 6.4.9's GetBit), or dump the command table by opcode
   with the capture plugin, for 0x1605, 0x1606, 0x392B-0x393B, 0x3949, 0x394E and 0x7F00-0x7F0F.
   Report each
   opcode's name, alias and plugin, and the plugin versions.
2. `GetPluginVersion "Radical"`: report the number, and the `nvse.log` line for
   radical! (registered name, version, any RegisterCommand lines). Only the log: the DLL
   itself is not read.
3. With `RadicalInit`'s first statement watched (a JIP `SetOnScriptEvent`-style probe, or
   `*_SkateTestCoastPhaseValid` read by `AuxVarGetFlt` on the player each frame), report
   whether it runs at the main menu, after a new game, after each load, or only when the
   toggle key (G) is pressed.

## Answer, part 1 (2026-12-05): the kNVSE and xNVSE names

Run in the original without radical! installed (xNVSE 6.4.9, kNVSE 37 by `nvse.log`'s
plugin load lines), on `nvfstrip`, by the capture runner with the console line
`DumpDocs 0 5632` ("Docs are dumped to nvse.log" [documented: GECK wiki, DumpDocs]).

- kNVSE [observed: `nvse.log` `RegTypedCommand` lines, which the table's earlier additions
  did not read]: 0x392B GetAnimationAttributes (GetAnimAttrs), 0x3930 SetAnimCurrentTime,
  0x3932 IsAnimSequencePlaying, 0x3933 ActivateAnim, 0x3934 DeactivateAnim, 0x3935
  CrossFadeAnims, 0x3936 BlendToAnimFromPose, 0x3937 BlendToAnim, 0x3938 SetAnimWeight,
  0x3939 SetGlobalAnimTime, 0x393A GetGlobalAnimTime, 0x393B GetAnimCurrentTime, 0x3949
  SetAnimAdditive, 0x394E GetActiveAnims. The table also gains the other kNVSE names of
  0x3929-0x3944 it lacked.
- xNVSE [observed: the DumpDocs listing; xNVSE writes no log line for its core
  commands]: 0x1605 GetActorFIKstatus (alias GetFIK), no parameters, a condition function,
  needs a calling reference, "Get an actor Foot IK status"; 0x1606 SetActorFIKstatus
  (alias SetFIK), one int, needs a calling reference, "Set an actor Foot IK status".
  The function catalogue had neither; it gains entries for both with no wiki page.
- 0x7F00-0x7F0F: nothing in this install registers them (the listing has no entry
  there). Naming them needs radical! installed in the original (the Needs line); still
  open, with questions 2 and 3.
