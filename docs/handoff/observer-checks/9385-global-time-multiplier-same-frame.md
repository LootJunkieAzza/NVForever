# Does `GetGlobalTimeMultiplier` reflect an earlier script's `SetGlobalTimeMultiplier` in the same frame?

Priority: P2
Needs: unattended, fresh New Game in `GSDocMitchellHouse`, xNVSE 6.4.9
Spec: #9385, `docs/spec-notes/scripts.md` (Wave 6D-10 `w6d10_20_global_time_mult_session_time_and_moon_phase_edges`)

## What is already captured

Probe `w6d10_20_global_time_mult_session_time_and_moon_phase_edges` (`tools/capture/nvse/catalogs/wave6d10_world_weather_water_map.json`) sets and reads `GetGlobalTimeMultiplier` back-to-back inside a **single** script:

- Result: `tm(1.00,0.50,2.00)` — within one script, `GetGlobalTimeMultiplier` immediately returns the value just passed to `SetGlobalTimeMultiplier`.

## What NVForever does on PR #9386 now

On PR #9386 (`port/frame-clock`), `GetGlobalTimeMultiplier` returns the speed the frame began with for any call in the same frame as `SetGlobalTimeMultiplier` `[hypothesis]`. That contradicts `w6d10_20_global_time_mult_session_time_and_moon_phase_edges` for the single-script case.

## Steps in the original

1. Run two separate script blocks (or two event handlers, matching two actors struck on the same frame) in the same game frame:
   - Script A reads `GetGlobalTimeMultiplier`, calls `SetGlobalTimeMultiplier 0.1 1`, and prints the value it reads immediately after.
   - Script B (running later in the **same** frame) reads `GetGlobalTimeMultiplier` and prints it.
2. On the following frame, Script C reads `GetGlobalTimeMultiplier` and prints it.
3. Restore `SetGlobalTimeMultiplier 1.0`.

## Report

- The value Script A read before and immediately after its own `SetGlobalTimeMultiplier 0.1 1`.
- The value Script B read later in the **same** frame (whether `1.00` or `0.10`).
- The value Script C read on the next frame.
