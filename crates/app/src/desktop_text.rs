//! Desktop text preferences and bundled font registration re-exported from
//! `gitturtle_ui`.

pub use gitturtle_ui::desktop_text::*;

#[cfg(all(test, target_os = "linux"))]
pub(crate) fn interface_text() -> std::sync::Arc<gpui_kit::TextSystem> {
    let text = gpui_kit::TextSystem::new(std::sync::Arc::new(
        gpui_wgpu::CosmicTextSystem::new_without_system_fonts("IBM Plex Sans"),
    ));
    text.add_fonts(interface_font_faces()).unwrap();
    std::sync::Arc::new(text)
}

#[cfg(test)]
#[path = "desktop_text_tests.rs"]
mod app_tests;
