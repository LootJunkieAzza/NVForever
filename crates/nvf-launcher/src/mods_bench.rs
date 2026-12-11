//! Synthetic large-mod-list measurement aid for the launcher's Mods page data path and per-frame
//! row preparation cost (MO2 parity plan X3, #7235).
//!
//! Creates an in-temp synthetic launcher home at runtime (no game data or binary art committed),
//! times the scan, conflict calculation, and per-frame row preparation stages, and cleans up on
//! drop.

#![allow(dead_code)]

use std::collections::HashMap;
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use fnv_install::mod_order::{self, ModLine};
use fnv_install::plugins;

use crate::app::{Clash, clash_notes, conflict_counts, mod_file_keys, top_level_names};
use crate::modlist;

/// Side file of locked mods beside `mod-order.txt`, matching `HOME_LOCKS` in `app.rs`.
const HOME_LOCKS: &str = "mod-locks.txt";

/// Synthetic 24-byte `TES4` header stub (magic + zeroed header fields, zero masters) so
/// `plugins_in_tree` finds realistic `.esp` entries without shipping any game data.
const SYNTHETIC_ESP_HEADER: [u8; 24] = [
    b'T', b'E', b'S', b'4', 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];

/// Timings and counts collected by [`measure_home`].
#[derive(Clone, Debug)]
pub(crate) struct BenchReport {
    pub(crate) row_count: usize,
    pub(crate) mod_count: usize,
    pub(crate) enabled_mod_count: usize,
    pub(crate) separator_count: usize,
    pub(crate) total_files: usize,
    pub(crate) total_plugins: usize,
    pub(crate) notes_present: usize,
    pub(crate) clashing_mods: usize,
    pub(crate) clash_pairs: usize,
    pub(crate) mod_order_read: Duration,
    pub(crate) folder_scan: Duration,
    pub(crate) stage1_scan_total: Duration,
    pub(crate) stage2_clash_notes: Duration,
    pub(crate) stage3_folder_kind: Duration,
    pub(crate) stage3_conflict_counts: Duration,
    pub(crate) stage3_shared_paths: Duration,
    pub(crate) stage3_priority_col: Duration,
    pub(crate) stage3_frame_prep_total: Duration,
}

impl BenchReport {
    /// Human-readable multi-line summary for `--nocapture` output.
    pub(crate) fn format_summary(&self) -> String {
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        let us_per_mod = |d: Duration| {
            if self.mod_count == 0 {
                0.0
            } else {
                d.as_secs_f64() * 1_000_000.0 / self.mod_count as f64
            }
        };
        format!(
            concat!(
                "=== Launcher Mods Page Benchmark (X3) ===\n",
                "Fixture: {} rows ({} mods, {} enabled, {} separators), {} files, {} plugins, {} notes\n",
                "Clashes: {} clashing mods, {} clash pairs\n",
                "Stage 1 (mod-order.txt + folder scan): {:.2} ms total\n",
                "  - load_mod_rows (read_dir + mod-order.txt reconcile): {:.2} ms\n",
                "  - refresh_plugin_notes folder scan:                   {:.2} ms ({:.1} us/mod)\n",
                "Stage 2 (clash_notes across enabled mods):              {:.2} ms\n",
                "Stage 3 (per-frame row prep, all visible rows):         {:.2} ms total ({:.1} us/mod)\n",
                "  - modlist::folder_kind:                               {:.2} ms\n",
                "  - conflict_counts:                                    {:.2} ms\n",
                "  - shared_paths (called per row in context menu prep): {:.2} ms\n",
                "  - priority column O(N^2) scan (when enabled):         {:.2} ms\n",
            ),
            self.row_count,
            self.mod_count,
            self.enabled_mod_count,
            self.separator_count,
            self.total_files,
            self.total_plugins,
            self.notes_present,
            self.clashing_mods,
            self.clash_pairs,
            ms(self.stage1_scan_total),
            ms(self.mod_order_read),
            ms(self.folder_scan),
            us_per_mod(self.folder_scan),
            ms(self.stage2_clash_notes),
            ms(self.stage3_frame_prep_total),
            us_per_mod(self.stage3_frame_prep_total),
            ms(self.stage3_folder_kind),
            ms(self.stage3_conflict_counts),
            ms(self.stage3_shared_paths),
            ms(self.stage3_priority_col),
        )
    }
}

