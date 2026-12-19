# Co-op guest quest scripts and placed references

The host controls which placed references are enabled. During a guest's periodic
quest scripts and their synchronous stage results, Enable, Disable, EnableAlt and
DisableAlt have no effect on placed references. Console commands and OnActivate
blocks still work, including activations triggered by a quest. Host and solo
scripts are unchanged.

In FalloutNV.esm, Wild Wasteland SCPT 000ED510 (a GameMode block) enables REFR 000ED563
while the player has the trait perk 000ED568 and disables it when the perk goes
[observed: `fnvtool script decompile --unit "FalloutNV.esm|SCPT 0x000ED510"` over
FalloutNV.esm]. When only the guest had the trait, its quest made 000ED563 appear on
the guest, and the host's digest correction put it back about 2.5 seconds later: the
fade-in alone is 2 s [observed: `guest.log` of pair run ww228b, 2026-12-13, on the
build before the guard: "reference 0x000ED563 present" 12:02:29.126, "gone"
12:02:31.650; an earlier note of this file said about 0.6 s, which that log does not
show].

The guard replaces the first version of this fix, which synced enables through the wire.
On that first build, granting the trait to the guest with `addperk` no longer made the
guest's world diverge from the host's [observed: pair runs ww228a (host has the trait)
and ww228b (guest has the trait), build ww228-7a8d2717e, both sides reading the same
enabler, marker, R.O.U.S. and rat state]. The guard itself is covered by the unit tests
in this change [design]; it was not pair-run on its own.
