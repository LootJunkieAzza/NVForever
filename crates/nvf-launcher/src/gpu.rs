//! The Display row GPU (#6636) as the launcher shows it: its own list of this PC's graphics
//! cards, since the game's menu file holds the cards the game saw at its last start. The
//! stored form, the list's rules (one choice per card, shown with two or more) and the
//! matching are the game's (`nvf_settings_layout::gpu`); the game finds the chosen card among
//! the renderer's by its IDs first, so the launcher's name for a card need not be Vulkan's.
//!
//! Where the cards come from:
//! - **Windows**: the display adapters Windows' device setup lists as present (SetupAPI, the
//!   Display device class), by their device description and the PCI IDs in their first hardware
//!   ID, `PCI\VEN_xxxx&DEV_xxxx…` [documented: Microsoft Learn, "Identifiers for PCI Devices";
//!   the class GUID is windows-sys' `GUID_DEVCLASS_DISPLAY`]. Unlike the adapters of the attached
//!   displays (dlss.rs `gpu_names`), this includes a laptop's discrete GPU that drives no
//!   display. A device that is not on PCI (Windows' basic display driver) is not listed.
//! - **Linux**: the PCI devices of the display class (`class` 0x03xxxx) in sysfs, by their
//!   `vendor` and `device` files [documented: the kernel's
//!   `Documentation/ABI/testing/sysfs-bus-pci`]. sysfs holds no card names, so a card is named
//!   by its maker's PCI vendor ID where it is one of three [documented: the PCI ID Repository,
//!   pci-ids.ucw.cz: 10de NVIDIA, 1002 AMD (ATI), 8086 Intel] and its IDs.

use crate::display::Choice;
use nvf_settings_layout::gpu::{self, Gpu};

/// The row's list: Auto, then each card (`gpu::choices`), with what `gpu=` keeps.
pub fn choices(gpus: &[Gpu]) -> Vec<Choice> {
    let list = gpu::choices(gpus);
    std::iter::once(Choice { label: gpu::AUTO.to_string(), stored: gpu::AUTO.to_string() })
        .chain(list.iter().map(|g| Choice { label: gpu::label(g, &list), stored: g.stored() }))
        .collect()
}

/// Which of [`choices`] the INI's `value` is: 0 for Auto, the card the game would take for it
/// (`gpu::find`, so the game's name for a card finds the launcher's), or `None` when the
/// chosen card is not on this PC now.
pub fn chosen(gpus: &[Gpu], value: &str) -> Option<usize> {
    let choice = gpu::Choice::parse(value);
    if choice == gpu::Choice::Auto {
        return Some(0);
    }
    gpu::find(&choice, &gpu::choices(gpus)).map(|i| i + 1)
}

/// The words for a saved card that is not on this PC now: its name, and that the game starts on
/// Auto until it is back.
pub fn missing_label(value: &str) -> String {
    match gpu::Choice::parse(value) {
        gpu::Choice::Gpu(g) if !g.name.is_empty() => format!("{} (not found: Auto)", g.name),
        _ => format!("{} (not found: Auto)", value.trim()),
    }
}

/// AMD's PCI vendor ID [documented: the PCI ID Repository, pci-ids.ucw.cz: 1002 AMD (ATI)].
const AMD: u32 = 0x1002;

/// The hint [`known_crash_hint`] draws under a row's note (our words) [design]. The key changes
/// nothing on a GPU without ray tracing, hence the condition.
pub const KNOWN_CRASH_HINT: &str = "With AMD integrated graphics on Windows the game keeps this off for a known crash; where the GPU has ray tracing, rt-ignore-known-crash=1 under [Settings] in NVForever.ini allows it at your own risk.";

/// The card the GPU row's stored `value` picks among `gpus`: `None` for Auto and for a saved card
/// that is not on this PC now (the game then starts on Auto), as [`chosen`] finds it.
pub fn chosen_card(gpus: &[Gpu], value: &str) -> Option<Gpu> {
    let i = chosen(gpus, value)?.checked_sub(1)?;
    gpu::choices(gpus).get(i).cloned()
}

