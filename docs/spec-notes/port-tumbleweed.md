# Tumbleweed

[design] End a pinned tumbleweed’s gust and reduce spin by 4 rad/s per second afterward.

Ported from [Forever-Sunset 3d9a82337](https://github.com/FadedLight/Forever-Sunset/commit/3d9a82337ea51e44ffa2c3dd7fb3e66d85292a96).

[design] Ignore the first 0.5 seconds of a gust. After that, count continuous time below 30 horizontal speed units using the fastest awake body. Reset on recovery and end the gust when the counter reaches 0.5 seconds.
