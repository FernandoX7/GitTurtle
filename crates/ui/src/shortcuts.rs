//! Platform shortcut labels and key formatting shared across UI crates.

use gpui_kit::{Keystroke, component::kbd::Kbd, gpui};

pub fn resolve_key(key: &str, macos: bool) -> String {
    key.replace("primary", if macos { "cmd" } else { "ctrl" })
}

pub const fn host_os() -> gpui::OperatingSystem {
    if cfg!(target_os = "macos") {
        gpui::OperatingSystem::Mac
    } else {
        gpui::OperatingSystem::Linux
    }
}

/// The Enter key as prose names it: Mac keyboards label it Return.
pub const ENTER: &str = if cfg!(target_os = "macos") {
    "Return"
} else {
    "Enter"
};

/// A Shift-modified click as prose names it, in the platform's modifier style.
pub const SHIFT_CLICK: &str = if cfg!(target_os = "macos") {
    "Shift-click"
} else {
    "Shift+click"
};

/// `key` held with Shift, as prose and accessible names name it in the
/// platform's modifier style, as [`SHIFT_CLICK`] names a click:
/// "Shift-Return" on a Mac and "Shift+Enter" elsewhere for [`ENTER`].
pub fn shifted(key: &str) -> String {
    let shift = if cfg!(target_os = "macos") {
        "Shift-"
    } else {
        "Shift+"
    };
    format!("{shift}{key}")
}

pub fn key_label(key: &str) -> String {
    // Use the same platform renderer as native GPUI popup-menu accelerators.
    Kbd::format(
        &Keystroke::parse_with_os(&resolve_key(key, cfg!(target_os = "macos")), host_os())
            .expect("static shortcut must be valid"),
    )
}
