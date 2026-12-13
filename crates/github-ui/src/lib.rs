#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::unwrap_used))]

mod coalescing_saver;
pub mod conversations;
#[cfg(test)]
mod github_view_tests;
pub mod panel;
pub mod review;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

pub use panel::*;
