//! Keyboard focus-ring wrapper re-exported from `gitturtle_ui`, plus the app
//! focus-ring sweep tests.

pub use gitturtle_ui::focus_ring::*;

#[cfg(test)]
pub(crate) mod sweep;
