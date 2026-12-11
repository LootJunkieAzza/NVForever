# The Linux AppImage (#6630)

Players' guide: [docs/linux-appimage.md](../linux-appimage.md). This page is how it is built
and why. The plan was reviewed by five models in two passes and settled with the owner's
reviewer on 2026-12-09 (decisions R1-R15 below).

## What it is

`NVForever-x86_64.AppImage` is the Linux `.tar.gz`'s programs, unchanged, in an AppImage
type-2 file: the runtime (a small static ELF program) followed by a squashfs image of the
tree below [documented: docs.appimage.org, reference/format and reference/appdir]. The
release workflow's `appimage` job builds it with `tools/release/appimage.sh` from the
`package` job's tarball (release.yml).

```
AppRun                                         tools/release/appimage/AppRun
io.github.lootjunkieazza.NVForever.desktop     the real file (appimagetool writes X-AppImage-Version into it)
io.github.lootjunkieazza.NVForever.png         the icon (crates/nvf-launcher/assets/logo-256.png)
.DirIcon                                       made by appimagetool
usr/lib/nvforever/                             the tarball's contents (programs, wrappers, schemas, lang, notices)
usr/share/applications/<id>.desktop            a link to the root desktop file
usr/share/metainfo/<id>.appdata.xml            AppStream metadata, version and date from the tag
usr/share/icons/hicolor/{64x64,256x256}/apps/<id>.png
```

No library is bundled. The AppImage needs what the tarball needs: glibc 2.39 (the release's
floor, release.yml) and the libraries the programs link, checked at build time against an
allowed list from `readelf -d` (`ALLOWED_NEEDED` in appimage.sh). As of v0.9.2 they are libc,
libm, libgcc_s, the loader, libssl/libcrypto 3, libasound, libudev and libwayland-client
[observed 2026-12-09, readelf on the v0.9.2 tarball]. An AppImage therefore runs on no more
systems than the tarball; it adds one file to start, a fixed path for shortcuts, and desktop
metadata for tools that integrate AppImages (R1).

## Build (tools/release/appimage.sh)

- appimagetool 1.9.1 and type2-runtime 20251108, downloaded and checked by pinned sha256.
  Both GitHub releases are mutable (appimagetool's files were re-uploaded on 2025-12-04
  [observed, GitHub API]), so the pin fails closed: the `appimage` job fails and the release
  goes out without the AppImage, with a warning in the run (R4). The pinned appimagetool
  reports git commit 8c8c91f [observed, `--version`].
- appimagetool runs as its own AppImage, unpacked (no FUSE on the build machine), and so
  with its own `mksquashfs` and `desktop-file-validate`. The host needs `file` and
  `appstreamcli` (the job installs `file appstream`).
- `-n`: appimagetool's own AppStream check is off; the script runs
  `appstreamcli validate-tree --no-net` itself (any warning fails) and checks that the
  metainfo file is named after the desktop file, a rule `-n` also switches off.
- `--comp zstd`, `--runtime-file` the pinned runtime, `VERSION` from the tag (no `v`).
- No update information is embedded: the launcher is the one updater (R3).
- The runtime is built into the file, so its notices go into the AppImage's
  `THIRD-PARTY-LICENSES.txt`: MIT, with static musl, libfuse3 (LGPL-2.1), squashfuse, zstd,
  zlib and mimalloc, and a link to the pinned source (R12).

## AppRun

POSIX `sh`. The tree is `$APPDIR` (set by the runtime) or, unset after `--appimage-extract`,
the script's own folder. Which program starts (R14):

| Opened as | Starts |
|---|---|
| `--launcher` / `--game` / `--viewer` / `--fnvtool` first | that program; the flag is dropped |
| the file itself under any name (`basename $ARGV0` = `basename $APPIMAGE`), or no `APPIMAGE` | the launcher |
| a link named `nvforever-launcher` / `nvforever-game` / `nvf-viewer` / `fnvtool` | that program |
| any other link name | a message, exit 2 |

