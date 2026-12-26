# Frame clock

[design] GetGlobalTimeMultiplier: read the speed the frame began with

Ported from [Forever-Sunset 4f9758e7f](https://github.com/FadedLight/Forever-Sunset/commit/4f9758e7f7abc5b8286ba581016db22abd2b48f2), [Forever-Sunset 821c4587d](https://github.com/FadedLight/Forever-Sunset/commit/821c4587df68c3b34c30c83804bcf28a76c1218b).

[design] Cache the speed before the first write in a frame. Use 1.0 when no multiplier was set. Later reads in that frame return the cached speed so delayed scripts can restore it.
