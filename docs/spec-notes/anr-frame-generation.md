# Apex Neural Rendering FG-V.B20

## Sources, licensing, and signing status

- [documented: Apex Compute describes the addon as “for games that already use OptiScaler” and identifies the release's checksum list.](https://github.com/apex-compute/ANR/releases/tag/FG-V.B20)
- [documented: Apex Compute lists “Source code: coming soon” and describes the full package's OptiScaler source separately.](https://github.com/apex-compute/ANR/blob/FG-V.B20/README.md)
- [documented: Apex Compute says “Until then we do not allow any third party redistribution.”](https://github.com/apex-compute/ANR/issues/9#issuecomment-6857895225)
- [documented: Apex Compute's direct provider replay uses “Its own NGX D3D12 exports” with a host-side parameter map.](https://github.com/apex-compute/ANR/blob/FG-V.B20/record/replay/README.md)
- [documented: ANR `FG-V.B20` currently has **no upstream repository license** in `apex-compute/ANR` and **no Authenticode signature** on `nvngx_dlssg.dll` (unlike NVIDIA DLSS / AMD FidelityFX binaries).]
- [documented: ANR release artifact verification found Vulkan NGX exports in the pinned DLL (`NVSDK_NGX_VULKAN_Init_Ext2`, `PopulateParameters_Impl`, `CreateFeature1`, `EvaluateFeature`, `ReleaseFeature`, `Shutdown1`). Their parameter ABI and Vulkan image layouts (`Backbuffer`: `SHADER_READ_ONLY_OPTIMAL`, `Depth`/`MVecs`: `TRANSFER_DST_OPTIMAL`, `OutputInterpolated`: `GENERAL`) match Apex Compute's public `record/capture/capture.cpp` and NVIDIA's `nvsdk_ngx_defs_dlssg.h` / `nvsdk_ngx_defs_vk.h` / `nvsdk_ngx_params.h`.]

## Opt-in UX and CLI gating

- [design] Expose `ANR (Experimental)` (`anr`) on the `Frame generation` row under `Display › Frame Generation and Latency`, off by default so vanilla, FSR 3.1, and DLSS behavior remain unchanged.
- [design] Provide opt-in download and SHA-256 verification in both `nvf-launcher` (`crates/nvf-launcher/src/anr.rs`) and in-game Settings (`engine/nvforever/src/anr_download.rs`: `Download Apex Neural Rendering…`, selecting `ANR (Experimental)` while files are missing, hide, retry, and close), with removal offered in `nvf-launcher` only.
- [design] In-game consent uses a non-blocking Bevy UI overlay (`FormOver` in `anr_download.rs`, with a 0.5 s accept-arming delay; zero Win32 `MessageBoxW` calls), naming `apex-compute/ANR`, `FG-V.B20`, absence of an upstream repository license, and experimental status before any network call begins.
- [design] In `nvforever`, `--no-anr-download` hides and refuses the ANR download (`anr_download::Policy`); in `nvf-launcher`, `--no-default-network` disables startup news, AMD FSR SDK download, and ANR download (`default_network`).

## Release pins

- [documented: ANR release artifact verification via HTTPS matched the ZIP bytes to the publisher's `SHA256SUMS.txt` (283 bytes, SHA-256 `b3b9c688ff9c5dddfc29797efcc770b86d256ebe21c186978596bc6f280608d4`): [SHA256SUMS.txt](https://github.com/apex-compute/ANR/releases/download/FG-V.B20/SHA256SUMS.txt).]
- [documented: [anr-fg-V.B20-addon.zip](https://github.com/apex-compute/ANR/releases/download/FG-V.B20/anr-fg-V.B20-addon.zip) is 4,130,422 bytes with SHA-256 `750885d982b0e58e815004da698999f3b85f20c84a28c33cc15ae54e555f70ae`.]
- [documented: Its `nr_fg_package.json` publishes `provider_sha256` `138abe36a55003847dcf2b18c5e208138fb8e542b263cfeeb36613f362cee6f6`. The extracted `Apex Neural Rendering FG/dlssg/nvngx_dlssg.dll` matched that SHA-256 and is 3,684,136 bytes.]
- [documented: The complete 38-entry manifest (30 installed provider files and 8 discarded installer/uninstaller/readme entries) and per-entry sizes and SHA-256 pins are recorded in [pins.rs](../../crates/nvf-dlss-files/src/download/anr/pins.rs).]

[design] Fetch the bounded archive through the shared native TLS client (`nvf_dlss_files::download::http_agent`). Allow one HTTPS redirect to a GitHub release asset host. Validate the archive SHA-256 before parsing. Accept only the exact 38 manifest paths, kinds, and uncompressed sizes, and verify each decompressed entry before writing anything. Install the 30 provider files under `<program_dir>/anr` with their provider-relative layout intact; verify and discard the 8 top-level README, script, and manifest files without executing them. Ship none of the downloaded files in git.

## Directory locking and publication

- [design] `lock_directory_chain` (`crates/nvf-dlss-files/src/download/anr/windows.rs`) opens `<program folder>` directly with `FILE_FLAG_OPEN_REPARSE_POINT` (rejecting a symlink/junction/reparse point at `<program folder>` itself), resolves its canonical volume path via `GetFinalPathNameByHandleW`, and locks canonical ancestor directories strictly above `<program folder>` without `FILE_FLAG_OPEN_REPARSE_POINT` so junctions or mounted volumes above `<program folder>` are permitted cleanly while rename/delete is denied.
- [design] Everything from `<program folder>` down (`<program folder>`, `anr/`, subdirectories, and files inside `anr/`) uses `OBJ_DONT_REPARSE` / `FILE_OPEN_REPARSE_POINT` and strictly rejects reparse points, symlinks, junctions, and hard links with diagnostic errors.
- [design] Stage on the same volume under a process-ID-derived name using handle-relative `NtCreateFile(FILE_CREATE)`, verify sizes/identities/pins, publish with non-overwriting `FileRenameInfo`, and verify again post-rename with best-effort handle-based rollback if post-publication checks fail.

## Vulkan runtime loader (`anr_fg.rs`)

- [design] `engine/nvforever/src/anr_fg.rs` implements the MSVC x64 `NVSDK_NGX_Parameter` vtable and Vulkan NGX lifecycle (`NVSDK_NGX_VULKAN_Init_Ext2`, `PopulateParameters_Impl`, `CreateFeature1`, `EvaluateFeature`, `ReleaseFeature`, `Shutdown1`) on a dedicated Vulkan command buffer, compositing HUD via `fg_ui_layer` and pacing generated `Rgba16Float` frames through `fg_presenter`.
- [design] Because `nvngx_dlssg.dll` has no Authenticode signature, `nvf_dlss_files::anr::Bundle::open` verifies all 30 pinned files by byte size and SHA-256 before loading, allows only plain non-reparse, non-hard-linked `nr_fg-*.log` runtime log files at the root of `anr/` across restarts (rejecting unexpected DLLs, files, or subdirectories), refuses `<exe>.local` DLL redirection ([Microsoft DLL redirection documentation](https://learn.microsoft.com/en-us/windows/win32/dlls/dynamic-link-library-redirection)), pins a read-only handle on `nvngx_dlssg.dll`, verifies the loaded module's `FileIdentity` and canonical path after `LoadLibraryExW`, and refuses to load if another `nvngx_dlssg.dll` (NVIDIA DLSS-G) is already resident in the process.
- [design] Any verification, load, initialization, or evaluation failure disables ANR for the session with a single diagnostic warning and falls back cleanly without disturbing vanilla, FSR 3.1, or DLSS rendering.
- [design] `anr_fg::end_now` and `anr_fg::shutdown` (and `dlss::end_now`) release the NGX feature, shut down NGX, and unload `nvngx_dlssg.dll` while the Vulkan device is still live so `DLL_PROCESS_DETACH` never touches a destroyed `VkDevice`.
