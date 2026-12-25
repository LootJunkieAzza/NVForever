# What makes an actor given StartCombat take 4 s to have its target?

Priority: P2
Needs: the base game, any save; a script or the console for the orders; unattended
Spec: #9952, [combat-ai.md](../../design/combat-ai.md) §10.3, [packages.md](../../spec-notes/packages.md) §4

Ours: the player is the actor's combat target in the call itself, so its allies join as soon
as it detects the player [design]. In the original the target came 0.1 to 0.3 s after
StartCombat in some runs and 4.3 to 4.5 s after it in others; GetCurrentAIProcedure read 17
(DONE, the package finished) before the slow ones and 0 or 10 before the fast ones
[observed: captures p55v_rule_*_9901].

**1. The delay.** One actor, the player in its view about 300 units off and doing nothing, a
fresh load for each run, three runs of each:

| | Its package | It is |
|---|---|---|
| a | a Travel to where it stands, finished (procedure 17) | standing |
| b | the same, finished | seated |
| c | a Travel still on its way (procedure 0) | walking |
| d | a Sandbox (procedure 7, 46 or 48) | standing, then seated |
| e | a Guard (procedure 44) | standing |

Sample every frame if possible, from 1 s before the order to 8 s after it: `GetCombatTarget`,
`IsInCombat`, `GetDetected player`, `GetCurrentAIPackage`, `GetCurrentAIProcedure`,
`GetSitting`, `IsWeaponOut`, `GetIsCurrentPackage` of its package. The settler 0x00104F08 in
the Prospector Saloon was slow in every run but the one with a hit, the ranger 0x0010B323 at Camp Golf fast in
every run.

Report: the seconds from the order to `GetCombatTarget` reading the player, and what else
changes at that sample. Does (a) wait like (b)? If only (b) and the seated (d) do, the wait
is the getting up and not the procedure.

**2. A script package given before the order.** 0x0010747C (Travel, Continue During Combat,
no conditions) by AddScriptPackage, one second later StartCombat, two runs: does it become
the actor's package (`GetIsCurrentPackage`), and does it end the fight within about 0.1 s as
it did when given after the order? Ours: yes to both [hypothesis].