/// The hint on a ray-traced row (`nvf_settings_layout::RT_KNOWN_CRASH_ROWS`) that the game may
/// keep off by its known-crash rule (AMD integrated graphics under Windows, not under Wine or
/// Proton; engine `rtgi_volume/admit.rs` `driver_rule`), with the player's override
/// (`RT_KNOWN_CRASH_KEY`). Not greying: the launcher knows a card only by its name and PCI IDs
/// ([`adapters`]), so it cannot tell an integrated AMD GPU from a discrete one; the hint is worded
/// as a condition, and the game's own page greys the rows exactly once it has started [design].
///
/// It follows the card the game will use: a card chosen on the GPU row and found here
/// (`chosen`, [`chosen_card`]) is AMD's; with Auto (or the chosen card gone, so Auto) every card
/// listed is AMD's, since beside another maker's card that can draw, an AMD one is usually either
/// an integrated GPU Auto does not pick or a discrete one the rule does not name [design: the hint
/// errs toward silence]. `key`: the row; `windows`: a Windows build not under Wine
/// ([`under_wine`]); `key_on`: the player's override is on in the INI (then the rule does not
/// apply, and no hint).
///
/// Known limits [design: the hint errs toward silence]:
/// - the launcher matches the stored value against this list's names, the game against its
///   drawable adapters' names, so a name-only value written by hand can pick a card in one and
///   not the other; `WGPU_ADAPTER_NAME` and `WGPU_POWER_PREF` are not followed;
/// - the list is every present PCI display device ([`adapters`]), with no test that it is enabled
///   or can draw: on a board with an AMD APU beside a display adapter that cannot draw 3D or is
///   disabled, the game runs on the APU and the launcher shows no hint;
/// - Windows' per-app graphics preference (power saving) can send Auto to the integrated card on a
///   hybrid laptop: the game then runs on an AMD APU beside another maker's GPU, with no hint;
/// - the launcher reads `gpu` from its own map of `[Settings]` (exact case, the last line wins),
///   the game with `ini_get` (any case, the first line wins), so a hand-edited `GPU=` or a
///   repeated line can pick differently.
pub fn known_crash_hint(key: &str, gpus: &[Gpu], card: Option<&Gpu>, windows: bool, key_on: bool) -> Option<&'static str> {
    let amd = match card {
        Some(card) => card.vendor == AMD,
        None => !gpus.is_empty() && gpus.iter().all(|g| g.vendor == AMD),
    };
    let applies = nvf_settings_layout::RT_KNOWN_CRASH_ROWS.contains(&key) && windows && !key_on && amd;
    applies.then_some(KNOWN_CRASH_HINT)
}

/// Whether this Windows build runs under Wine or Proton, as the game asks it (engine `wine.rs`):
/// Wine's `ntdll.dll` exports `wine_get_version`, which Windows' does not [documented: WineHQ
/// Developer FAQ, "How can I detect Wine?"]. Proton is Wine underneath. Only the export is looked
/// up, never called.
#[cfg(windows)]
// The Win32 calls (#4592): the crate denies unsafe code everywhere else.
#[allow(unsafe_code)]
pub fn under_wine() -> bool {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    let name: Vec<u16> = "ntdll.dll".encode_utf16().chain(Some(0)).collect();
    // SAFETY: a NUL-terminated wide string; ntdll is loaded in every Windows process, and the
    // handle is not freed (GetModuleHandleW takes no reference).
    let ntdll = unsafe { GetModuleHandleW(name.as_ptr()) };
    if ntdll.is_null() {
        return false;
    }
    // SAFETY: a valid module handle and a NUL-terminated ANSI name; the address is not called.
    unsafe { GetProcAddress(ntdll, c"wine_get_version".as_ptr().cast()) }.is_some()
}

#[cfg(not(windows))]
pub fn under_wine() -> bool {
    false
}

/// The vendor and device ID in a PCI hardware ID (`PCI\VEN_10DE&DEV_2786&SUBSYS_…`), any case.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn pci_ids(hardware_id: &str) -> Option<(u32, u32)> {
    let upper = hardware_id.trim().to_ascii_uppercase();
    let rest = upper.strip_prefix("PCI\\")?;
    let field = |name: &str| -> Option<u32> {
        let at = rest.split('&').find_map(|part| part.strip_prefix(name))?;
        u32::from_str_radix(at.get(..4)?, 16).ok()
    };
    Some((field("VEN_")?, field("DEV_")?))
}

/// A maker's name by its PCI vendor ID, for a card sysfs gives no name for.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn vendor_name(vendor: u32) -> Option<&'static str> {
    match vendor {
        0x10de => Some("NVIDIA"),
        AMD => Some("AMD"),
        0x8086 => Some("Intel"),
        _ => None,
    }
}

/// A card named by its IDs alone (Linux).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn named_by_ids(vendor: u32, device: u32) -> Gpu {
    let maker = vendor_name(vendor).map_or_else(|| "GPU".to_string(), |v| format!("{v} GPU"));
    Gpu::new(format!("{maker} ({vendor:04x}:{device:04x})"), vendor, device)
}

