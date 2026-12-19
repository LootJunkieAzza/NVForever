//! The profiler channel's launcher UI pieces (#8602): the hide-until-the-last-phase gate and
//! the PROFILER mark beside the version. The capture UI is a later phase.

use crate::theme;
use eframe::egui::{self, CornerRadius, Frame, Margin, RichText};

/// Set to `1` to show the profiler channel's UI (the Build radio, Remove, the first-switch
/// dialog, the hand-over to it). Unset, Stable and Nightly look and act as before.
pub const GATE_ENV: &str = "NVF_LAUNCHER_PROFILER_UI";

/// Whether the gate value `v` turns the profiler UI on: exactly `1`.
pub fn enabled_from(v: Option<&str>) -> bool {
    v == Some("1")
}

/// Whether the profiler UI is on in this process.
pub fn enabled() -> bool {
    enabled_from(std::env::var(GATE_ENV).ok().as_deref())
}

/// The PROFILER mark beside the version, as [`crate::app`]'s NIGHTLY one.
pub fn profiler_badge(ui: &mut egui::Ui, size: f32) {
    Frame::new().fill(theme::p().gold).corner_radius(CornerRadius::same(3)).inner_margin(Margin::symmetric(5, 1)).show(ui, |ui| {
        ui.label(RichText::new("PROFILER").size(size).strong().color(theme::p().on_gold));
    }).response.on_hover_text("A build of the newest code with the Tracy profiler in it. It runs slower than Stable and Nightly, and it sends no automatic reports.");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_exactly_one() {
        assert!(enabled_from(Some("1")));
        for v in [None, Some(""), Some("0"), Some("true"), Some("11"), Some(" 1")] {
            assert!(!enabled_from(v), "{v:?}");
        }
        assert_eq!(GATE_ENV, "NVF_LAUNCHER_PROFILER_UI");
    }
}
