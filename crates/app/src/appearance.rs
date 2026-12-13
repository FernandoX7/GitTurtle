//! Appearance tokens, palettes, and OS theme integration re-exported from
//! `gitturtle_ui`.

pub use gitturtle_ui::appearance::*;

/// Maximum height of a modal dialog's scrolling body in `window`, leaving room
/// above and below for its header, footer, and status bar.
pub fn dialog_max_height(window: &gpui_kit::Window) -> gpui_kit::Pixels {
    gitturtle_ui::appearance::dialog_max_height(window, crate::theme_editor::status_bar_top(window))
}

#[cfg(test)]
#[path = "appearance_tests/mod.rs"]
mod tests;

#[cfg(all(test, target_os = "linux"))]
#[path = "omarchy_tests.rs"]
mod omarchy_tests;