The game and the viewer go through `nvforever.sh` / `nvf-viewer.sh`, which pass the shipped
schemas. AppImageLauncher's binfmt bypass sets `ARGV0` to the file's own path
[documented: AppImageLauncher `src/binfmt-bypass`, type2-runtime `runtime.c`], so link names
are best effort there and the flags are the documented way.

Before it starts a program AppRun compares `getconf GNU_LIBC_VERSION` with 2.39 and asks
`ldd` for missing libraries; a failure is written to stderr, to
`<home>/logs/apprun.log`, and, when stderr is not a terminal, shown with `notify-send`,
`zenity` or `kdialog`, whichever exists (R8). A FUSE failure happens in the runtime, before
AppRun, and is not covered.

## The launcher under the AppImage

- `update::appimage()`: the launcher's folder is `usr/lib/nvforever` under a tree with
  `AppRun`; mounted when `APPIMAGE` is set, otherwise unpacked. `check_install` refuses both,
  so every updater entry point (the update window, Roll back) is off and the update window
  says to download the new file from its Release page button (R2). The page is the
  release's own (`html_url` from the release list), never `/releases/latest`, which leaves
  pre-releases out (news.rs).
- The DLSS card's **Open dlss folder** is hidden: the folder would be in the read-only mount
  (install-layout.md).
- `[Launcher] Exe=` naming a program outside the AppImage: the launcher's NVForever.ini card
  says another NVForever build starts (R15).
- The window's app id is the desktop id (`with_app_id`); eframe's x11 feature writes it as
  X11's `WM_CLASS` class too, so `StartupWMClass` is the id [hypothesis from the winit and
  egui-winit sources; check with `xprop WM_CLASS`].

## The game

`setup.rs`, `fnvtool paths` and `fnvtool install` check the game folder against
`fnv_install::running_exe` (`running_file`): the AppImage file when the program runs
inside `$APPDIR`, so an AppImage kept inside the game folder is refused as an unpacked
release there is (R7). `fnvtool paths` reports that file as `executable`.

Where it writes [observed 2026-12-09, v0.9.2 tarball and its AppImage, each with a fresh
`XDG_DATA_HOME`: the launcher in screenshot mode, then the game for 15 s]: the same files,
all in the home (`cache/gpu-budget.txt`, `cache/launcher-news.json`,
`cache/pipelines/build.txt`, `logs/`), nothing beside the programs or elsewhere; and
`fnvtool paths` gives the same home, INI, plugins, saves, logs, cache, mods and game.

## CI

- ci.yml `appimage` (when the AppImage's files or the workflows change): builds an AppImage
  from a stub tarball with the real script and starts it unpacked
  (tools/release/tests/test_appimage.py with `NVF_APPIMAGE_BUILD=1`); part of the required
  `ci` check. A mounted start runs as well, `continue-on-error` until the runner's FUSE has
  a record.
- release.yml `appimage`, after `package`; `publish` waits for it but publishes without it
  when it failed. A `dry_run` input builds everything and publishes nothing (no release, no
  tag): a test run must not publish, since every launcher is offered the newest release,
  pre-releases included (R13).

## Later (PR 2 and after)

- Self-update in place: download beside the file, test-run the new one (`--game --version`)
  before the swap, keep the old one as `.previous` (link + rename, the folder fsynced), roll
  back by itself when the new one does not start, a lock in the home, the updater's writes
  through `guard_write`.
- Children the launcher starts (Tools tab, benchmark, FOMOD helpers, `xdg-open`) inherit
  the runtime's keepalive pipe and fd 1023 and keep the mount alive; close them and clear
  `APPIMAGE`/`APPDIR`/`ARGV0` for every child but the game.
- Reports: a `packaging` field (appimage, tarball, unpacked) after the NVForever-Data schema
  change (R10).
- Steam Deck (R6), start-up time from the squashfs, and the size: the v0.9.2 Linux tarball is
  527 MiB against the Windows zip's 118 MiB, mostly debug info.
