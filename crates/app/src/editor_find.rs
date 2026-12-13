//! Editor and find-bar view re-exported from `gitturtle_diff_ui`, plus the
//! app-integrated find-bar GPUI layout tests.

pub use gitturtle_diff_ui::editor_find::*;

#[cfg(test)]
#[path = "editor_find_tests.rs"]
mod bar_tests;
