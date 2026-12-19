//! The profiler channel's guided capture (#8602, phase 4): what runs `nvforever` (built with
//! Tracy) and `tracy-capture` side by side, where the capture lands and what is checked first.
//! No egui here: [`crate::profiler_ui`] draws it.
//!
//! Layout [design, #8602]: a run is staged in `<home>/captures/staging/` and, only when its
//! `capture.tracy` is there and not empty, takes the place of `<home>/captures/latest/`
//! (one run is kept). A failed or empty capture never touches `latest/`.

use crate::bench::{self, Look};
use fnv_install::{guard_write, EngineHome, GameInstall};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant, SystemTime};

/// `<home>/captures`.
pub const CAPTURES_DIR: &str = "captures";
/// A run in progress, under [`CAPTURES_DIR`].
pub const STAGING_DIR: &str = "staging";
/// The kept run, under [`CAPTURES_DIR`].
pub const LATEST_DIR: &str = "latest";
/// The trace `tracy-capture` writes.
pub const CAPTURE_FILE: &str = "capture.tracy";
/// The save a Save-mode run loads, copied into the staging folder.
pub const STAGED_SAVE: &str = "target.nvfsave";
/// What the run was, in plain lines, beside the trace.
pub const RUN_INFO: &str = "run-info.txt";
/// The folder the benchmark driver writes, inside the staging folder (it must not exist yet).
pub const BENCH_OUT: &str = "bench";
/// The port a Tracy-enabled game listens on (`only-localhost`).
pub const TRACY_PORT: u16 = 8086;
/// The least free space the captures folder's disk needs before a run starts.
pub const MIN_FREE_BYTES: u64 = 1024 * 1024 * 1024;
/// The capture lengths Save mode offers, in seconds; the second is the default.
pub const DURATIONS: [u32; 3] = [30, 60, 120];
pub const DEFAULT_SECS: u32 = 60;
/// The longest a benchmark capture runs (`tracy-capture -s`).
pub const BENCH_CAPTURE_SECS: u32 = 120;
/// What a Stop waits for the capture program to flush before it is ended.
pub const STOP_WAIT: Duration = Duration::from_secs(5);
/// On Unix, how long after the stdin close a still-running capture gets SIGINT.
pub const SIGINT_AFTER: Duration = Duration::from_secs(1);
const TAIL_LINES: usize = 8;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// The New Vegas benchmark scenes, the first the default (`engine/nvforever/src/benchmark/vanilla.toml`).
pub const SCENES: [&str; 8] =
    ["goodsprings-day", "strip-night", "mojave-stream", "saloon-interior", "hoover-vista", "lake-mead-water", "tops-casino", "battle-goodsprings"];
/// The TTW scenes (`ttw.toml`), offered when TTW is in the load order.
pub const TTW_SCENES: [&str; 3] = ["ttw-megaton-night", "ttw-dc-ruins", "ttw-capital-stream"];

/// The scenes the picker lists.
pub fn scenes(ttw: bool) -> Vec<&'static str> {
    let mut v = SCENES.to_vec();
    if ttw {
        v.extend(TTW_SCENES);
    }
    v
}

/// Whether the scene runs on the TTW masters (it then gets the mod layers).
pub fn is_ttw_scene(scene: &str) -> bool {
    TTW_SCENES.contains(&scene)
}

pub fn captures_root(home: &Path) -> PathBuf {
    home.join(CAPTURES_DIR)
}
pub fn staging_dir(home: &Path) -> PathBuf {
    captures_root(home).join(STAGING_DIR)
}
pub fn latest_dir(home: &Path) -> PathBuf {
    captures_root(home).join(LATEST_DIR)
}

/// `tracy-capture` beside the game program `exe`.
pub fn tracy_capture_path(exe: &Path) -> PathBuf {
    let name = if cfg!(windows) { "tracy-capture.exe" } else { "tracy-capture" };
    exe.parent().map_or_else(|| PathBuf::from(name), |d| d.join(name))
}

/// `tracy-capture`'s arguments: to `out`, from `127.0.0.1:port`, overwriting nothing it was not
/// asked to (`-f`), for at most `secs` seconds, with a 35 % memory cap (`-m`), and ending
/// when its stdin closes (`-e`, tracy-v0.14.1-capture.patch).
pub fn capture_args(out: &Path, port: u16, secs: u32) -> Vec<String> {
    ["-o".to_string(), out.display().to_string(), "-a".into(), "127.0.0.1".into(), "-p".into(), port.to_string(), "-f".into(), "-s".into(), secs.to_string(), "-m".into(), "35".into(), "-e".into()].to_vec()
}

/// The benchmark driver's arguments for one scene; never `--benchmark-upload`.
pub fn benchmark_args(scene: &str, look: Look, window: &[String], out: &Path) -> Vec<String> {
    let mut a = vec!["--benchmark".to_string(), scene.to_string()];
    match look {
        Look::Fixed(p, tier) => {
            a.extend(["--benchmark-presets".to_string(), p.arg().to_string()]);
            if let Some(t) = tier {
                a.extend(["--benchmark-quality".to_string(), t.arg().to_string()]);
            }
        }
        Look::Mine => {
            a.extend(["--benchmark-settings".to_string(), "stored".to_string()]);
            a.extend(window.iter().cloned());
        }
    }
    a.extend(["--benchmark-out".to_string(), out.display().to_string()]);
    a
}

// ---- Pre-flight ----

/// Whether something already accepts connections on `127.0.0.1:port` (100 ms to answer).
pub fn port_busy(port: u16) -> bool {
    // A connect to a free port in the ephemeral range can connect the socket to itself on
    // Linux (same source and destination port): that is no listener.
    TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)), Duration::from_millis(100)).is_ok_and(|s| s.local_addr().ok() != s.peer_addr().ok())
}

