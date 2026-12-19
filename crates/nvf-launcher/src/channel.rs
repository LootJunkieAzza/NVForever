//! The Stable / Nightly switch (#7279, docs/design/nightly-channel.md §5-§7).
//!
//! The nightly is a second install in `<stable install>/nightly/`, with its own launcher. Each
//! launcher drives the game it was built with; `[Launcher] Channel` in the shared INI says
//! which one the player wants, and a launcher that is not that one hands over to the other at
//! start ([`handoff`]). Switching writes the key and restarts into the other launcher.
//!
//! The decisions are pure functions with tests; the app does the writes and the restarts.

use crate::update;
use std::fs;
use std::path::{Path, PathBuf};

/// The INI key under `[Launcher]`: `Stable` (or absent), `Nightly` or `Profiler`.
pub const KEY: &str = "Channel";
/// The nightly install's folder inside the stable install.
pub const NIGHTLY_DIR: &str = "nightly";
/// The profiler install's folder inside the stable install (#8602).
pub const PROFILER_DIR: &str = "profiler";
/// The argument a launcher started by the other channel's gets, so it never hands back.
pub const HANDOFF_ARG: &str = "--channel";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    Stable,
    Nightly,
    Profiler,
}

impl Channel {
    /// The channel this launcher was built as (nvf-build).
    pub fn this() -> Channel {
        match nvf_build::channel() {
            nvf_build::Channel::Nightly => Channel::Nightly,
            nvf_build::Channel::Profiler => Channel::Profiler,
            nvf_build::Channel::Stable => Channel::Stable,
        }
    }

    /// The nvf-build channel of this one (home folders, caches).
    pub fn build_channel(self) -> nvf_build::Channel {
        match self {
            Channel::Stable => nvf_build::Channel::Stable,
            Channel::Nightly => nvf_build::Channel::Nightly,
            Channel::Profiler => nvf_build::Channel::Profiler,
        }
    }

    pub fn ini_value(self) -> &'static str {
        match self {
            Channel::Stable => "Stable",
            Channel::Nightly => "Nightly",
            Channel::Profiler => "Profiler",
        }
    }

    /// The INI's value: `Nightly` or `Profiler` in any case; anything else is stable.
    pub fn from_ini(v: Option<&str>) -> Channel {
        match v.map(str::trim) {
            Some(v) if v.eq_ignore_ascii_case("nightly") => Channel::Nightly,
            Some(v) if v.eq_ignore_ascii_case("profiler") => Channel::Profiler,
            _ => Channel::Stable,
        }
    }
}

/// The channel the INI asks for.
pub fn wanted(ini_text: &str) -> Channel {
    Channel::from_ini(fnv_install::ini_get(ini_text, "Launcher", KEY).as_deref())
}

/// The stable install, for a launcher of channel `this` running from `here`: `here` itself
/// for the stable launcher, the folder above for the nightly or profiler one (when it sits in a
/// folder named [`NIGHTLY_DIR`] / [`PROFILER_DIR`], as the switch installs it; one unpacked by
/// hand elsewhere has no stable install to hand over to).
pub fn stable_dir(this: Channel, here: &Path) -> Option<PathBuf> {
    let inside = |name: &str| here.file_name().is_some_and(|n| n.eq_ignore_ascii_case(name)).then(|| here.parent().map(Path::to_path_buf)).flatten();
    match this {
        Channel::Stable => Some(here.to_path_buf()),
        Channel::Nightly => inside(NIGHTLY_DIR),
        Channel::Profiler => inside(PROFILER_DIR),
    }
}

pub fn nightly_dir(stable: &Path) -> PathBuf {
    stable.join(NIGHTLY_DIR)
}

pub fn profiler_dir(stable: &Path) -> PathBuf {
    stable.join(PROFILER_DIR)
}

/// The install folder of `channel`, seen from a launcher of channel `this` in `here`.
pub fn dir_of(channel: Channel, this: Channel, here: &Path) -> Option<PathBuf> {
    let stable = stable_dir(this, here)?;
    Some(match channel {
        Channel::Stable => stable,
        Channel::Nightly => nightly_dir(&stable),
        Channel::Profiler => profiler_dir(&stable),
    })
}