/// The display-class PCI devices under `root` (`/sys/bus/pci/devices`), in the folder's name
/// order (their PCI addresses).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn sysfs_gpus(root: &std::path::Path) -> Vec<Gpu> {
    let hex = |p: std::path::PathBuf| -> Option<u32> {
        let t = std::fs::read_to_string(p).ok()?;
        let t = t.trim();
        u32::from_str_radix(t.strip_prefix("0x").unwrap_or(t), 16).ok()
    };
    let Ok(dir) = std::fs::read_dir(root) else { return Vec::new() };
    let mut devices: Vec<std::path::PathBuf> = dir.flatten().map(|e| e.path()).collect();
    devices.sort();
    devices
        .into_iter()
        .filter(|d| hex(d.join("class")).is_some_and(|c| c >> 16 == 0x03))
        .filter_map(|d| Some(named_by_ids(hex(d.join("vendor"))?, hex(d.join("device"))?)))
        .collect()
}

/// This PC's graphics cards (module notes).
#[cfg(windows)]
// The Win32 calls (#4592): the crate denies unsafe code everywhere else.
#[allow(unsafe_code)]
pub fn adapters() -> Vec<Gpu> {
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo, SetupDiGetClassDevsW, SetupDiGetDeviceRegistryPropertyW, DIGCF_PRESENT, GUID_DEVCLASS_DISPLAY, SPDRP_DEVICEDESC, SPDRP_HARDWAREID, SP_DEVINFO_DATA,
    };
    // SAFETY: the class GUID is a static; a null enumerator and window are allowed.
    let set = unsafe { SetupDiGetClassDevsW(&GUID_DEVCLASS_DISPLAY, std::ptr::null(), std::ptr::null_mut(), DIGCF_PRESENT) };
    if set == -1 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for i in 0.. {
        let mut data = SP_DEVINFO_DATA { cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
        // SAFETY: `set` is a valid device list; `data` is sized by cbSize.
        if unsafe { SetupDiEnumDeviceInfo(set, i, &mut data) } == 0 {
            break;
        }
        // A property as UTF-16 text (a REG_MULTI_SZ's first string): at most 1024 units.
        let text = |property| -> Option<String> {
            let mut buf = [0u16; 1024];
            // SAFETY: the buffer's size in bytes is passed; the optional outputs are null.
            let ok = unsafe { SetupDiGetDeviceRegistryPropertyW(set, &data, property, std::ptr::null_mut(), buf.as_mut_ptr().cast(), std::mem::size_of_val(&buf) as u32, std::ptr::null_mut()) };
            (ok != 0).then(|| String::from_utf16_lossy(&buf[..buf.iter().position(|c| *c == 0).unwrap_or(buf.len())]))
        };
        let Some((vendor, device)) = text(SPDRP_HARDWAREID).as_deref().and_then(pci_ids) else { continue };
        out.push(Gpu::new(text(SPDRP_DEVICEDESC).unwrap_or_default(), vendor, device));
    }
    // SAFETY: `set` came from SetupDiGetClassDevsW and is not used after this.
    unsafe { SetupDiDestroyDeviceInfoList(set) };
    out
}

