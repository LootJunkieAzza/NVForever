# How does a melee actor attack while it swims in deep water?

Priority: P3
Needs: a save in Vault 34 near its flooded halls (or any deep water with a melee enemy close by, such as the feral ghouls there); a person at the keyboard; video, so the blows can be timed; the console.
Spec: #7535; the rule lives in `crates/fnv-combat/src/swim_melee.rs` (module notes) until a spec note takes it.

What NVForever does [design, #7535]: an NPC whose character swims (feet off the bed, deeper
than wading) makes no power attack, a creature's lunge on the run included, and waits 2.5
times as long between ordinary melee blows (3 s at the base pace instead of 1.2 s); once it
wades or stands again it fights as on land. Creatures flagged No Combat in Water do not
attack at all while swimming [documented: GECK wiki Animation Tab]. Before this, a Vault 34
ghoul that swam on its standing clips landed a blow a second and a forward power attack on a
swimming player [observed: player report R-VK2Q8SCS, 0.9.2].

In the original:

1. In Vault 34, let a feral ghoul (for example `v34Ghoul01`, 0x0013851A) see you, then swim
   into water deep enough that you swim, not wade. Stay there and let it follow you in.
   Does it come into the deep water at all, or stop at the edge?
2. If it follows: does it attack while it swims? Time ten blows from the video: the seconds
   between them, and whether any is a power attack (the lunging forward swing, a bigger
   stagger). Note the damage per blow against your health bar.
3. Which clips does it play while it swims: standing clips moving through the water, or a
   swimming motion? Does its attack clip play, or does the blow land without a swing?
4. Wade back to shallow water where it stands. Does its rate of attacks change?
5. If you can, repeat with a melee human (a fiend with a machete or a Powder Ganger with a
   lead pipe, `player.placeatme` in deep water nearby) and report the same.

Report: whether swimming melee actors attack, the time between blows while swimming and
wading, whether any power attack happens while swimming, and which clips play.
