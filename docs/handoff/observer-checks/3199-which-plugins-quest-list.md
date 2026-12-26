# Which plugin's quest list orders a topic that several plugins change?

Priority: P2
Needs: the original with "Fixed ESMs" as its masters (FalloutNV.esm to LonesomeRoad.esm, Lonesome
Road loaded last), unattended; no TTW
Spec: #3199, [dialogue.md](../../spec-notes/dialogue.md) §4 rule 2

Between quests of equal priority the one listed first in the topic's quest list (the DIAL
record's QSTI entries) speaks [observed]. NVForever reads the winning record's list, then
adds the quests only earlier plugins list [hypothesis]. Every pair measured so far comes
out the same in every plugin's list.

"Fixed ESMs" has a pair that does not [observed: records]: in GREETING, FalloutNV.esm and
OldWorldBlues.esm list VDialogueVickyVance before VHDLegionBattle; DeadMoney.esm,
HonestHearts.esm and LonesomeRoad.esm list VHDLegionBattle first.

1. Load those masters and run the VHDLegionBattle and VDialogueVickyVance part of
   job `p65c_greeting_order_more_248` again: each line alone first, then an actor both fit.
2. The same with OldWorldBlues.esm loaded last.
3. If cheap: House at the dam (0x001554D8 of VHDHouseBattle against 0x00125EBD of
   VDialogueMrHouse), which differs in the same way.

Report who speaks in each. VHDLegionBattle in 1 and VDialogueVickyVance in 2: the last
plugin's list counts, as we have it. VDialogueVickyVance in both: the master's list does.
