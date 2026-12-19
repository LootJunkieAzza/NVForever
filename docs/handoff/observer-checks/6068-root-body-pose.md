# Where does the original draw a posed object whose first body hangs on the model's root?

Priority: P3
Needs: no particular save; `coc` to two interiors; screenshots from fixed spots
Spec: #6068, [dead-on-spawn.md](../../spec-notes/dead-on-spawn.md) §5.4

For a placed object whose `XRGD` "Ragdoll Bones" has an entry for a body on the model's
root (the school globe's stand, the hanging office light's ceiling plate), that entry holds
the reference's own world place on most references, and a stale place on a few [observed:
`fnvtool esm decode`, §5.4]. Ours since #6068: the root stays where the reference's
position and rotation put it, the root's entry is not used, and the bodies below the root
take their entries [design]. Two things are not known:

1. **A stale root entry.** The Whetstone 0x001062BB in `GSDocMitchellHouse` (Doc Mitchell's
   house, Goodsprings) has its first entry about 3 units from its reference's position and
   turned about 45° from it about the vertical [observed: its `XRGD` entry 0 against its
   `DATA`, fnvtool esm decode]. Before touching it,
   screenshot it from above and note where it lies and which way its long side points
   (`GetPos X/Y/Z`, `GetAngle Z` on it from the console). Does the drawing match the
   reference's position and angle, or the entry's?
2. **A turned globe.** In `SSHQ01` (the Sunset Sarsaparilla factory floor) the globe
   0x00103B28's second entry turns its ball about 75° about the ball's axis,
   while most globes store the file's own ball (z 0). Screenshot that globe and one of the
   two globes in `GSDocMitchellHouse` (0x00105C95, 0x001241A5, which store z 0) from the
   side, the same distance, and compare where the continents face relative to the stand.
   Does the original turn the ball by the entry?

Record what is seen without reading a rule into it; compare afterwards with NVForever at
the same spots (smoke `posed-clutter-root-body` loads `SSHQ01`).

## Answer for part 1, 2026-12-15 (part 2 is open)

[observed: capture job `o45s_root_pose_doc_6068` (batch o45, #8270), save `nvftest`, `coc
GSDocMitchellHouse`, first person, the eye above the Whetstone looking down (heading 215.4,
pitch 87); `GetPos`/`GetAngle` on 0x001062BB before and after the shots]

- The Whetstone (base `Paperweight` 0x0003409D, `clutter\junk\whetstone.nif`, whose
  long side is the mesh's x, ±18.9 against ±5.9) reads `GetPos` (949.33, 1971.32, 7402.27)
  and `GetAngle Z` 200.00, its `DATA` exactly. From above, its long side runs at about
  compass 290°: the reference's angle (200° + 90°). The `XRGD` entry 0, (952.0, 1970.0)
  turned 155.0°, would put it at 245°, 45° off. The original draws this root body at the
  reference, not at its stale entry, as NVForever does (§5.4).
- Part 2 (the turned globe 0x00103B28 against the plain ones) is still open: the globe
  frames of `o45k`/`o45l` were in third person, the body hiding the ball, and those of
  `o45s`/`o45u` caught the Pip-Boy open.
