# Key zero

[design] Treat key zero as no key. This changes existing policy and requires original-game evidence or owner approval.

Ported from [Forever-Sunset c9d232c85](https://github.com/FadedLight/Forever-Sunset/commit/c9d232c854cc7f402e9e86c4edefc9142bb8a0c1).

[hypothesis] A mod setting of zero can mean unbound. This does not establish native behavior. [design] Match the first argument exactly for keydown and keyup, preserving the other event filters. A zero registration therefore rejects a nonzero key.
