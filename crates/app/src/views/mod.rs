use crate::*;
pub(crate) use gitturtle_ui::text_layout::{
    COMPARE_FOOTER_HEIGHT, CompareFooter, body_size, comparison_floor, laid_out_size, window_frame,
};
#[cfg(test)]
pub(crate) use gitturtle_ui::text_layout::{TEST_FRAME, comparison_rows_floor};
#[cfg(test)]
pub(crate) use gitturtle_ui::{
    COMPACT_LABELS, COMPACT_NAMES, CONTROL_ICONS, CONTROL_TOOLTIPS, LINE_LAYOUTS, line_key_reads,
};
pub(crate) use gitturtle_ui::{
    ELLIPSIS_SLACK, LineKey, Measured, TextWidth, cached_text_width, cached_text_width_for,
    cached_width, compact_control_label, compact_control_name, ellipsis_end, ellipsis_middle,
    laid_out_text_width, line_widths, location_tail, name_middle, note_compact_label,
    note_control_icon, note_control_tooltip, noted_tooltip, path_tail, shaped_width,
};
use gpui_kit::base::Scrollbar;

/// Window-level action host mounted as a `RootPlugin` so shortcuts that apply
/// while a dialog or sheet holds focus (`Refresh`, window management) reach
/// `GitTurtle` even though `Root` renders overlay plugins as siblings of the
/// application view.
pub(crate) struct WindowActionHost;

impl Render for WindowActionHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl gpui_kit::base::RootPlugin for WindowActionHost {
    fn decorate(
        &self,
        surface: AnyElement,
        root: &gpui_kit::base::Root,
        _: &mut Window,
        _: &mut App,
    ) -> impl IntoElement {
        let Ok(app) = root.view().clone().downcast::<GitTurtle>() else {
            return surface;
        };
        let app_close = app.clone();
        let app_refresh = app;
        div()
            .size_full()
            .key_context("GitTurtle")
            .on_action(|_: &MinimizeWindow, window, _| window.minimize_window())
            .on_action(|_: &ToggleFullScreen, window, _| window.toggle_fullscreen())
            .on_action(move |_: &CloseWindow, window, cx| {
                if app_close.read(cx).operation_busy.is_none() {
                    window.remove_window();
                }
            })
            .on_action(|_: &ZoomWindow, window, _| window.zoom_window())
            .on_action(move |action: &Refresh, window, cx| {
                app_refresh.update(cx, |this, cx| {
                    if this.refresh_open_stashes(window, cx) {
                        return;
                    }
                    if !window.has_active_dialog(cx)
                        && !window.has_active_sheet(cx)
                        && this.page == AppPage::Repository
                    {
                        this.refresh(action, window, cx);
                    }
                });
            })
            .child(surface)
            .into_any_element()
    }
}

pub(in crate::views) fn reveal_resized_selection(
    previous: &mut Option<(Size<Pixels>, Pixels)>,
    next: (Size<Pixels>, Pixels),
    selected: Option<usize>,
    scroll: &UniformListScrollHandle,
) -> bool {
    if *previous == Some(next) {
        return false;
    }
    // Initial layout keeps a restored scroll position. Only a later viewport
    // or row-size change reveals the selection, and only as far as necessary.
    if previous.replace(next).is_none() {
        return false;
    }
    // A scroll the list has yet to apply was asked for on purpose, as Center
    // for a file chosen with the keyboard or one that arrives, or Top for a
    // changed path filter, and the list applies only the last one asked
    // for. The changed files' probe reveals before the list in the frame,
    // so a reveal made now would replace that request with a Nearest one and
    // leave the selection where the reveal put it. The new size is recorded
    // either way: a later frame finds no change to reveal and leaves the
    // request's position alone.
    if scroll.0.borrow().deferred_scroll_to_item.is_some() {
        return false;
    }
    if let Some(selected) = selected {
        scroll.scroll_to_item(selected, ScrollStrategy::Nearest);
        true
    } else {
        false
    }
}