/// Whether `dir` holds an install a launcher can be started from: the launcher and the game.
pub fn installed(dir: &Path) -> bool {
    dir.join(update::launcher_exe()).is_file() && dir.join(&update::programs()[0]).is_file()
}

/// At start: the folder of the other channel's launcher to hand over to, when the INI wants
/// the other channel and it is installed. `None` keeps this launcher.
pub fn handoff(this: Channel, wanted: Channel, here: &Path, installed: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    if this == wanted {
        return None;
    }
    let target = dir_of(wanted, this, here)?;
    installed(&target).then_some(target)
}

/// [`handoff`], except that the profiler is only handed over to when its UI is on
/// (`NVF_LAUNCHER_PROFILER_UI=1`, until #8602's last phase): a Stable or Nightly launcher
/// never hands over to it otherwise.
pub fn handoff_for_ui(this: Channel, wanted: Channel, here: &Path, allow_profiler: bool, installed: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    if wanted == Channel::Profiler && !allow_profiler {
        return None;
    }
    handoff(this, wanted, here, installed)
}

/// The INI text after removing `removed`'s install: `[Launcher] Channel` goes back to `Stable`
/// only when it named `removed`; another channel's choice stays.
pub fn after_remove(ini_text: &str, removed: Channel) -> String {
    if wanted(ini_text) == removed {
        fnv_install::ini_set(ini_text, "Launcher", KEY, Channel::Stable.ini_value())
    } else {
        ini_text.to_string()
    }
}

/// Copy the stable saves (`from`) into the nightly's folder (`to`): every save not there yet,
/// one way; the originals stay where they are (§6). Returns how many were copied.
pub fn copy_saves(from: &Path, to: &Path) -> Result<usize, String> {
    let Ok(rd) = fs::read_dir(from) else { return Ok(0) };
    fnv_install::guard_write(to, None).map_err(|e| e.to_string())?;
    fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    let mut n = 0;
    for e in rd.flatten() {
        let p = e.path();
        if !p.is_file() || p.extension().is_none_or(|x| x != fnv_save::EXTENSION) {
            continue;
        }
        let dest = to.join(e.file_name());
        if dest.exists() {
            continue;
        }
        fs::copy(&p, &dest).map_err(|err| format!("{}: {err}", p.display()))?;
        n += 1;
    }
    Ok(n)
}

