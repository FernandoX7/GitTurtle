//! File history, line attribution (blame), revision/path inspection, and
//! image comparison GPUI surfaces.

#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::unwrap_used))]

pub mod blame;
pub mod file_history;
pub mod host;
pub mod image_compare;
pub mod revision_inspection;