/// What the preview says while no file is chosen, as in Changes before a
/// working file is selected. Short enough for one line at the default text
/// size in a 640 px window, where the earlier "Select a changed file in the
/// right panel, or return to history." left "history." alone on a line.
pub(in crate::views) const CHOOSE_A_FILE: &str = "Select a changed file in the list on the right.";

pub(in crate::views) fn history_scroll_viewport(
    horizontal: &ScrollHandle,
    content: impl IntoElement,
) -> impl IntoElement {
    crate::native_accessibility::clips_children(
        div()
            .id("history-horizontal")
            .flex_1()
            .min_h_0()
            .min_w_0()
            // Base Scrollbar paints an absolute overlay. Reserve its track inside
            // the tracked viewport so Nearest reveals an entire row above it.
            .pb(Scrollbar::width())
            .overflow_x_scroll()
            .track_scroll(horizontal)
            .child(content),
    )
}

impl GitTurtle {
    /// Watches a list's viewport and reveals its selected row when the
    /// viewport's size or the row height changes
    /// ([`reveal_resized_selection`]).
    ///
    /// The probe reveals the row as it is prepainted, so it goes before its
    /// list: the list applies the reveal as it lays its rows out in the same
    /// frame, and the frame that first draws the list at a new size, as the
    /// inspector or History after a width change, draws the selection where
    /// it settles and asks for no other. Revealed as it was painted, after
    /// the list, the row moved only in the next frame, so each reveal asked
    /// for one, and a width step drew two frames where the second, the
    /// selection still in view, redrew the first. History's selected lane,
    /// which a new width can leave out of the graph's lanes, is revealed as
    /// History takes that width, before the frame builds its header and rows
    /// ([`Self::take_history_width`]).
    pub(in crate::views) fn list_viewport_probe(
        &self,
        history: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let owner = cx.entity().downgrade();
        canvas(
            move |bounds, _, cx| {
                let _ = owner.update(cx, |this, cx| {
                    // Cold loading geometry must not reveal selection over a
                    // saved viewport or a wheel scroll made during restoration.
                    if this.repository_tabs.restoring.is_some() {
                        return;
                    }
                    let row_height = px(if history {
                        this.settings.density.history_row_height()
                    } else {
                        this.settings.density.file_row_height()
                    });
                    // History's probe sits in its table, which is as wide as
                    // the columns and scrolls sideways inside the viewport:
                    // the viewport's width is the one History took in this
                    // frame.
                    let width = if history {
                        px(this.history_width)
                    } else {
                        bounds.size.width
                    };
                    let next = (size(width, bounds.size.height), row_height);
                    let previous = if history {
                        this.history_list_layout
                    } else {
                        this.file_list_layout
                    };
                    if previous == Some(next) {
                        return;
                    }
                    let selected = if history {
                        this.selected_commit
                            .and_then(|index| this.visible.iter().position(|i| *i == index))
                    } else {
                        this.selected_file.and_then(|index| {
                            this.filtered_file_indices(cx)
                                .iter()
                                .position(|i| *i == index)
                        })
                    };
                    let (previous, scroll) = if history {
                        (
                            &mut this.workspace.history_list_layout,
                            &this.workspace.history_scroll,
                        )
                    } else {
                        (
                            &mut this.workspace.file_list_layout,
                            &this.workspace.file_scroll,
                        )
                    };
                    reveal_resized_selection(previous, next, selected, scroll);
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }
}

// The column and inspector minimums below are those of the default interface
// text size; each is drawn scaled with the interface size (`appearance::ui_size`),
// as the rail and the controls they hold are.
/// Navigation and the history table (`WIDE_CONTENT_MIN`) beside the narrowest
/// inspector (`INSPECTOR_MIN`): below this repository width, History shows
/// the rail.
pub(in crate::views) const SIDEBAR_FIT_WIDTH: f32 = 800.;
const WIDE_CONTENT_MIN: f32 = 520.;
/// The narrowest content column beside the rail in a narrow window.
const NARROW_CONTENT_MIN: f32 = 240.;
/// The narrowest inspector while the rail and the narrow content column fit.
const INSPECTOR_MIN: f32 = 280.;
/// Where even those do not fit, as in a half tile of a display about
/// 1,000 px wide at a fractional scale, the inspector yields to this width
/// first and then the content column to `TIGHT_CONTENT_MIN`, so the
/// inspector stays whole down to about 460 px at the default size. The
/// column keeps that minimum, which holds History's compact scope toolbar,
/// and in a window narrower still, or at a larger interface size, the
/// inspector takes exactly the width the column leaves it.
const TIGHT_INSPECTOR_MIN: f32 = 240.;
const TIGHT_CONTENT_MIN: f32 = 176.;
/// The content column's minimum width, which includes the rail beside it in a
/// narrow window, and the inspector's, for a repository page `width` wide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::views) struct ColumnMinimums {
    pub(in crate::views) content: Pixels,
    pub(in crate::views) inspector: Pixels,
    /// Whether the inspector is exactly `inspector` wide: the column at its
    /// tight minimum leaves it less than its own, so it takes what is left
    /// and cannot be resized.
    pub(in crate::views) pinned: bool,
}

impl ColumnMinimums {
    pub(in crate::views) fn new(width: Pixels, rail: Pixels, narrow: bool) -> Self {
        let scaled = appearance::ui_size;
        if !narrow {
            return Self {
                content: scaled(WIDE_CONTENT_MIN),
                inspector: scaled(INSPECTOR_MIN),
                pinned: false,
            };
        }
        let beside_rail = width - rail;
        let inspector = (beside_rail - scaled(NARROW_CONTENT_MIN))
            .max(scaled(TIGHT_INSPECTOR_MIN))
            .min(scaled(INSPECTOR_MIN));
        let content = (beside_rail - inspector)
            .max(scaled(TIGHT_CONTENT_MIN))
            .min(scaled(NARROW_CONTENT_MIN));
        let left = (beside_rail - content).max(px(0.));
        Self {
            content: rail + content,
            inspector: inspector.min(left),
            pinned: left < inspector,
        }
    }
}

/// What Copy Selected List Item takes from a focused list's selected row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ListCopy {
    /// History: the full commit hash.
    CommitHash,
    /// Changed files: the repository-relative path, as Copy file path writes it.
    FilePath,
    /// Working Changes: each selected file's repository-relative path, once,
    /// one per line in list order.
    WorkingPaths,
    /// File history: the selected revision's full commit hash.
    RevisionHash,
}

impl GitTurtle {
    /// Copy Selected List Item. A non-empty text selection wins, so text
    /// selected in the message still copies after focus moves to a list: the
    /// message's own selection byte for byte, any other through the toolkit
    /// root. Otherwise the selected row's identity is copied.
    pub(crate) fn copy_list_item(
        &self,
        item: ListCopy,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.inspector_message.copy_selection(cx) {
            return;
        }
        if !gpui_kit::base::TextSelection::selected_text(window, cx)
            .trim()
            .is_empty()
        {
            cx.propagate();
            return;
        }
        let text = match item {
            ListCopy::CommitHash => self
                .selected_commit
                .and_then(|index| self.commits.get(index))
                .map(|commit| commit.oid.clone()),
            ListCopy::FilePath => self
                .selected_file
                .and_then(|index| self.files.get(index))
                .map(|file| file.path().to_string_lossy().into_owned()),
            ListCopy::WorkingPaths => self.working_copy_paths(),
            ListCopy::RevisionHash => self
                .file_history_entry()
                .map(|entry| entry.commit.oid.clone()),
        };
        if let Some(text) = text {
            // Announced, with no button to mark.
            let what = match item {
                ListCopy::CommitHash | ListCopy::RevisionHash => "commit hash",
                ListCopy::WorkingPaths if text.contains('\n') => "file paths",
                ListCopy::FilePath | ListCopy::WorkingPaths => "file path",
            };
            copy_feedback::copy(window, cx, None, what, text);
        }
    }
}

#[cfg(test)]
pub(in crate::views) use columns::ColumnId;
#[cfg(test)]
pub(in crate::views) use gpui_kit::base::ScrollbarMode;
#[cfg(test)]
pub(in crate::views) use gpui_kit::prelude::FluentBuilder;
#[cfg(test)]
pub(in crate::views) use std::cell::RefCell;

mod chrome;
mod compare;
mod history;
mod render;
mod status;

#[cfg(test)]
pub(crate) use chrome::TabStripLabels;
#[cfg(test)]
pub(in crate::views) use chrome::{
    BAR_ROOM, CHROME_LABELS_FORMATTED, CHROME_LOOKUPS, CHROME_MEASURED, CHROME_TEXT_BUILT,
    CHROME_WIDTHS, COMPACT_HEADER_WIDTH, ChromeWidths, HeaderControls, HeaderLayout,
    IDENTITY_LOOKUPS, OPERATION_PROGRESS_WIDTH, OperationForm, OperationLayout, Trailing,
    narrow_header, profile_width, to_bar_anywhere,
};
pub(crate) use chrome::{Chrome, SyncFit, SyncForm};
#[cfg(test)]
pub(crate) use chrome::{HEADER_SHOWN, forget_chrome_text};
pub(in crate::views) use chrome::{HeaderPlan, OperationPlace, body_width};

#[cfg(test)]
pub(crate) use compare::{
    CHANGED_FILTER_NAME, COMPARE_PATH_SHOWN, DOWNLOAD_ROWS, SPLIT_FIND_BAR, forget_download_heights,
};
pub(crate) use compare::{CHANGED_FILTER_PLACEHOLDER, FilesHeader, ShownText};
#[cfg(test)]
pub(in crate::views) use compare::{
    CODE_LINE_HEIGHT, TEXT_MODE_MENU_INSET, author_line, changed_file_id, files_label_width,
};

#[cfg(test)]
pub(in crate::views) use history::{
    CHANGES_BADGE_RING, HISTORY_PILLS, HISTORY_ROW_NAMES, HISTORY_WIDTHS, NAV_MODES, SCOPE_COUNT,
    SCOPE_COUNT_TEXT, SCOPE_NAME, SCOPE_NAME_TEXT, SCOPE_TEXT_FORMATTED, nav_tree_label,
    scope_name_min_width,
};
pub(in crate::views) use history::{
    CHANGES_TOGGLE, changes_badge, changes_badge_text, font_probe, mark_selected_mode,
};
#[cfg(test)]
pub(crate) use history::{
    HISTORY_LANES, NAV_FILTER_NAME, SEARCH_NAME, commit_row_id, nav_hint_lines, probed_font,
};
pub(crate) use history::{HistoryMetrics, NAV_FILTER_PLACEHOLDERS, SEARCH_PLACEHOLDERS};

#[cfg(test)]
pub(in crate::views) use render::{BODY_INSET, PAGE_PATH};

#[cfg(test)]
pub(in crate::views) use status::{
    BANNER_DRAWN, KEY_HINTS_BUILT, SETTINGS_BACK_TOOLTIP_FORMATTED, STATUS_CUT, STATUS_DRAWN,
    STATUS_MEASURED, STATUS_OUTCOME, STATUS_OUTCOME_MEASURED, STATUS_PARTS, STATUS_SEPARATOR,
    STATUS_TEXT_BUILT, STATUS_TOOLTIP, STATUS_WIDTHS, StatusFit, whole_status_width,
};
pub(crate) use status::{OperationFailure, StatusParts};
#[cfg(test)]
pub(crate) use status::{
    STATUS_TEXT_MEASURED, forget_status_hints, forget_status_text, refusal_box_focused,
};
pub(in crate::views) use status::{
    WATCH_CONTROL, WATCH_DETAILS, WATCH_REFRESH, WATCH_WARNING, settings_back_tooltip,
    watch_control_height,
};

#[cfg(test)]
#[path = "../views_tests/mod.rs"]
pub(crate) mod tests;
