# Do the Atomic Wrangler's dealers stay on their dealer markers?

Priority: P3
Needs: any save that can `coc FreesideAtomicWrangler`; unattended runs work. Screenshots help.
Spec: #7147; docs/spec-notes/packages.md §Patrol

NVForever now: a Patrol that goes round (repeatable, or a chain that loops) and reaches a point that is furniture with no patrol idle time (no XPRD) uses the furniture and stays there, its patrol over (`fnv_ai::carry::Ai::arrived`) [hypothesis]. Before #7147 it walked on to the next point and back for ever. The two dealers run repeatable Patrol packages of two points [observed: FalloutNV.esm, `fnvtool esm decode`]:

- roulette, `AtomicWranglerDealer2REF` (0x00161506) on `VWranglerRouletteDealerDealPackage` (0x0017B41C): from NVRouletteDealerMarker01 reference 0x00161507 (FURN 0x0011FC5D, no XPRD) linked to the Roulette Table 0x00119E7E (ACTI);
- blackjack, `AtomicWranglerDealerREF` (0x0011A4EC) on `VWranglerBlackjackDealerDealPackage` (0x00173988): from XMarkerHeading 0x00173987 linked to DealerMarker01 reference 0x00161504 (FURN 0x0011905E, no XPRD).

In the original:

1. `coc FreesideAtomicWrangler` at any hour inside both packages' schedule (any time). Wait 60 s.
2. For each dealer (`prid 161506`, then `prid 11A4EC`): report `getcurrentaipackage`, `getsitting` (or whether the dealer's idle plays on the marker), and `getpos x` / `getpos y` every 10 s for a minute.
3. Report whether either ever walks to the table (0x00119E7E) or to the heading marker (0x00173987), and where each stands relative to its dealer marker (0x00161507, 0x00161504).

If the original keeps the dealers on the markers, write that into packages.md and drop the hypothesis tag; if it does walk them between the points, say how long they stay at each.