/// The nearest folder of `path` or above it that exists, so the disk check works before
/// `captures/` does.
pub fn existing_ancestor(path: &Path) -> Option<&Path> {
    path.ancestors().find(|a| !a.as_os_str().is_empty() && a.exists())
}

/// Free bytes for the user on the disk holding `path` (`statvfs`); `None` when unknown.
#[cfg(unix)]
#[allow(unsafe_code, clippy::unnecessary_cast)]
pub fn free_disk_bytes(path: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: `statvfs` is plain data that every bit pattern of zeros is valid for.
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` is a NUL-terminated path that outlives the call and `s` is a valid, writable
    // `statvfs` for it to fill.
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
        return None;
    }
    Some((s.f_bavail as u64).saturating_mul(s.f_frsize as u64))
}

/// Free bytes for the user on the disk holding `path` (`GetDiskFreeSpaceExW`); `None` when unknown.
#[cfg(windows)]
#[allow(unsafe_code)]
pub fn free_disk_bytes(path: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut free: u64 = 0;
    // SAFETY: `wide` is a NUL-terminated UTF-16 path that outlives the call, `free` is a valid
    // writable u64, and the two other out-pointers are documented as optional (null).
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
    (ok != 0).then_some(free)
}

#[cfg(not(any(unix, windows)))]
pub fn free_disk_bytes(_path: &Path) -> Option<u64> {
    None
}

/// The checks before anything starts: `tracy-capture` beside the game program, the port free,
/// and `min_free` bytes on the captures folder's disk (`free` reads it; an unknown size does
/// not refuse). The capture program's path.
pub fn preflight(exe: &Path, home: &Path, port: u16, min_free: u64, free: impl Fn(&Path) -> Option<u64>) -> Result<PathBuf, String> {
    let tracy = tracy_capture_path(exe);
    if !tracy.is_file() {
        return Err(format!("{} was not found beside the game program. A Profiler build comes with it; install the Profiler build again.", tracy.display()));
    }
    if port_busy(port) {
        return Err(format!("Another Tracy-enabled process is using port {port}; close it first."));
    }
    let root = captures_root(home);
    if let Some(have) = existing_ancestor(&root).and_then(free) {
        if have < min_free {
            return Err(format!("Not enough free disk space for a capture: {} MiB free where {} is, {} MiB needed.", have >> 20, root.display(), min_free >> 20));
        }
    }
    Ok(tracy)
}

// ---- Saves (Save mode) ----

/// A save of one of the channels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveEntry {
    pub channel: nvf_build::Channel,
    pub path: PathBuf,
    pub name: String,
    pub modified: SystemTime,
}

pub fn channel_label(c: nvf_build::Channel) -> &'static str {
    match c {
        nvf_build::Channel::Stable => "Stable",
        nvf_build::Channel::Nightly => "Nightly",
        nvf_build::Channel::Profiler => "Profiler",
    }
}

/// The `.nvfsave` files of the Stable, Nightly and Profiler save folders, newest first.
pub fn list_saves(home: &EngineHome) -> Vec<SaveEntry> {
    let mut all = Vec::new();
    for channel in [nvf_build::Channel::Stable, nvf_build::Channel::Nightly, nvf_build::Channel::Profiler] {
        let Ok(rd) = std::fs::read_dir(home.for_channel(channel).saves()) else { continue };
        for e in rd.flatten() {
            let path = e.path();
            let is_save = path.extension().is_some_and(|x| x.eq_ignore_ascii_case("nvfsave"));
            let Ok(meta) = e.metadata() else { continue };
            if is_save && meta.is_file() {
                let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                all.push(SaveEntry { channel, name: e.file_name().to_string_lossy().into_owned(), path, modified });
            }
        }
    }
    all.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.name.cmp(&b.name)));
    all
}

/// Copy `src` to `<staging>/target.nvfsave`: a plain `.nvfsave` file only. The saves
/// folders stay as they are.
pub fn stage_save(src: &Path, staging: &Path, game: Option<&GameInstall>) -> Result<PathBuf, String> {
    if !src.extension().is_some_and(|x| x.eq_ignore_ascii_case("nvfsave")) {
        return Err(format!("{} is not a .nvfsave file.", src.display()));
    }
    if !std::fs::metadata(src).is_ok_and(|m| m.is_file()) {
        return Err(format!("{} is not a file.", src.display()));
    }
    let dest = staging.join(STAGED_SAVE);
    guard_write(&dest, game).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(staging).map_err(|e| format!("{}: {e}", staging.display()))?;
    std::fs::copy(src, &dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    Ok(dest)
}

// ---- Run info, the staging folder and the promotion ----

/// What a run was, for `run-info.txt`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunInfo {
    pub build: String,
    pub commit: String,
    /// `benchmark` or `save`.
    pub mode: String,
    /// The scene and look, or the save's name.
    pub subject: String,
    pub secs: u32,
}

impl RunInfo {
    pub fn text(&self, utc: &str) -> String {
        format!("build={}\ncommit={}\nmode={}\nsubject={}\nduration_seconds={}\ntimestamp_utc={}\ntracy=true\n", self.build, self.commit, self.mode, self.subject, self.secs, utc)
    }
}

/// `YYYY-MM-DDTHH:MM:SSZ` for Unix seconds.
pub fn utc_stamp(secs: i64) -> String {
    let days = secs.div_euclid(86400);
    let sod = secs.rem_euclid(86400);
    let (h, min, s) = (sod / 3600, (sod % 3600) / 60, sod % 60);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{h:02}:{min:02}:{s:02}Z")
}

fn now_utc() -> String {
    utc_stamp(SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64))
}

/// Remove the staging folder (leftovers of an earlier run, or a run given up).
pub fn clean_staging(home: &Path, game: Option<&GameInstall>) -> Result<(), String> {
    let staging = staging_dir(home);
    if !staging.exists() {
        return Ok(());
    }
    guard_write(&staging, game).map_err(|e| e.to_string())?;
    std::fs::remove_dir_all(&staging).map_err(|e| format!("{}: {e}", staging.display()))
}

/// Keep the staged run: its `capture.tracy` must be there and not empty, else nothing changes
/// (the earlier `latest/` stays). Writes `run-info.txt`, removes `latest/`, renames
/// `staging/` to `latest/`. The new `latest/`.
pub fn promote(home: &Path, game: Option<&GameInstall>, info: &RunInfo) -> Result<PathBuf, String> {
    let (staging, latest) = (staging_dir(home), latest_dir(home));
    let trace = staging.join(CAPTURE_FILE);
    match std::fs::metadata(&trace) {
        Ok(m) if m.is_file() && m.len() > 0 => {}
        Ok(_) => return Err("The capture file is empty, so the earlier capture was kept.".into()),
        Err(_) => return Err("No capture file was written, so the earlier capture was kept.".into()),
    }
    let note = staging.join(RUN_INFO);
    guard_write(&note, game).map_err(|e| e.to_string())?;
    fnv_install::write_whole(&note, info.text(&now_utc()).as_bytes()).map_err(|e| e.to_string())?;
    guard_write(&latest, game).map_err(|e| e.to_string())?;
    if latest.exists() {
        std::fs::remove_dir_all(&latest).map_err(|e| format!("{}: {e}", latest.display()))?;
    }
    std::fs::rename(&staging, &latest).map_err(|e| format!("{} -> {}: {e}", staging.display(), latest.display()))?;
    Ok(latest)
}

/// The line over a profiled benchmark's result.
pub const BENCH_NOTE: &str = "Note: captured with Tracy profiling instrumentation active (Channel::Profiler); frame times are not comparable to Stable/Nightly baselines.\n\n";

/// Put [`BENCH_NOTE`] on top of `<staging>/bench/benchmark.md` and copy it and
/// `benchmark.json` (when there) beside the trace. The result file is required.
pub fn attach_benchmark(staging: &Path, game: Option<&GameInstall>) -> Result<(), String> {
    let out = staging.join(BENCH_OUT);
    let md = out.join(bench::RESULT_FILE);
    let text = std::fs::read_to_string(&md).map_err(|_| "The benchmark wrote no result.".to_string())?;
    let text = if text.starts_with(BENCH_NOTE) { text } else { format!("{BENCH_NOTE}{text}") };
    for (name, bytes) in [(bench::RESULT_FILE, Some(text.into_bytes())), ("benchmark.json", std::fs::read(out.join("benchmark.json")).ok())] {
        let Some(bytes) = bytes else { continue };
        for dest in [out.join(name), staging.join(name)] {
            guard_write(&dest, game).map_err(|e| e.to_string())?;
            fnv_install::write_whole(&dest, &bytes).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// What `tracy-capture`'s exit code means for the player.
pub fn exit_message(code: Option<i32>) -> String {
    match code {
        Some(0) => "tracy-capture finished.".into(),
        Some(1) => "tracy-capture and the game speak different Tracy protocol versions. Use the tracy-capture that came with this build.".into(),
        Some(2) => "Another profiler is already connected to the game. Close it (a Tracy window, say) and try again.".into(),
        Some(3) => "The connection to the game dropped during the handshake. The game may have stopped early; its log is in the logs folder. Try again.".into(),
        Some(4) => "The capture file already exists. Run again; the staging folder is cleared at the start.".into(),
        Some(5) => "tracy-capture could not open its capture file. Check that the disk has room and that the folder can be written.".into(),
        Some(c) => format!("tracy-capture stopped with exit code {c}."),
        None => "tracy-capture was ended by a signal.".into(),
    }
}

// ---- Running programs ----

/// Read `r` line by line off the caller's thread (a full pipe would stop the program writing).
fn drain<R: Read + Send + 'static>(r: R, tx: Sender<String>) {
    std::thread::spawn(move || {
        let mut reader = BufReader::new(r);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match reader.read_until(b'\n', &mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    // The page gone: keep reading so the program never blocks.
                    let _ = tx.send(String::from_utf8_lossy(&buf).trim_end().to_string());
                }
            }
        }
    });
}

fn take_lines(rx: &Receiver<String>, tail: &mut VecDeque<String>) {
    while let Ok(line) = rx.try_recv() {
        if !line.is_empty() {
            if tail.len() == TAIL_LINES {
                tail.pop_front();
            }
            tail.push_back(line);
        }
    }
}

/// How a stopping capture is helped along.
#[derive(Clone, Copy, Debug)]
pub struct Timing {
    /// Unix: SIGINT this long after stdin closed.
    pub sigint_after: Duration,
    /// The capture program is ended this long after stdin closed.
    pub kill_after: Duration,
}

impl Default for Timing {
    fn default() -> Timing {
        Timing { sigint_after: SIGINT_AFTER, kill_after: STOP_WAIT }
    }
}

/// How a capture program ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaptureEnd {
    pub code: Option<i32>,
    /// It did not stop in time and was ended by force: its file is not trustworthy.
    pub killed: bool,
    pub sigint: bool,
}

impl CaptureEnd {
    /// A clean end: exit code 0, or (after SIGINT) a signal end the program chose.
    pub fn ok(&self) -> bool {
        !self.killed && (self.code == Some(0) || (self.sigint && self.code.is_none()))
    }
}

/// A running `tracy-capture`.
pub struct Capture {
    child: Child,
    stdin: Option<ChildStdin>,
    started: Instant,
    pub secs: u32,
    stop_at: Option<Instant>,
    sigint: bool,
    killed: bool,
    timing: Timing,
    lines: Receiver<String>,
    tail: VecDeque<String>,
}

impl Capture {
    /// Start `tracy-capture` for `secs` seconds into `out`.
    pub fn spawn(tracy: &Path, out: &Path, port: u16, secs: u32) -> std::io::Result<Capture> {
        let mut c = Command::new(tracy);
        c.args(capture_args(out, port, secs)).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.creation_flags(CREATE_NO_WINDOW);
        }
        #[cfg(not(windows))]
        let _ = CREATE_NO_WINDOW;
        Ok(Capture::adopt(c.spawn()?, secs, Timing::default()))
    }

    /// Take over `child` (its stdin piped; stdout and stderr, when piped, are read).
    pub fn adopt(mut child: Child, secs: u32, timing: Timing) -> Capture {
        let (tx, lines) = channel();
        if let Some(o) = child.stdout.take() {
            drain(o, tx.clone());
        }
        if let Some(e) = child.stderr.take() {
            drain(e, tx);
        }
        let stdin = child.stdin.take();
        Capture { child, stdin, started: Instant::now(), secs, stop_at: None, sigint: false, killed: false, timing, lines, tail: VecDeque::new() }
    }

    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    pub fn stopping(&self) -> bool {
        self.stop_at.is_some()
    }

    /// Ask it to end and keep what it has: closing its stdin ends it (`-e`).
    pub fn begin_stop(&mut self) {
        if self.stop_at.is_none() {
            self.stop_at = Some(Instant::now());
            self.stdin = None;
        }
    }

    /// The last lines it printed.
    pub fn tail(&self) -> String {
        self.tail.iter().cloned().collect::<Vec<_>>().join("\n")
    }

    /// Follow it: `Some` once it has ended. A stop that is not honoured gets SIGINT (Unix) and
    /// then the end by force.
    pub fn poll(&mut self) -> Option<CaptureEnd> {
        take_lines(&self.lines, &mut self.tail);
        match self.child.try_wait() {
            Ok(Some(status)) => return Some(CaptureEnd { code: status.code(), killed: self.killed, sigint: self.sigint }),
            Ok(None) => {}
            Err(_) => return Some(CaptureEnd { code: None, killed: true, sigint: self.sigint }),
        }
        if let Some(at) = self.stop_at {
            let waited = at.elapsed();
            if waited >= self.timing.kill_after {
                self.killed = true;
                let _ = self.child.kill();
            } else if waited >= self.timing.sigint_after && !self.sigint {
                self.sigint = true;
                interrupt(&self.child);
            }
        }
        None
    }

    /// End it now and wait for it: the launcher is closing.
    pub fn kill(&mut self) {
        self.stdin = None;
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// SIGINT to `child` (Unix); elsewhere nothing, the end by force follows.
#[cfg(unix)]
#[allow(unsafe_code)]
fn interrupt(child: &Child) {
    if let Some(pid) = libc::pid_t::try_from(child.id()).ok().filter(|&p| p > 0) {
        // SAFETY: `kill` takes a process id and a signal number and touches no memory. `pid` is
        // above 0 (never a process group or "every process") and is that of a child this
        // process has not yet waited for, so it cannot be another process's.
        unsafe {
            libc::kill(pid, libc::SIGINT);
        }
    }
}

#[cfg(not(unix))]
fn interrupt(_child: &Child) {}

/// The game program with its arguments: the stock scenes pass `--no-mod-layers`, the rest
/// the mod layers; reports off; stderr piped and read.
fn spawn_game(exe: &Path, args: &[String], layers: &[PathBuf]) -> std::io::Result<(Child, Receiver<String>)> {
    crate::launch::check_command_line(exe, args, layers, cfg!(windows))?;
    let mut c = Command::new(exe);
    c.args(args);
    if layers.is_empty() {
        c.arg("--no-mod-layers");
    } else {
        for layer in layers {
            c.arg("--mod-layer");
            c.arg(layer);
        }
    }
    if let Some(dir) = exe.parent() {
        c.current_dir(dir);
    }
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    c.env(fnv_install::LAUNCHER_STDERR_ENV, "1").env("NVF_REPORTS", "0");
    let mut child = c.spawn()?;
    let (tx, rx) = channel();
    if let Some(e) = child.stderr.take() {
        drain(e, tx);
    }
    Ok((child, rx))
}

/// What a run is.
#[derive(Clone, Debug)]
pub enum Mode {
    /// One benchmark scene, captured from its start.
    Benchmark { scene: String, look: Look, window: Vec<String> },
    /// A save, loaded; the player starts the capture.
    Save { src: PathBuf },
}

/// Everything a run needs.
pub struct Plan {
    pub exe: PathBuf,
    pub home: PathBuf,
    pub game: Option<GameInstall>,
    pub mode: Mode,
    pub secs: u32,
    pub layers: Vec<PathBuf>,
    pub info: RunInfo,
    pub port: u16,
}

/// How a run ended, for the page's card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub message: String,
    pub error: bool,
}

/// A run: the game and, once it is started, its capture.
pub struct Session {
    plan: Plan,
    tracy: PathBuf,
    child: Child,
    lines: Receiver<String>,
    tail: VecDeque<String>,
    game_end: Option<(Option<i32>, bool)>,
    cap: Option<Capture>,
    cap_end: Option<CaptureEnd>,
    /// What the capture program last printed, kept when it ends.
    cap_tail: String,
}

impl Session {
    /// Check, stage and start. A benchmark starts its capture first (it waits for the game's
    /// connection); a save run starts the game and waits for the player's Start.
    pub fn start(plan: Plan) -> Result<Session, String> {
        let tracy = preflight(&plan.exe, &plan.home, plan.port, MIN_FREE_BYTES, free_disk_bytes)?;
        clean_staging(&plan.home, plan.game.as_ref())?;
        let staging = staging_dir(&plan.home);
        guard_write(&staging, plan.game.as_ref()).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&staging).map_err(|e| format!("{}: {e}", staging.display()))?;
        let (args, layers, bench) = match &plan.mode {
            Mode::Benchmark { scene, look, window } => {
                let layers = if is_ttw_scene(scene) { plan.layers.clone() } else { Vec::new() };
                (benchmark_args(scene, *look, window, &staging.join(BENCH_OUT)), layers, true)
            }
            Mode::Save { src } => {
                let staged = match stage_save(src, &staging, plan.game.as_ref()) {
                    Ok(p) => p,
                    Err(e) => {
                        let _ = clean_staging(&plan.home, plan.game.as_ref());
                        return Err(e);
                    }
                };
                (crate::launch::Start::Load(staged).args(), plan.layers.clone(), false)
            }
        };
        let fail = |plan: &Plan, e: String| {
            let _ = clean_staging(&plan.home, plan.game.as_ref());
            e
        };
        let mut cap = None;
        if bench {
            match Capture::spawn(&tracy, &staging.join(CAPTURE_FILE), plan.port, BENCH_CAPTURE_SECS) {
                Ok(c) => cap = Some(c),
                Err(e) => return Err(fail(&plan, format!("{}: {e}", tracy.display()))),
            }
        }
        match spawn_game(&plan.exe, &args, &layers) {
            Ok((child, lines)) => Ok(Session { plan, tracy, child, lines, tail: VecDeque::new(), game_end: None, cap, cap_end: None, cap_tail: String::new() }),
            Err(e) => {
                if let Some(c) = &mut cap {
                    c.kill();
                }
                Err(fail(&plan, format!("{}: {e}", plan.exe.display())))
            }
        }
    }

    pub fn is_benchmark(&self) -> bool {
        matches!(self.plan.mode, Mode::Benchmark { .. })
    }

    pub fn game_alive(&self) -> bool {
        self.game_end.is_none()
    }

    /// The capture's elapsed time, its length and whether it is being stopped.
    pub fn capture_progress(&self) -> Option<(Duration, u32, bool)> {
        self.cap.as_ref().map(|c| (c.elapsed(), c.secs, c.stopping()))
    }

    /// A save run's capture has ended cleanly, waiting for the game to close.
    pub fn capture_finished(&self) -> bool {
        self.cap.is_none() && self.cap_end.is_some_and(|e| e.ok())
    }

    /// A capture that ended badly (failed, or ended by force): what it said.
    pub fn capture_failed(&self) -> Option<String> {
        let end = self.cap_end.filter(|e| !e.ok() && self.cap.is_none())?;
        let said = if end.killed { "tracy-capture did not stop in time and was ended".to_string() } else { exit_message(end.code) };
        Some(if self.cap_tail.is_empty() { said } else { format!("{said} ({})", self.cap_tail.replace('\n', " | ")) })
    }

    /// Whether Start capture applies: a save run, game up, no capture yet.
    pub fn can_start_capture(&self) -> bool {
        !self.is_benchmark() && self.game_alive() && self.cap.is_none() && self.cap_end.is_none()
    }

    pub fn start_capture(&mut self) -> Result<(), String> {
        if !self.can_start_capture() {
            return Ok(());
        }
        let out = staging_dir(&self.plan.home).join(CAPTURE_FILE);
        let cap = Capture::spawn(&self.tracy, &out, self.plan.port, self.plan.secs).map_err(|e| format!("{}: {e}", self.tracy.display()))?;
        self.cap = Some(cap);
        Ok(())
    }

    pub fn stop_capture(&mut self) {
        if let Some(c) = &mut self.cap {
            c.begin_stop();
        }
    }

    /// Follow the run; `Some` when everything has ended and the staged run is kept or dropped.
    pub fn poll(&mut self) -> Option<Outcome> {
        take_lines(&self.lines, &mut self.tail);
        if self.game_end.is_none() {
            if let Ok(Some(s)) = self.child.try_wait() {
                self.game_end = Some((s.code(), s.success()));
            }
        }
        if let Some(cap) = &mut self.cap {
            // The game is gone: a capture that is still waiting for it or reading is stopped.
            if self.game_end.is_some() {
                cap.begin_stop();
            }
            if let Some(end) = cap.poll() {
                self.cap_end = Some(end);
                self.cap_tail = cap.tail();
                self.cap = None;
            }
        }
        (self.game_end.is_some() && self.cap.is_none()).then(|| self.finish())
    }

    fn finish(&mut self) -> Outcome {
        let home = self.plan.home.clone();
        let game = self.plan.game.clone();
        let drop_run = |home: &Path, game: Option<&GameInstall>, message: String| {
            let _ = clean_staging(home, game);
            Outcome { message, error: true }
        };
        let Some(end) = self.cap_end else {
            let _ = clean_staging(&home, game.as_ref());
            return Outcome { message: "The game closed before a capture was started. Nothing was kept.".into(), error: false };
        };
        let how = |what: String| {
            let tail = self.tail.iter().rev().take(2).cloned().collect::<Vec<_>>().join(" | ");
            let code = self.game_end.and_then(|(c, _)| c);
            let exit = self.game_end.and_then(|(_, ok)| crate::launch::exit_message(code, ok, None));
            let game = [Some(tail).filter(|t| !t.is_empty()), exit].into_iter().flatten().collect::<Vec<_>>().join("; ");
            if game.is_empty() { what } else { format!("{what} (game: {game})") }
        };
        if end.killed {
            return drop_run(&home, game.as_ref(), how("tracy-capture did not stop in time and was ended; the capture is incomplete and was not kept. The earlier capture is as it was.".to_string()));
        }
        if !end.ok() {
            let said = exit_message(end.code);
            let said = if self.cap_tail.is_empty() { said } else { format!("{said} ({})", self.cap_tail.replace('\n', " | ")) };
            return drop_run(&home, game.as_ref(), how(said));
        }
        if self.is_benchmark() {
            if let Err(e) = attach_benchmark(&staging_dir(&home), game.as_ref()) {
                return drop_run(&home, game.as_ref(), how(e.to_string()));
            }
        }
        match promote(&home, game.as_ref(), &self.plan.info) {
            Ok(latest) => Outcome { message: format!("Capture saved to {}.", latest.display()), error: false },
            Err(e) => drop_run(&home, game.as_ref(), how(e)),
        }
    }

    /// The launcher is closing: end the capture program and drop the staged run. The game is
    /// the player's to close; `latest/` is not touched.
    pub fn abandon(&mut self) {
        if let Some(c) = &mut self.cap {
            c.kill();
        }
        let _ = clean_staging(&self.plan.home, self.plan.game.as_ref());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bench::{Preset, Tier};

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nvf-profiler-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Tests that bind or probe ports take turns: a port one has just freed is not another's busy one.
    static PORTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn ports() -> std::sync::MutexGuard<'static, ()> {
        PORTS.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Waits (up to about 500 ms) for a port to stop listening. A thread that spawns a program
    /// while a test's listener is open hands the child a copy of the socket until the child
    /// execs, so a port dropped a moment ago can still look busy for a millisecond or so.
    fn wait_free(port: u16) -> bool {
        for _ in 0..50 {
            if !port_busy(port) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        !port_busy(port)
    }

    /// A port nothing listens on: bound once to get a number, dropped, and waited on until free.
    fn free_port() -> u16 {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        drop(l);
        assert!(wait_free(port), "port {port} stayed busy after its listener was dropped");
        port
    }

    fn info() -> RunInfo {
        RunInfo { build: "0.10.0+profiler.1".into(), commit: "abc".into(), mode: "save".into(), subject: "a.nvfsave".into(), secs: 60 }
    }

    fn engine_toml(name: &str) -> String {
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../engine/nvforever/src/benchmark").join(name)).unwrap()
    }

    #[test]
    fn every_listed_scene_is_in_the_engines_files_and_none_is_missing() {
        for (file, listed) in [("vanilla.toml", SCENES.to_vec()), ("ttw.toml", TTW_SCENES.to_vec())] {
            let text = engine_toml(file);
            let ids: Vec<&str> = text.lines().filter_map(|l| l.strip_prefix("id = \"")?.strip_suffix('"')).collect();
            assert_eq!(ids, listed, "{file}");
        }
        assert_eq!(scenes(false).len(), 8);
        assert_eq!(scenes(true).len(), 11);
        assert_eq!(scenes(false)[0], "goodsprings-day");
        assert!(is_ttw_scene("ttw-dc-ruins") && !is_ttw_scene("strip-night"));
    }

    #[test]
    fn paths_are_under_the_home() {
        let h = Path::new("/h");
        assert_eq!(staging_dir(h), Path::new("/h/captures/staging"));
        assert_eq!(latest_dir(h), Path::new("/h/captures/latest"));
        let t = tracy_capture_path(Path::new("/g/nvforever"));
        assert_eq!(t.parent(), Some(Path::new("/g")));
        assert!(t.file_name().unwrap().to_string_lossy().starts_with("tracy-capture"));
    }

    #[test]
    fn the_capture_arguments_are_exact() {
        assert_eq!(capture_args(Path::new("/s/capture.tracy"), 8086, 60).join(" "), "-o /s/capture.tracy -a 127.0.0.1 -p 8086 -f -s 60 -m 35 -e");
    }

    #[test]
    fn the_benchmark_arguments_name_the_scene_the_look_and_never_upload() {
        let out = Path::new("/s/bench");
        let a = benchmark_args("strip-night", Look::Fixed(Preset::Enhanced, Some(Tier::High)), &[], out).join(" ");
        assert_eq!(a, "--benchmark strip-night --benchmark-presets enhanced --benchmark-quality high --benchmark-out /s/bench");
        let mine = benchmark_args("goodsprings-day", Look::Mine, &["--size".into(), "800x600".into()], out).join(" ");
        assert_eq!(mine, "--benchmark goodsprings-day --benchmark-settings stored --size 800x600 --benchmark-out /s/bench");
        assert!(!a.contains("upload") && !mine.contains("upload"));
    }

    #[test]
    fn a_busy_port_is_found_and_a_free_one_is_not() {
        let _turn = ports();
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        assert!(port_busy(port));
        drop(l);
        assert!(wait_free(port));
    }

    #[test]
    fn free_space_is_read_from_the_nearest_existing_folder() {
        let d = temp("free");
        let deep = d.join("captures").join("x");
        assert_eq!(existing_ancestor(&deep), Some(d.as_path()));
        assert!(free_disk_bytes(existing_ancestor(&deep).unwrap()).is_some_and(|n| n > 0));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn preflight_checks_the_program_the_port_and_the_space() {
        let _turn = ports();
        let d = temp("pre");
        let exe = d.join(crate::launch::GAME_EXE);
        std::fs::write(&exe, b"").unwrap();
        let free = free_port();
        let plenty = |_: &Path| Some(u64::MAX);
        assert!(preflight(&exe, &d, free, MIN_FREE_BYTES, plenty).unwrap_err().contains("tracy-capture"));
        let tracy = tracy_capture_path(&exe);
        std::fs::write(&tracy, b"").unwrap();
        assert_eq!(preflight(&exe, &d, free, MIN_FREE_BYTES, plenty).unwrap(), tracy);
        let little = |_: &Path| Some(MIN_FREE_BYTES - 1);
        assert!(preflight(&exe, &d, free, MIN_FREE_BYTES, little).unwrap_err().contains("free disk space"));
        assert!(preflight(&exe, &d, free, MIN_FREE_BYTES, |_| None).is_ok(), "an unknown size does not refuse");
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let busy = l.local_addr().unwrap().port();
        assert_eq!(preflight(&exe, &d, busy, MIN_FREE_BYTES, plenty).unwrap_err(), format!("Another Tracy-enabled process is using port {busy}; close it first."));
        assert_eq!(MIN_FREE_BYTES, 1_073_741_824);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_promotion_replaces_latest_and_writes_the_run_info() {
        let d = temp("promote");
        std::fs::create_dir_all(latest_dir(&d)).unwrap();
        std::fs::write(latest_dir(&d).join("old.txt"), b"old").unwrap();
        std::fs::create_dir_all(staging_dir(&d)).unwrap();
        std::fs::write(staging_dir(&d).join(CAPTURE_FILE), b"trace").unwrap();
        let latest = promote(&d, None, &info()).unwrap();
        assert_eq!(latest, latest_dir(&d));
        assert!(!staging_dir(&d).exists() && !latest.join("old.txt").exists());
        assert_eq!(std::fs::read(latest.join(CAPTURE_FILE)).unwrap(), b"trace");
        let text = std::fs::read_to_string(latest.join(RUN_INFO)).unwrap();
        for want in ["build=0.10.0+profiler.1\n", "commit=abc\n", "mode=save\n", "subject=a.nvfsave\n", "duration_seconds=60\n", "tracy=true\n"] {
            assert!(text.contains(want), "{text}");
        }
        assert!(text.contains("timestamp_utc=20"), "{text}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn an_empty_or_missing_capture_never_replaces_latest() {
        let d = temp("keep");
        std::fs::create_dir_all(latest_dir(&d)).unwrap();
        std::fs::write(latest_dir(&d).join(CAPTURE_FILE), b"good").unwrap();
        std::fs::create_dir_all(staging_dir(&d)).unwrap();
        assert!(promote(&d, None, &info()).unwrap_err().contains("No capture file"));
        std::fs::write(staging_dir(&d).join(CAPTURE_FILE), b"").unwrap();
        assert!(promote(&d, None, &info()).unwrap_err().contains("empty"));
        assert_eq!(std::fs::read(latest_dir(&d).join(CAPTURE_FILE)).unwrap(), b"good");
        assert!(staging_dir(&d).exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_benchmark_note_goes_on_top_and_the_files_beside_the_trace() {
        let d = temp("note");
        let out = d.join(BENCH_OUT);
        std::fs::create_dir_all(&out).unwrap();
        assert!(attach_benchmark(&d, None).is_err());
        std::fs::write(out.join("benchmark.md"), "# Result\n").unwrap();
        attach_benchmark(&d, None).unwrap();
        attach_benchmark(&d, None).unwrap();
        for p in [out.join("benchmark.md"), d.join("benchmark.md")] {
            assert_eq!(std::fs::read_to_string(p).unwrap(), format!("{BENCH_NOTE}# Result\n"));
        }
        assert!(!d.join("benchmark.json").exists());
        std::fs::write(out.join("benchmark.json"), "{}").unwrap();
        attach_benchmark(&d, None).unwrap();
        assert_eq!(std::fs::read_to_string(d.join("benchmark.json")).unwrap(), "{}");
        assert!(BENCH_NOTE.starts_with("Note: captured with Tracy profiling instrumentation active (Channel::Profiler); frame times are not comparable to Stable/Nightly baselines.\n\n"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn saves_of_the_three_channels_are_listed_newest_first_and_tagged() {
        let d = temp("saves");
        let home = EngineHome::new(&d);
        let put = |ch: nvf_build::Channel, name: &str, age: u64| {
            let dir = home.for_channel(ch).saves();
            std::fs::create_dir_all(&dir).unwrap();
            let f = std::fs::File::create(dir.join(name)).unwrap();
            f.set_modified(SystemTime::now() - Duration::from_secs(age)).unwrap();
        };
        put(nvf_build::Channel::Stable, "a.nvfsave", 300);
        put(nvf_build::Channel::Nightly, "b.nvfsave", 100);
        put(nvf_build::Channel::Profiler, "c.nvfsave", 200);
        put(nvf_build::Channel::Profiler, "notes.txt", 1);
        let got: Vec<_> = list_saves(&home).into_iter().map(|s| (channel_label(s.channel), s.name)).collect();
        assert_eq!(got, [("Nightly", "b.nvfsave".to_string()), ("Profiler", "c.nvfsave".into()), ("Stable", "a.nvfsave".into())]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn only_a_plain_nvfsave_file_is_staged() {
        let d = temp("stage");
        let staging = d.join("staging");
        let save = d.join("s.nvfsave");
        std::fs::write(&save, b"save").unwrap();
        let staged = stage_save(&save, &staging, None).unwrap();
        assert_eq!(staged, staging.join(STAGED_SAVE));
        assert_eq!(std::fs::read(&staged).unwrap(), b"save");
        std::fs::write(d.join("s.txt"), b"x").unwrap();
        assert!(stage_save(&d.join("s.txt"), &staging, None).unwrap_err().contains(".nvfsave"));
        std::fs::create_dir_all(d.join("dir.nvfsave")).unwrap();
        assert!(stage_save(&d.join("dir.nvfsave"), &staging, None).unwrap_err().contains("not a file"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn exit_codes_have_their_own_messages() {
        let all: Vec<String> = (0..=5).map(|c| exit_message(Some(c))).collect();
        for (i, a) in all.iter().enumerate() {
            assert!(all.iter().skip(i + 1).all(|b| a != b));
        }
        assert!(exit_message(Some(1)).contains("protocol"));
        assert!(exit_message(Some(2)).contains("Another profiler"));
        assert!(exit_message(Some(3)).contains("handshake"));
        assert!(exit_message(Some(4)).contains("already exists"));
        assert!(exit_message(Some(5)).contains("could not open"));
        assert!(exit_message(Some(9)).contains("exit code 9"));
    }

    #[test]
    fn utc_stamps_are_calendar_dates() {
        assert_eq!(utc_stamp(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc_stamp(1_800_000_000), "2027-01-15T08:00:00Z");
        assert_eq!(utc_stamp(951_782_400), "2000-02-29T00:00:00Z");
    }

    #[cfg(unix)]
    fn script(d: &Path, name: &str, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let p = d.join(name);
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    #[cfg(unix)]
    fn wait_end(c: &mut Capture) -> CaptureEnd {
        for _ in 0..400 {
            if let Some(e) = c.poll() {
                return e;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!("the capture did not end");
    }

    #[cfg(unix)]
    fn piped(mut c: Command) -> Child {
        c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap()
    }

    #[cfg(unix)]
    #[test]
    fn stop_closes_stdin_and_a_program_that_honours_it_ends_clean() {
        let _turn = ports();
        let mut c = Capture::adopt(piped(Command::new("cat")), 60, Timing::default());
        assert!(!c.stopping());
        c.begin_stop();
        let end = wait_end(&mut c);
        assert!(c.stopping());
        assert_eq!(end, CaptureEnd { code: Some(0), killed: false, sigint: false });
        assert!(end.ok());
    }

    #[cfg(unix)]
    #[test]
    fn a_stop_that_is_ignored_gets_sigint_and_then_the_end_by_force() {
        let _turn = ports();
        let timing = Timing { sigint_after: Duration::from_millis(100), kill_after: Duration::from_millis(1500) };
        let mut sh = Command::new("sh");
        sh.args(["-c", "sleep 30"]);
        let mut c = Capture::adopt(piped(sh), 60, timing);
        c.begin_stop();
        let end = wait_end(&mut c);
        assert!(end.sigint && !end.killed && end.code.is_none() && end.ok(), "{end:?}");
        let mut sh = Command::new("sh");
        sh.args(["-c", "trap '' INT; while :; do sleep 1; done"]);
        let mut c = Capture::adopt(piped(sh), 60, timing);
        c.begin_stop();
        let end = wait_end(&mut c);
        assert!(end.killed && !end.ok(), "{end:?}");
    }

    #[cfg(unix)]
    #[test]
    fn the_exit_code_is_kept() {
        let _turn = ports();
        let mut sh = Command::new("sh");
        sh.args(["-c", "echo handshake lost >&2; exit 3"]);
        let mut c = Capture::adopt(piped(sh), 60, Timing::default());
        let end = wait_end(&mut c);
        assert_eq!(end.code, Some(3));
        assert!(!end.ok());
        assert!(c.tail().contains("handshake lost"));
    }

    /// A benchmark run end to end with stand-in programs: the game writes its result and
    /// leaves; the capture writes its file and ends when its stdin does.
    #[cfg(unix)]
    #[test]
    fn a_benchmark_run_is_kept_as_latest_and_a_failed_one_is_not() {
        let _turn = ports();
        let d = temp("flow");
        let game_dir = d.join("game");
        let home = d.join("home");
        std::fs::create_dir_all(&game_dir).unwrap();
        let exe = script(
            &game_dir,
            "nvforever",
            r##"[ "$NVF_REPORTS" = 0 ] || exit 9
while [ $# -gt 0 ]; do case "$1" in --benchmark-out) out="$2";; --benchmark-upload) exit 8;; esac; shift; done
mkdir "$out" && echo "# Result" > "$out/benchmark.md""##,
        );
        script(&game_dir, "tracy-capture", r#"while [ $# -gt 0 ]; do [ "$1" = -o ] && out="$2"; shift; done
echo trace > "$out"; cat >/dev/null"#);
        let port = free_port();
        let run = |exe: &Path| {
            let plan = Plan {
                exe: exe.to_path_buf(),
                home: home.clone(),
                game: None,
                mode: Mode::Benchmark { scene: "goodsprings-day".into(), look: Look::Fixed(Preset::Vanilla, None), window: vec![] },
                secs: BENCH_CAPTURE_SECS,
                layers: vec![],
                info: info(),
                port,
            };
            let mut s = Session::start(plan).unwrap();
            for _ in 0..400 {
                if let Some(o) = s.poll() {
                    return o;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            panic!("the run did not end");
        };
        let o = run(&exe);
        assert!(!o.error, "{o:?}");
        let latest = latest_dir(&home);
        assert!(std::fs::read_to_string(latest.join("benchmark.md")).unwrap().starts_with("Note: captured with Tracy"));
        assert!(latest.join(CAPTURE_FILE).is_file() && latest.join(RUN_INFO).is_file() && !staging_dir(&home).exists());
        // A capture program that writes nothing: the kept run stays.
        script(&game_dir, "tracy-capture", "cat >/dev/null");
        let o = run(&exe);
        assert!(o.error && o.message.contains("No capture file"), "{o:?}");
        assert!(latest.join(CAPTURE_FILE).is_file());
        assert!(!staging_dir(&home).exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A save run whose `tracy-capture` fails while the game is still open: no "recorded" text.
    #[cfg(unix)]
    #[test]
    fn a_failed_capture_in_save_mode_is_not_called_recorded() {
        let _turn = ports();
        let d = temp("savefail");
        let game_dir = d.join("game");
        let home = d.join("home");
        std::fs::create_dir_all(&game_dir).unwrap();
        let exe = script(&game_dir, "nvforever", "sleep 20");
        script(&game_dir, "tracy-capture", "echo broke >&2; exit 3");
        let save = d.join("a.nvfsave");
        std::fs::write(&save, b"x").unwrap();
        let port = free_port();
        let plan = Plan { exe, home: home.clone(), game: None, mode: Mode::Save { src: save }, secs: 60, layers: vec![], info: info(), port };
        let mut s = Session::start(plan).unwrap();
        s.start_capture().unwrap();
        for _ in 0..400 {
            assert!(s.poll().is_none(), "the game is still open");
            if s.capture_failed().is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(s.game_alive() && !s.capture_finished());
        assert!(s.capture_failed().is_some_and(|m| m.contains("broke")), "{:?}", s.capture_failed());
        s.abandon();
        let _ = s.child.kill();
        let _ = s.child.wait();
        let _ = std::fs::remove_dir_all(&d);
    }
}