/// Builds a synthetic launcher home under `root` with `mod_count` mod folders, separators every
/// 50 mods in `mod-order.txt`, loose files (unique and overlapping shared paths for real
/// `clash_notes` work), periodic `.esp` header stubs for `plugins_in_tree`, and `mod-meta`
/// notes on a subset.
pub(crate) fn build_synthetic_home(root: &Path, mod_count: usize) -> Result<(), String> {
    let mods_dir = root.join("mods");
    let meta_dir = root.join("mod-meta");
    std::fs::create_dir_all(&mods_dir).map_err(|e| format!("{}: {e}", mods_dir.display()))?;
    std::fs::create_dir_all(&meta_dir).map_err(|e| format!("{}: {e}", meta_dir.display()))?;

    let mut rows: Vec<ModLine> = Vec::with_capacity(mod_count + mod_count / 50 + 1);
    for i in 0..mod_count {
        if i % 50 == 0 {
            rows.push(ModLine::divider(format!("Group {:02}", i / 50)));
        }
        let name = format!("Mod_{i:04}");
        let on = i % 10 != 9;
        rows.push(ModLine::module(name.clone(), on));

        let folder = mods_dir.join(&name);
        let group = i / 50;

        // Unique loose files per mod across common Data subfolders.
        write_stub(&folder.join("meshes").join(&name).join("item_0.nif"), b"stub-mesh")?;
        write_stub(&folder.join("textures").join(&name).join("tex_0.dds"), b"stub-tex")?;
        write_stub(&folder.join("scripts").join(&name).join("script_0.txt"), b"stub-script")?;
        write_stub(&folder.join("config").join(&name).join("settings.ini"), b"[Main]\nval=1\n")?;

        // Overlapping shared paths within each 50-mod group and across the full list so
        // clash_notes builds multi-mod winner/loser chains.
        write_stub(
            &folder
                .join("meshes")
                .join("shared")
                .join(format!("group_{group:02}"))
                .join(format!("mesh_{}.nif", i % 3)),
            b"shared-mesh",
        )?;
        write_stub(
            &folder
                .join("textures")
                .join("shared")
                .join(format!("group_{group:02}"))
                .join(format!("tex_{}.dds", i % 4)),
            b"shared-tex",
        )?;
        write_stub(
            &folder.join("textures").join("shared").join("common").join(format!("atlas_{}.dds", i % 25)),
            b"common-tex",
        )?;
        write_stub(
            &folder.join("config").join("shared").join(format!("common_{}.ini", i % 5)),
            b"[Shared]\nval=1\n",
        )?;

        // MO2-style meta.ini at top of folder (ignored by mod_file_keys and folder_type).
        if i % 100 != 99 {
            write_stub(&folder.join("meta.ini"), b"[General]\nversion=1.0\n")?;
        }

        // Periodic synthetic .esp stub for plugins_in_tree.
        if i % 4 == 0 {
            write_stub(&folder.join(format!("{name}.esp")), &SYNTHETIC_ESP_HEADER)?;
        }

        // Periodic mod-meta/<mod>/note.txt.
        if i % 5 == 0 {
            write_stub(&meta_dir.join(&name).join("note.txt"), b"Synthetic mod note for benchmark.\n")?;
        }
    }

    let order_text = mod_order::modlist_text(&rows);
    let order_path = root.join("mod-order.txt");
    std::fs::write(&order_path, order_text).map_err(|e| format!("{}: {e}", order_path.display()))?;
    Ok(())
}

fn write_stub(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// Mirrors `load_mod_rows` (`app.rs:2179-2219`) against `root` without touching any files.
fn read_mod_rows(root: &Path) -> Vec<ModLine> {
    let mods = root.join("mods");
    let mut found = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&mods) {
        for entry in rd.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(|s| s.to_string()) else {
                continue;
            };
            if name.starts_with('.') || modlist::is_tool_dir(&name) {
                continue;
            }
            found.push(name);
        }
    }
    found.sort_by_key(|a| a.to_ascii_lowercase());
    let text = std::fs::read_to_string(root.join("mod-order.txt")).unwrap_or_default();
    let mut rows = mod_order::read_mod_order(&text);
    let locks = std::fs::read_to_string(root.join(HOME_LOCKS)).unwrap_or_default();
    mod_order::apply_side_file(&mut rows, &locks);
    let mut order: Vec<ModLine> = Vec::new();
    for row in rows {
        if row.separator {
            order.push(row);
            continue;
        }
        if let Some(real) = found.iter().find(|n| n.eq_ignore_ascii_case(&row.name)) {
            if !order.iter().any(|m| !m.separator && m.name.eq_ignore_ascii_case(real)) {
                order.push(ModLine { name: real.clone(), ..row });
            }
        }
    }
    for name in found {
        if !order.iter().any(|m| m.name.eq_ignore_ascii_case(&name)) {
            order.push(ModLine::module(name, true));
        }
    }
    order
}

