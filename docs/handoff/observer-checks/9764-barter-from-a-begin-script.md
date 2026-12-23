# When does the barter menu open from a line's begin script?

Priority: P3
Needs: a save in Novac by day, a person at the keyboard with sound
Spec: #9764, [barter-menu.md](../../spec-notes/barter-menu.md)

Cliff Briscoe's line INFO 0x0008D08B (topic `CliffBriscoeOpenStore`, in his shop) calls
`ShowBarterMenu` in its begin result; most vendors' lines call it in the end result. Ours says the line first and then opens the menu [design].

In the original, choose that topic and report:

1. whether the menu opens at once or after the line;
2. if at once, whether the line is heard under the menu, after it closes, or not at all;
3. whether his topics come straight back when the menu is closed.