/// A version as the launcher shows it: `v0.9.2`, or a nightly's or profiler's build id as
/// `Nightly 12 Dec 2026` / `Profiler 12 Dec 2026` (` (2)` after it for the day's second).
pub fn shown_version_for(channel: Channel, v: &str) -> String {
    if !crate::news::is_build_id(v) {
        return format!("v{v}");
    }
    let word = if channel == Channel::Profiler { "Profiler" } else { "Nightly" };
    let (day, n) = v.split_once('.').unwrap_or((v, "1"));
    let (y, m, d) = (&day[0..4], &day[4..6], &day[6..8]);
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let month = m.parse::<usize>().ok().and_then(|m| MONTHS.get(m.wrapping_sub(1))).copied().unwrap_or(m);
    let d = d.trim_start_matches('0');
    if n == "1" {
        format!("{word} {d} {month} {y}")
    } else {
        format!("{word} {d} {month} {y} ({n})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ini_says_which_channel() {
        assert_eq!(wanted(""), Channel::Stable);
        assert_eq!(wanted("[Launcher]\nChannel=Nightly\n"), Channel::Nightly);
        assert_eq!(wanted("[Launcher]\nChannel=nightly\n"), Channel::Nightly);
        assert_eq!(wanted("[Launcher]\nChannel=Stable\n"), Channel::Stable);
        assert_eq!(wanted("[Launcher]\nChannel=beta\n"), Channel::Stable, "an unknown value is stable");
        assert_eq!(wanted("[Game]\nChannel=Nightly\n"), Channel::Stable, "only [Launcher]'s");
        assert_eq!(Channel::from_ini(Some(Channel::Nightly.ini_value())), Channel::Nightly);
        assert_eq!(Channel::from_ini(Some(Channel::Profiler.ini_value())), Channel::Profiler);
        assert_eq!(wanted("[Launcher]\nChannel=PROFILER\n"), Channel::Profiler);
        let expected = match nvf_build::channel() {
            nvf_build::Channel::Stable => Channel::Stable,
            nvf_build::Channel::Nightly => Channel::Nightly,
            nvf_build::Channel::Profiler => Channel::Profiler,
        };
        assert_eq!(Channel::this(), expected, "this launcher is the channel it was built as");
        assert_eq!(Channel::this().build_channel(), nvf_build::channel());
    }

    #[test]
    fn each_launcher_hands_over_to_the_wanted_one() {
        let stable = Path::new("/g/NVForever");
        let nightly = stable.join("nightly");
        let all = |_: &Path| true;
        let none = |_: &Path| false;
        // The stable launcher, the nightly wanted and installed: over to it.
        assert_eq!(handoff(Channel::Stable, Channel::Nightly, stable, all), Some(nightly.clone()));
        // Not installed (removed by hand): the stable launcher stays.
        assert_eq!(handoff(Channel::Stable, Channel::Nightly, stable, none), None);
        // The nightly launcher, stable wanted: back to the folder above.
        assert_eq!(handoff(Channel::Nightly, Channel::Stable, &nightly, all), Some(stable.to_path_buf()));
        // Each wanted where it runs: no hand-over.
        assert_eq!(handoff(Channel::Stable, Channel::Stable, stable, all), None);
        assert_eq!(handoff(Channel::Nightly, Channel::Nightly, &nightly, all), None);
        // A nightly unpacked by hand elsewhere has no stable install above it.
        assert_eq!(handoff(Channel::Nightly, Channel::Stable, Path::new("/g/my-nightly"), all), None);
        assert_eq!(dir_of(Channel::Nightly, Channel::Nightly, &nightly), Some(nightly.clone()));
    }

    #[test]
    fn saves_are_copied_one_way_and_never_over_a_nightly_save() {
        let d = std::env::temp_dir().join(format!("nvf-launcher-channel-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let (from, to) = (d.join("saves"), d.join("saves").join("Nightly"));
        fs::create_dir_all(&to).unwrap();
        fs::write(from.join("a.nvfsave"), "a stable").unwrap();
        fs::write(from.join("b.nvfsave"), "b stable").unwrap();
        fs::write(from.join("notes.txt"), "not a save").unwrap();
        fs::write(to.join("b.nvfsave"), "b nightly").unwrap();
        assert_eq!(copy_saves(&from, &to), Ok(1));
        assert_eq!(fs::read_to_string(to.join("a.nvfsave")).unwrap(), "a stable");
        assert_eq!(fs::read_to_string(to.join("b.nvfsave")).unwrap(), "b nightly", "a nightly save is never overwritten");
        assert!(!to.join("notes.txt").exists());
        assert!(from.join("a.nvfsave").is_file(), "the originals stay");
        assert_eq!(copy_saves(&d.join("none"), &to), Ok(0));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn versions_as_shown() {
        assert_eq!(shown_version_for(Channel::Stable, "0.9.2"), "v0.9.2");
        assert_eq!(shown_version_for(Channel::Profiler, "0.9.2"), "v0.9.2");
        assert_eq!(shown_version_for(Channel::Nightly, "20261212.1"), "Nightly 12 Dec 2026");
        assert_eq!(shown_version_for(Channel::Nightly, "20260105.3"), "Nightly 5 Jan 2026 (3)");
        assert_eq!(shown_version_for(Channel::Profiler, "20261212.1"), "Profiler 12 Dec 2026");
        assert_eq!(shown_version_for(Channel::Profiler, "20260105.3"), "Profiler 5 Jan 2026 (3)");
    }

    #[test]
    fn all_nine_routes_resolve_without_nesting() {
        let stable = Path::new("/g/NVForever");
        let (n, p) = (stable.join("nightly"), stable.join("profiler"));
        let here = |c: Channel| match c {
            Channel::Stable => stable.to_path_buf(),
            Channel::Nightly => n.clone(),
            Channel::Profiler => p.clone(),
        };
        for this in [Channel::Stable, Channel::Nightly, Channel::Profiler] {
            for target in [Channel::Stable, Channel::Nightly, Channel::Profiler] {
                assert_eq!(dir_of(target, this, &here(this)), Some(here(target)), "{this:?} -> {target:?}");
            }
        }
    }

    #[test]
    fn handoff_covers_the_whole_matrix() {
        let stable = Path::new("/g/NVForever");
        let (n, p) = (stable.join("nightly"), stable.join("profiler"));
        let all = |_: &Path| true;
        assert_eq!(handoff(Channel::Nightly, Channel::Profiler, &n, all), Some(p.clone()));
        assert_eq!(handoff(Channel::Profiler, Channel::Nightly, &p, all), Some(n.clone()));
        assert_eq!(handoff(Channel::Profiler, Channel::Stable, &p, all), Some(stable.to_path_buf()));
        assert_eq!(handoff(Channel::Stable, Channel::Profiler, stable, all), Some(p.clone()));
        assert_eq!(handoff(Channel::Stable, Channel::Profiler, stable, |_: &Path| false), None);
        assert_eq!(handoff(Channel::Profiler, Channel::Profiler, &p, all), None);
    }

    #[test]
    fn the_gate_keeps_stable_and_nightly_from_the_profiler() {
        let stable = Path::new("/g/NVForever");
        let (n, p) = (stable.join("nightly"), stable.join("profiler"));
        let all = |_: &Path| true;
        assert_eq!(handoff_for_ui(Channel::Stable, Channel::Profiler, stable, false, all), None);
        assert_eq!(handoff_for_ui(Channel::Nightly, Channel::Profiler, &n, false, all), None);
        assert_eq!(handoff_for_ui(Channel::Stable, Channel::Profiler, stable, true, all), Some(p.clone()));
        assert_eq!(handoff_for_ui(Channel::Nightly, Channel::Profiler, &n, true, all), Some(p.clone()));
        // Leaving the profiler and the other routes are never gated.
        assert_eq!(handoff_for_ui(Channel::Profiler, Channel::Stable, &p, false, all), Some(stable.to_path_buf()));
        assert_eq!(handoff_for_ui(Channel::Stable, Channel::Nightly, stable, false, all), Some(n));
    }

    #[test]
    fn a_standalone_unpack_has_no_stable_install() {
        let all = |_: &Path| true;
        let odd = Path::new("/g/my-profiler");
        assert_eq!(stable_dir(Channel::Profiler, odd), None);
        assert_eq!(handoff(Channel::Profiler, Channel::Stable, odd, all), None);
        assert_eq!(dir_of(Channel::Nightly, Channel::Profiler, odd), None);
        // A profiler folder is not a nightly's, and the other way round.
        assert_eq!(stable_dir(Channel::Nightly, Path::new("/g/NVForever/profiler")), None);
        assert_eq!(stable_dir(Channel::Profiler, Path::new("/g/NVForever/nightly")), None);
    }

    #[test]
    fn removing_a_channel_resets_the_ini_only_when_it_was_wanted() {
        let ini = "[Launcher]\nChannel=Profiler\n";
        assert_eq!(after_remove(ini, Channel::Nightly), ini, "removing the nightly while the profiler is wanted keeps it");
        assert_eq!(wanted(&after_remove(ini, Channel::Profiler)), Channel::Stable);
        let ini = "[Launcher]\nChannel=Nightly\n";
        assert_eq!(after_remove(ini, Channel::Profiler), ini);
        assert_eq!(wanted(&after_remove(ini, Channel::Nightly)), Channel::Stable);
    }
}