/// Mirrors `App::shared_paths` (`app.rs:6604-6616`).
fn shared_paths_text(clashes: &HashMap<String, Vec<Clash>>, name: &str) -> String {
    let Some(notes) = clashes.get(name) else {
        return String::new();
    };
    let mut lines = Vec::new();
    for note in notes {
        let which = if note.wins { "used" } else { "skipped" };
        for file in &note.files {
            lines.push(format!("{file}\t{which}\t{}", note.other));
        }
    }
    lines.sort();
    lines.dedup();
    lines.join("\n")
}

/// Measures the three Mods page data stages against an existing launcher home at `root`
/// (read-only: never modifies `root`).
pub(crate) fn measure_home(root: &Path) -> BenchReport {
    let mods = root.join("mods");

    // Stage 1a: read mod-order.txt and reconcile with mods/ folders.
    let t0 = Instant::now();
    let mod_rows = read_mod_rows(root);
    let mod_order_read = t0.elapsed();

    // Stage 1b: full folder scan mirroring App::refresh_plugin_notes (app.rs:3855-3900).
    let t1 = Instant::now();
    let mut folder_counts: HashMap<String, usize> = HashMap::new();
    let mut folder_types: HashMap<String, &'static str> = HashMap::new();
    let mut mod_notes: HashMap<String, String> = HashMap::new();
    let mut folder_files: HashMap<String, Vec<String>> = HashMap::new();
    let mut plugin_home: HashMap<String, String> = HashMap::new();
    let mut plugin_folders: HashMap<String, Vec<String>> = HashMap::new();
    let mut total_files = 0usize;
    let mut total_plugins = 0usize;
    let mut notes_present = 0usize;

    for row in &mod_rows {
        if row.separator {
            continue;
        }
        let folder = mods.join(&row.name);
        let files = mod_file_keys(&folder);
        let kind = if folder.is_symlink() {
            "linked"
        } else {
            modlist::folder_type(&files, &top_level_names(&folder))
        };
        let note = std::fs::read_to_string(root.join("mod-meta").join(&row.name).join("note.txt")).unwrap_or_default();
        let listed = plugins::plugins_in_tree(&folder);
        total_files += files.len();
        total_plugins += listed.len();
        if !note.is_empty() {
            notes_present += 1;
        }
        folder_counts.insert(row.name.clone(), listed.len());
        folder_types.insert(row.name.clone(), kind);
        mod_notes.insert(row.name.clone(), note);
        folder_files.insert(row.name.clone(), files);
        for (name, _) in listed {
            let key = name.to_ascii_lowercase();
            plugin_home.insert(key.clone(), row.name.clone());
            if row.on {
                plugin_folders.entry(key).or_default().push(row.name.clone());
            }
        }
    }
    let folder_scan = t1.elapsed();
    let stage1_scan_total = mod_order_read + folder_scan;
    black_box((&folder_counts, &folder_types, &mod_notes, &plugin_home, &plugin_folders));

    // Stage 2: clash_notes across all enabled mods (app.rs:2566-2600, 3902-3905).
    let t2 = Instant::now();
    let clash_rows: Vec<(String, bool)> = mod_rows.iter().map(|r| (r.name.clone(), r.on)).collect();
    let clashes = clash_notes(&clash_rows, &folder_files);
    let stage2_clash_notes = t2.elapsed();

    // Stage 3: per-frame row preparation across all visible rows (mirroring app.rs:5225-5328).
    let t3_kind = Instant::now();
    for row in &mod_rows {
        if row.separator {
            continue;
        }
        let warning = modlist::folder_kind(folder_files.get(&row.name).map(Vec::as_slice).unwrap_or(&[]));
        black_box(warning);
    }
    let stage3_folder_kind = t3_kind.elapsed();

    let t3_counts = Instant::now();
    for row in &mod_rows {
        if row.separator {
            continue;
        }
        let counts = clashes.get(&row.name).map(|notes| conflict_counts(notes)).unwrap_or((0, 0, 0, 0));
        black_box(counts);
    }
    let stage3_conflict_counts = t3_counts.elapsed();

    let t3_shared = Instant::now();
    for row in &mod_rows {
        if row.separator {
            continue;
        }
        let shared = shared_paths_text(&clashes, &row.name);
        black_box(shared);
    }
    let stage3_shared_paths = t3_shared.elapsed();

    let t3_prio = Instant::now();
    for (i, row) in mod_rows.iter().enumerate() {
        if row.separator {
            continue;
        }
        let real_at = mod_rows.iter().take(i + 1).filter(|r| !r.separator).count();
        let prio = modlist::priority(real_at.saturating_sub(1));
        black_box(prio);
    }
    let stage3_priority_col = t3_prio.elapsed();

    let stage3_frame_prep_total =
        stage3_folder_kind + stage3_conflict_counts + stage3_shared_paths + stage3_priority_col;

    let separator_count = mod_rows.iter().filter(|r| r.separator).count();
    let mod_count = mod_rows.len() - separator_count;
    let enabled_mod_count = mod_rows.iter().filter(|r| !r.separator && r.on).count();
    let clashing_mods = clashes.len();
    let clash_pairs = clashes.values().map(Vec::len).sum();

    BenchReport {
        row_count: mod_rows.len(),
        mod_count,
        enabled_mod_count,
        separator_count,
        total_files,
        total_plugins,
        notes_present,
        clashing_mods,
        clash_pairs,
        mod_order_read,
        folder_scan,
        stage1_scan_total,
        stage2_clash_notes,
        stage3_folder_kind,
        stage3_conflict_counts,
        stage3_shared_paths,
        stage3_priority_col,
        stage3_frame_prep_total,
    }
}

