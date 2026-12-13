//! Host boundaries and shared lightweight view inputs for `gitturtle-history-ui`.

use gitturtle_preview_ui::{
    PreviewHost,
    image_compare::{Drag, Mode, State as ImageCompareState},
    types::ImageSide,
};
use gpui_kit::{
    AnyElement, App, Bounds, FocusHandle, InteractiveElement as _, IntoElement as _,
    ParentElement as _, Pixels, Point, RenderImage, SharedString, Styled as _,
    UniformListScrollHandle, Window, canvas as gpui_canvas, div, fill, point, px, rgb, size,
};
use std::{path::Path, rc::Rc, sync::Arc};

/// Fallback empty-state pane rendered as one static text.
pub(crate) fn empty(title: &str, detail: &str) -> AnyElement {
    let read = format!("{title}. {detail}");
    let pane = div()
        .id(SharedString::from(format!("empty-state:{title}")))
        .debug_selector(|| "empty-state".into())
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .p_6()
        .gap_2()
        .child(
            div()
                .text_size(gitturtle_ui::appearance::ui_text(14.))
                .child(title.to_owned()),
        )
        .child(
            div()
                .max_w(px(600.))
                .text_center()
                .text_size(gitturtle_ui::appearance::ui_text(12.))
                .opacity(0.75)
                .child(detail.to_owned()),
        );
    gitturtle_ui::a11y::static_text(pane, read).into_any_element()
}

pub(crate) fn checkerboard(colors: gitturtle_theme::Palette) -> AnyElement {
    gpui_canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let tile = 12.;
            let rows = (f32::from(bounds.size.height) / tile).ceil() as i32;
            let cols = (f32::from(bounds.size.width) / tile).ceil() as i32;
            for row in 0..rows {
                for col in 0..cols {
                    let color = if (row + col) % 2 == 0 {
                        colors.canvas
                    } else {
                        colors.subtle
                    };
                    window.paint_quad(fill(
                        Bounds::new(
                            bounds.origin + point(px(col as f32 * tile), px(row as f32 * tile)),
                            size(px(tile), px(tile)),
                        ),
                        rgb(color),
                    ));
                }
            }
        },
    )
    .size_full()
    .into_any_element()
}

/// The key of the probe recording the ID path of the node that holds Quick
/// source's pane focus while it shows no text, for tests.
pub const QUICK_SOURCE_FOCUS_PATH: &str = "quick-source-focus";

/// Probe drawn inside an element with an ID that records its node ID path under `key`.
pub(crate) fn node_path_probe(key: impl FnOnce() -> String) -> Option<AnyElement> {
    #[cfg(any(test, feature = "test-support"))]
    {
        let key = key();
        Some(
            gpui_canvas(
                move |_, window, _| {
                    let path = window.with_global_id("node-path-probe".into(), |id, _| {
                        id[..id.len() - 1]
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join(".")
                    });
                    gitturtle_ui::a11y::written::record_node_path(key, path);
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_0()
            .into_any_element(),
        )
    }
    #[cfg(not(any(test, feature = "test-support")))]
    {
        let _ = key;
        None
    }
}

/// Rescales a `UniformListScrollHandle` offset across density/font size changes.
pub(crate) fn rescale_list_scroll(scroll: &UniformListScrollHandle, ratio: f32) {
    let mut state = scroll.0.borrow_mut();
    let offset = state.base_handle.offset();
    state
        .base_handle
        .set_offset(point(offset.x, offset.y * ratio));
    state.last_item_size = None;
}

/// Snapshot of image-comparison inputs owned by the host window for one frame.
pub struct ImageCompareView<'a> {
    pub old: &'a ImageSide,
    pub new: &'a ImageSide,
    pub side_paths: [Option<&'a Path>; 2],
    pub images: &'a [Option<Arc<RenderImage>>; 2],
    pub state: &'a ImageCompareState,
    pub zoom: f32,
    pub quick_source: bool,
    pub preview_showing: gitturtle_preview_ui::system_preview::Showing,
    pub quick_source_image_holds: bool,
    pub quick_source_reason: (SharedString, bool),
    pub source_focus: FocusHandle,
}

/// Non-generic host callback interface for `image_compare`.
pub trait ImageCompareHost: 'static {
    fn preview_host(&self, cx: &App) -> Rc<dyn PreviewHost>;
    fn set_mode(&self, mode: Mode, cx: &mut App);
    fn set_zoom(&self, zoom: f32, cx: &mut App);
    fn set_amount(&self, amount: f32, cx: &mut App);
    fn set_drag(&self, drag: Option<Drag>, cx: &mut App);
    fn start_pan_drag(&self, position: Point<Pixels>, cx: &mut App);
    fn set_bounds(&self, bounds: Bounds<Pixels>, cx: &mut App);
    fn pan_by(&self, delta: [f32; 2], cx: &mut App);
    fn pan_image(&self, requested: [f32; 2], cx: &mut App);
    fn pinch_zoom(&self, delta: f32, extent: [f32; 2], cx: &mut App);
    fn toggle_gif(&self, cx: &mut App);
    fn seek_gif_start(&self, cx: &mut App);
    fn step_gif(&self, next: bool, cx: &mut App);
}

/// Short seven-character commit ID prefix.
pub(crate) fn short_oid(oid: &str) -> String {
    oid.chars().take(7).collect()
}

/// Non-generic host callback interface for `blame`.
pub trait BlameHost: 'static {
    fn close_blame(&self, window: &mut Window, cx: &mut App);
    fn reload_blame(&self, window: &mut Window, cx: &mut App);
    fn select_line(&self, index: usize, window: &mut Window, cx: &mut App);
    fn copy_line(&self, button: bool, window: &mut Window, cx: &mut App);
    fn open_commit(&self, window: &mut Window, cx: &mut App);
    fn load_line_history(&self, window: &mut Window, cx: &mut App);
    fn toggle_note(&self, cx: &mut App);
    fn full_date(&self, timestamp: i64) -> String;
}

