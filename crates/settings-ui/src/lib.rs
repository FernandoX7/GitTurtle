#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::unwrap_used))]

pub mod command_palette;
pub mod settings;
pub mod settings_widgets;
pub mod shortcuts;
pub mod theme_editor;