/// RAII temporary folder cleaned up on drop. Uses `~/nvf-nvme/` when present so large synthetic
/// homes stay off `/home`, falling back to `std::env::temp_dir()`.
struct TempBenchDir {
    path: PathBuf,
}

impl TempBenchDir {
    fn new(tag: &str) -> Result<Self, String> {
        let base = std::env::var_os("HOME")
            .map(|h| PathBuf::from(h).join("nvf-nvme"))
            .filter(|p| p.is_dir())
            .unwrap_or_else(std::env::temp_dir);
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = base.join(format!("nvf-mods-bench-{tag}-{}-{stamp}", std::process::id()));
        std::fs::create_dir_all(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Self { path })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempBenchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthetic_home_measures_small_list() {
        let tmp = TempBenchDir::new("small").expect("create temp bench dir");
        build_synthetic_home(tmp.path(), 12).expect("build synthetic home");
        let report = measure_home(tmp.path());

        assert_eq!(report.mod_count, 12);
        assert_eq!(report.separator_count, 1);
        assert_eq!(report.row_count, 13);
        assert_eq!(report.enabled_mod_count, 11);
        assert!(report.total_files > 0, "expected non-zero loose files");
        assert!(report.total_plugins > 0, "expected non-zero plugins");
        assert!(report.notes_present > 0, "expected non-zero mod notes");
        assert!(report.clashing_mods > 0, "expected non-zero clashing mods");
        assert!(report.clash_pairs > 0, "expected non-zero clash pairs");
    }

    #[test]
    #[ignore = "large synthetic 1,800-mod benchmark; run with -- --ignored measure_1800_mod_list --nocapture"]
    fn measure_1800_mod_list() {
        if let Some(custom) = std::env::var_os("NVF_MODS_BENCH_HOME").filter(|v| !v.is_empty()) {
            let root = PathBuf::from(custom);
            println!("Measuring existing home (read-only): {}", root.display());
            let report = measure_home(&root);
            println!("{}", report.format_summary());
            assert!(report.mod_count > 0, "expected at least one mod in NVF_MODS_BENCH_HOME");
            return;
        }

        let tmp = TempBenchDir::new("1800").expect("create temp bench dir");
        let t_build = Instant::now();
        build_synthetic_home(tmp.path(), 1800).expect("build 1800-mod synthetic home");
        let build_time = t_build.elapsed();
        println!("Built 1,800-mod synthetic home in {:.2} ms at {}", build_time.as_secs_f64() * 1000.0, tmp.path().display());

        let report = measure_home(tmp.path());
        println!("{}", report.format_summary());

        assert_eq!(report.mod_count, 1800);
        assert_eq!(report.separator_count, 36);
        assert!(report.total_files > 0);
        assert!(report.total_plugins > 0);
        assert!(report.clashing_mods > 0);
    }
}