/// Frame-local host snapshot for rendering File History without re-entrant `Entity` borrows.
pub struct FileHistoryView<'a> {
    pub details_room: Option<Pixels>,
    pub message_least: Option<Pixels>,
    pub message_panel_height: Option<Pixels>,
    pub message_element: Option<AnyElement>,
    pub row_marker: gpui_kit::Rgba,
    pub file_focus: FocusHandle,
    pub focus_ring: &'a gitturtle_ui::focus_ring::FocusRing,
}

/// Non-generic host callback interface for `file_history`.
pub trait FileHistoryHost: 'static {
    fn back_to_history(&self, window: &mut Window, cx: &mut App);
    fn move_revision(&self, direction: i32, edge: bool, window: &mut Window, cx: &mut App);
    fn load_page(&self, offset: usize, first_position: bool, window: &mut Window, cx: &mut App);
    fn select_revision(&self, index: usize, window: &mut Window, cx: &mut App);
    fn copy_revision_hash(&self, window: &mut Window, cx: &mut App);
    fn notify(&self, cx: &mut App);
}

/// Decoupled background worker interface for revision comparison and Quick Open dialogs.
pub trait InspectionWorker: Send + Sync + 'static {
    fn cancel(&self);
    fn submit_revision_targets(
        &self,
        repo: gitturtle_core::GitRepository,
    ) -> futures::future::BoxFuture<'static, anyhow::Result<Vec<String>>>;
    fn submit_compare_revisions(
        &self,
        repo: gitturtle_core::GitRepository,
        before: String,
        after: String,
        mode: gitturtle_core::ComparisonMode,
    ) -> futures::future::BoxFuture<'static, anyhow::Result<gitturtle_core::RevisionComparison>>;
    fn submit_tracked_paths(
        &self,
        repo: gitturtle_core::GitRepository,
        scope: gitturtle_core::PathScope,
        query: String,
    ) -> futures::future::BoxFuture<'static, anyhow::Result<gitturtle_core::TrackedPaths>>;
    #[cfg(any(test, feature = "test-support"))]
    fn wait_idle(&self) {}
}

/// Non-generic host callback interface for `revision_inspection`.
pub trait RevisionInspectionHost: 'static {
    fn create_worker(&self) -> Arc<dyn InspectionWorker>;
    fn create_quick_worker(&self) -> Arc<dyn InspectionWorker>;
    fn can_accept_for(&self, repo_path: &Path, cx: &App) -> bool;
    fn show_revision_comparison(
        &self,
        repo_path: &Path,
        comparison: gitturtle_core::RevisionComparison,
        window: &mut Window,
        cx: &mut App,
    );
    fn show_tracked_file(
        &self,
        repo_path: &Path,
        scope: gitturtle_core::PathScope,
        entry: gitturtle_core::TrackedPath,
        window: &mut Window,
        cx: &mut App,
    );
    fn open_revision_comparison(&self, window: &mut Window, cx: &mut App);
    fn open_export_range_patch(
        &self,
        base_oid: String,
        head_oid: String,
        window: &mut Window,
        cx: &mut App,
    );
    fn submit_patch_read(
        &self,
        repo: gitturtle_core::GitRepository,
        base_oid: String,
        head_oid: String,
        cancel: gitturtle_core::HistoryCancellation,
    ) -> Option<futures::future::BoxFuture<'static, anyhow::Result<String>>>;
    fn submit_save_patch(
        &self,
        path: std::path::PathBuf,
        bytes: Vec<u8>,
    ) -> Option<futures::future::BoxFuture<'static, anyhow::Result<()>>>;
    fn apply_patch_write(
        &self,
        plan: Arc<gitturtle_core::PatchApplyPlan>,
        patch_bytes: Vec<u8>,
        window: &mut Window,
        cx: &mut App,
    );
}
