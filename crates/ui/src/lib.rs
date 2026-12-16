//! Reusable GPUI UI infrastructure, theme appearance integration, text
//! layout primitives, focus-ring/reveal plumbing, and shared controls.

#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::unwrap_used))]

pub mod a11y;
pub mod actions;
pub mod appearance;
#[cfg(any(test, feature = "test-support"))]
pub mod appearance_tests;
pub mod controls;
pub mod copy_feedback;
pub mod desktop_text;
pub mod empty_state;
pub mod focus_reveal;
pub mod focus_ring;
pub mod image_lifetime;
pub mod in_frame;
pub mod menu;
#[cfg(test)]
mod menu_tests;
#[cfg(all(test, target_os = "linux"))]
mod omarchy_tests;
pub mod operations;
pub mod scroll_cue;
pub mod shortcuts;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
pub mod text_layout;

pub use appearance::AppSettingsExt;
pub use controls::{
    ActivationKey, BUSY_REASON, EDGE_LABEL_LINE, EDGE_LABEL_PADDING, Form, HeaderControl,
    ICON_INSET, LABEL_INSET, LABEL_TEXT, OncePerPressLatch, SymbolText, WaitingTooltip, button,
    button_frame, compact_control_label, compact_control_name, control_icon, control_icon_at,
    dialog_ghost_room, edge_button, edge_row, ghost_pull, icon, icon_path, label_text_width,
    labelled_button_width, note_compact_label, note_control_icon, note_control_tooltip,
    noted_tooltip, placed_button_width, placed_menu_width, refusing, refusing_input, symbol_text,
    text_button_width, text_tooltip, waiting_tooltip, widest_label_now,
};
#[cfg(any(test, feature = "test-support"))]
pub use controls::{
    COMPACT_LABELS, COMPACT_NAMES, CONTROL_ICONS, CONTROL_TOOLTIPS, DRAWN_CONTROLS, DrawnControl,
    SYMBOL_TEXT, SYMBOL_TEXT_FORMATTED, SYMBOL_TEXT_LOOKUPS, WAITING_TEXTS_FORMATTED,
    forget_symbol_text, laid_out_labels, refusals,
};
pub use text_layout::{
    ELLIPSIS_SLACK, Flow, FrameLine, LineKey, Measured, Phrase, PhraseLine, PlaceholderFit,
    PreparedPhrases, TextWidth, cached_text_width, cached_text_width_for, cached_width, cut_to_fit,
    ellipsis_end, ellipsis_middle, laid_out_text_width, line_widths, location_tail, name_middle,
    on_device_pixel, on_device_pixel_at, path_tail, phrase_line_count, phrase_runs,
    placeholder_fit, shaped_width,
};
#[cfg(any(test, feature = "test-support"))]
pub use text_layout::{LINE_LAYOUTS, MEASURED, PREPARED, line_key_reads};

gpui_kit::actions!(gitturtle, [ClearSearch]);

/// Opt-in `gitturtle.*_frame_ms` interaction traces; see
/// `docs/benchmarks/metrics.md` for each metric's boundary.
pub fn trace_enabled() -> bool {
    std::env::var_os("GITTURTLE_TRACE").is_some()
}

/// `count` with the noun that agrees with it: `one` for exactly one, `many`
/// otherwise, as in "1 match", "0 matches" and "2 matches".
pub fn counted<T>(count: T, one: &str, many: &str) -> String
where
    T: std::fmt::Display + PartialEq + From<u8>,
{
    format!("{count} {}", if count == T::from(1) { one } else { many })
}

pub fn mono() -> &'static str {
    if cfg!(target_os = "macos") {
        "Menlo"
    } else {
        "DejaVu Sans Mono"
    }
}

pub fn primary_label() -> &'static str {
    if cfg!(target_os = "macos") {
        "⌘"
    } else {
        "Ctrl+"
    }
}

/// Sanitizes untrusted repository or branch strings into a bounded single-line
/// display string for window titles, menus, and Quick Look titles.
pub fn sanitize_single_line_display(raw: &str, max_chars: usize) -> String {
    let cleaned: String = gitturtle_core::strip_bidi_controls(raw)
        .chars()
        .filter(|ch| !ch.is_control() && !matches!(*ch, '\u{2028}' | '\u{2029}'))
        .collect();
    cleaned.trim().chars().take(max_chars).collect()
}
