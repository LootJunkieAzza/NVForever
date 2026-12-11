# How much does Luck change the odds at blackjack, roulette and the slots?

Priority: P3
Needs: the window in front and key taps in the casino menus (as check 7); a save on the
Strip with casino chips (`nvfstrip`); `player.SetAV Luck` between runs; many rounds, so
unattended with a script or a long attended run
Spec: #6600, [casino-luck.md](../../spec-notes/casino-luck.md)

The data says only that Luck has a small effect on how gambling games turn out
[observed: `fnvtool esm decode --edid LuckLoadScreen09`, FalloutNV.esm LSCR 0x0002B39D,
its DESC]; no GMST, casino record field
or script says how. Ours since #6600 [design]: a tilt of (Luck − 5) × 2%: at Luck 10 a
losing roulette spin or slot line is spun again 10% of the time and a card that would bust
the player's blackjack hand is drawn again 10% of the time; at Luck 1 a winning spin or
line is spun again 8% of the time and a card that would bust the dealer is drawn again 8%
of the time (casino-luck.md §3-§6).

In the original, at The Tops (or any casino; note which), with `player.SetAV Luck 1`, then
again with `player.SetAV Luck 10` (and, if time allows, Luck 5), and plenty of chips
(`player.AddItem` the casino's chip; keep the earnings under the max winnings with
`SetCasinoWinnings <casino> 0` between batches so no ban ends the run):

1. **Roulette**: bet 1 on red only, 500 spins or more per Luck. Record the pockets (or
   red/black/green counts).
2. **Slots**: bet 1, 1000 spins or more per Luck. Record each line (or the number of paying
   spins by row of the payout list).
3. **Blackjack**: bet 1, 500 hands or more per Luck, one fixed play (stand on 12 and up
   against a dealer's 2-6, hit under 17 otherwise; never double, split or surrender).
   Record the player's busts, the dealer's busts, the wins, losses and pushes.

Report the counts per game and Luck. Red should win about 47.4% (18 of 38) with no effect,
a paying slot line come about 16.0% of spins with the shipped reels, a dealer bust about
28%; ours expects red 49.9% / 45.4%, slot lines 17.4% / 15.0% at Luck 10 / 1. Also note any
sign of the mechanism: a pocket or reel that seems to change at the last moment, or a
dealer whose busts change with Luck while the player's do not.
