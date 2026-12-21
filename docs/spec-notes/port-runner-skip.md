# Runner skip

[design] Allow a player-managed script-runner-skip.txt exclusion list. Owner decision required.

Ported from [Forever-Sunset c9d232c85](https://github.com/FadedLight/Forever-Sunset/commit/c9d232c854cc7f402e9e86c4edefc9142bb8a0c1).

[design] Read script-runner-skip.txt beside the configuration file. Trim one filename per line, ignore blank lines and lines starting with a semicolon or hash, and treat an absent file as an empty list.
