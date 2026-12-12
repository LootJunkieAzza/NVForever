# What are the original's defaults for dialogue and general subtitles, and does a forced subtitle show with them off?

Priority: P3
Needs: a fresh install's FalloutPrefs.ini (or the launcher's Default button), unattended;
for the second part a save near an actor a script makes speak with Say's ForceSubtitles,
screenshots.
Spec: #7519; `engine/nvf-play/src/voice.rs` (module notes, the two subtitle switches) and
docs/settings-reference.md (`dialogue-subtitles`, `general-subtitles`).

NVForever now: Talk subtitles (`dialogue-subtitles`) on and Overheard subtitles
(`general-subtitles`) off by default [observed: the owner's INI holds bDialogueSubtitles on
and bGeneralSubtitles off, docs/handoff/observer-checks.md item 22; hypothesis: that these
are the original's defaults, not the owner's choice]. A line a script forces (Say's
ForceSubtitles, AlwaysShowActorSubtitles) is drawn with Overheard subtitles off
[hypothesis: what the flags' names say].

Steps in the original:

1. Report `bDialogueSubtitles` and `bGeneralSubtitles` under [Interface] in the
   FalloutPrefs.ini the launcher writes on a fresh install (or after its Default button).
2. With general subtitles off in the game's settings, run a script that calls
   `Say <topic> 1` on an actor in view; report whether the subtitle shows. The same with
   `AlwaysShowActorSubtitles 1` on the actor and a plain `Say`.
