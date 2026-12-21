# Imposters

[design] Run reference scripts for drawn imposters.

Ported from [Forever-Sunset ed71ccb3d](https://github.com/FadedLight/Forever-Sunset/commit/ed71ccb3deb845b5e99f32c6fcf11d2cb15b85b8).

[hypothesis] The original engine may run per-frame object scripts while an imposter’s 3D is loaded. This is unverified. [design] Track the drawn set in memory as the camera changes regions and omit it from saves.
