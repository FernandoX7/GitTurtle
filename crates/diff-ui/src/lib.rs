//! Diff presentation views, split diff views, editor find bar, text
//! comparison helpers, and review options UI.

#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::unwrap_used))]

pub mod conflicts;
pub mod diff_view;
pub mod editor_find;
pub mod split_diff;
pub mod text;
pub mod text_review;

#[cfg(test)]
mod conflicts_tests;
#[cfg(test)]
mod diff_view_tests;
#[cfg(test)]
mod editor_find_tests;
#[cfg(test)]
mod scroll_tests;
#[cfg(test)]
mod text_review_tests;