#[cfg(target_os = "linux")]
pub fn adapters() -> Vec<Gpu> {
    sysfs_gpus(std::path::Path::new("/sys/bus/pci/devices"))
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn adapters() -> Vec<Gpu> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rtx() -> Gpu {
        Gpu::new("NVIDIA GeForce RTX 4070 Laptop GPU", 0x10de, 0x2820)
    }
    fn igpu() -> Gpu {
        Gpu::new("Intel(R) UHD Graphics", 0x8086, 0x9a60)
    }

    /// The hint on the ray-traced rows only where the game's known-crash rule may keep them off:
    /// Windows not under Wine, the card the game will use AMD's, the player's override not on,
    /// and a row of the rule.
    #[test]
    fn known_crash_hint_only_where_the_rule_may_apply() {
        let apu = Gpu::new("AMD Radeon(TM) 780M Graphics", 0x1002, 0x15bf);
        let hint = |key: &str, gpus: &[Gpu], value: &str, windows: bool, key_on: bool| known_crash_hint(key, gpus, chosen_card(gpus, value).as_ref(), windows, key_on);
        for row in nvf_settings_layout::RT_KNOWN_CRASH_ROWS {
            let words = hint(row, std::slice::from_ref(&apu), "Auto", true, false).expect(row);
            assert!(words.contains(&format!("{}=1", nvf_settings_layout::RT_KNOWN_CRASH_KEY)), "{words}");
            assert!(words.contains("[Settings]") && words.contains("NVForever.ini") && words.contains("own risk") && words.contains("ray tracing"), "{words}");
            assert!(words.chars().count() <= 200, "{} characters", words.chars().count());
        }
        let both = [rtx(), apu.clone()];
        // The card chosen on the GPU row decides.
        assert_eq!(hint("rt-bounce-light", &both, &rtx().stored(), true, false), None, "NVIDIA chosen beside the APU");
        assert!(hint("rt-bounce-light", &both, &apu.stored(), true, false).is_some(), "the APU chosen");
        // Auto, or a chosen card that is gone: every card must be AMD's.
        assert_eq!(hint("rt-bounce-light", &both, "Auto", true, false), None, "Auto with the APU and an NVIDIA card");
        assert_eq!(hint("rt-bounce-light", &both, "10de:2786:NVIDIA GeForce RTX 4070", true, false), None, "a card that is gone is Auto");
        assert!(hint("rt-bounce-light", std::slice::from_ref(&apu), "Auto", true, false).is_some(), "Auto with only AMD");
        assert!(hint("rt-bounce-light", std::slice::from_ref(&apu), &rtx().stored(), true, false).is_some(), "the chosen NVIDIA card is gone: Auto, only AMD");
        assert_eq!(hint("rt-bounce-light", &[rtx(), igpu()], "Auto", true, false), None, "NVIDIA and Intel only");
        assert_eq!(hint("rt-bounce-light", &[], "Auto", true, false), None, "no cards known");
        assert_eq!(hint("rt-bounce-light", std::slice::from_ref(&apu), "Auto", false, false), None, "not Windows, or under Wine");
        assert_eq!(hint("rt-bounce-light", std::slice::from_ref(&apu), "Auto", true, true), None, "the player's override is on");
        assert_eq!(hint("ssgi", &[apu], "Auto", true, false), None, "a row the rule does not keep off");
    }

    #[cfg(windows)]
    #[test]
    fn windows_itself_is_not_wine() {
        // The test machines run Windows itself, whose ntdll has no Wine export.
        assert!(!under_wine());
    }

    #[test]
    fn hardware_ids_give_the_pci_ids() {
        assert_eq!(pci_ids(r"PCI\VEN_10DE&DEV_2820&SUBSYS_3A4F17AA&REV_A1"), Some((0x10de, 0x2820)));
        assert_eq!(pci_ids(r"pci\ven_8086&dev_9a60"), Some((0x8086, 0x9a60)));
        assert_eq!(pci_ids(r"ROOT\BasicDisplay"), None);
        assert_eq!(pci_ids(r"PCI\VEN_10DE"), None);
    }

    #[test]
    fn the_list_is_auto_then_each_card() {
        let c = choices(&[igpu(), rtx()]);
        assert_eq!(c.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), ["Auto", "Intel(R) UHD Graphics", "NVIDIA GeForce RTX 4070 Laptop GPU"]);
        assert_eq!(c[2].stored, "10de:2820:NVIDIA GeForce RTX 4070 Laptop GPU");
    }

    #[test]
    fn the_saved_card_is_found_by_the_games_rules() {
        let gpus = [igpu(), rtx()];
        assert_eq!(chosen(&gpus, "Auto"), Some(0));
        assert_eq!(chosen(&gpus, ""), Some(0));
        assert_eq!(chosen(&gpus, &rtx().stored()), Some(2));
        // The game wrote Vulkan's name for the card: the IDs find the launcher's.
        assert_eq!(chosen(&gpus, "10de:2820:NVIDIA GeForce RTX 4070 Laptop"), Some(2));
        // A card that is not here.
        let gone = "10de:2786:NVIDIA GeForce RTX 4070";
        assert_eq!(chosen(&gpus, gone), None);
        assert_eq!(missing_label(gone), "NVIDIA GeForce RTX 4070 (not found: Auto)");
    }

    #[test]
    fn sysfs_lists_the_display_devices() {
        let root = std::env::temp_dir().join(format!("nvf-launcher-gpu-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (addr, class, vendor, device) in [("0000:00:02.0", "0x030000", "0x8086", "0x9a60"), ("0000:00:1f.3", "0x040300", "0x8086", "0x51c8"), ("0000:01:00.0", "0x030200", "0x10de", "0x2820")] {
            // Windows forbids ':' in a file name; the order of the names is the same.
            let d = root.join(if cfg!(windows) { addr.replace(':', "-") } else { addr.to_string() });
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("class"), format!("{class}\n")).unwrap();
            std::fs::write(d.join("vendor"), format!("{vendor}\n")).unwrap();
            std::fs::write(d.join("device"), format!("{device}\n")).unwrap();
        }
        let gpus = sysfs_gpus(&root);
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(gpus, vec![Gpu::new("Intel GPU (8086:9a60)", 0x8086, 0x9a60), Gpu::new("NVIDIA GPU (10de:2820)", 0x10de, 0x2820)]);
        assert!(gpu::shown(&gpus));
        assert!(sysfs_gpus(std::path::Path::new("/nonexistent-nvf")).is_empty());
    }
}
