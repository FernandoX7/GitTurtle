//! Diff presentation views, split diff views, editor find bar, text
//! comparison helpers, and review options UI.

#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::unwrap_used))]

pub mod diff_view;
pub mod editor_find;
pub mod split_diff;
pub mod text;
pub mod text_review;

#[cfg(test)]
mod scroll_tests;
