#![deny(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::unwrap_used))]

pub mod gif_playback;
pub mod image_compare;
pub mod lfs_download;
pub mod markdown_view;
pub mod model_view;
pub mod pdf_view;
pub mod rich_preview;
pub mod system_preview;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
pub mod types;

use gpui_kit::App;

/// Host boundary connecting `gitturtle-preview-ui` widgets to the owning
/// application (`GitTurtle` in production or `TestPreviewHost` in tests).
pub trait PreviewHost: 'static {
    fn preferences_writer(&self, cx: &App) -> Option<gitturtle_ui::operations::SerialExecutor>;

    #[cfg(target_os = "linux")]
    fn active_window_identifier(
        &self,
    ) -> futures::future::BoxFuture<'static, Option<ashpd::WindowIdentifier>> {
        Box::pin(std::future::ready(None))
    }
}
