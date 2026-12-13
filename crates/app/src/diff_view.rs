//! Unified patch view re-exported from `gitturtle_diff_ui`, plus the
//! repository-backed keyboard partial-staging GPUI tests.

pub use gitturtle_diff_ui::diff_view::*;

#[cfg(test)]
#[path = "diff_view_tests.rs"]
mod keyboard;
