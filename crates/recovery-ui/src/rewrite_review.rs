//! A retained native commit-series inspector and a separate reviewed lease push.

use crate::host::{
    RecoveryHost, ReviewContent, ReviewWorker, dialog_max_height, display_remote_url,
    preview_targets, short_oid,
};
use crate::tags::DIALOG_FOOTER_GAP;
use gitturtle_core::{FileChange, GitRepository, OperationControl, RewriteReview, WriteCommand};
use gitturtle_diff_ui::{
    diff_view,
    editor_find::{self, PatchDecorations},
    text,
};
use gitturtle_prefs::recovery_drafts;
use gitturtle_preview_ui::{gif_playback, lfs_download, rich_preview, system_preview};
use gitturtle_ui::{
    ClearSearch,
    a11y::{self as native_accessibility, DrawnButton as _, LiveRegion as _},
    appearance::{self, palette},
    control_icon,
    controls::{
        button, edge_button, edge_row, ghost_pull, refusing as control_refusing, waiting_tooltip,
    },
    copy_feedback,
    empty_state::{self, EmptyState},
    focus_reveal::{FocusReveal, Trigger},
    in_frame::{in_frame, measured_height},
    operations::SerialExecutor,
    scroll_cue::{CuedList, NestedScroll, ScrollCue, chain_scroll_wheel, chain_uniform_list_wheel},
    shortcuts,
    text_layout::comparison_floor,
};
use gpui_kit::{
    base::ElementExt as _,
    component::{
        Disableable, WindowExt as _,
        button::Button,
        dialog::{AlertDialog, DialogFooter},
        input::{EditorState, Input, InputEvent, InputState},
        tooltip::Tooltip,
    },
    prelude::FluentBuilder,
    *,
};
use std::{cell::Cell, rc::Rc, sync::Arc};

/// Configures the `AlertDialog` hosting `form`, keeping `open_alert_dialog`
/// in the caller.
pub fn build_series_dialog(
    dialog: AlertDialog,
    form: Entity<SeriesBrowser>,
    window: &mut Window,
    cx: &App,
) -> AlertDialog {
    let close = form.clone();
    let cancel = form.clone();
    let shown = form.clone();
    let line = form;
    dialog
        .title("Review rewritten series")
        .width(appearance::dialog_width(px(980.), window))
        .max_h(dialog_max_height(window))
        .gap(DIALOG_FOOTER_GAP - appearance::button_ring_room(cx))
        .content(move |content, _, _| content.min_h_0().child(shown.clone()))
        .footer(
            DialogFooter::new()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h(appearance::ui_size(28.))
                        .flex()
                        .flex_col()
                        .child(in_frame(move |bounds, window, cx| {
                            line.read(cx)
                                .footer_line(line.downgrade(), bounds.size.width, window, cx)
                                .unwrap_or_else(|| div().into_any_element())
                        })),
                )
                .child(
                    div().flex_none().child(
                        button("close-series-review", "Back to repository", "", false)
                            .debug_selector(|| "close-series-review".into())
                            .on_click(move |_, window, cx| {
                                close.update(cx, |form, cx| form.close(window, cx))
                            }),
                    ),
                ),
        )
        .on_cancel(move |_, window, cx| {
            cancel.update(cx, |form, cx| form.back(window, cx));
            false
        })
}

pub(crate) fn content_room(window: &Window, cx: &App) -> Pixels {
    const EDGE: Pixels = px(1.);
    const PADDING: Pixels = px(16.);
    let footer_gap = DIALOG_FOOTER_GAP - appearance::button_ring_room(cx);
    dialog_max_height(window)
        - EDGE * 2.
        - PADDING * 2.
        - window.rem_size() * 1.5
        - footer_gap
        - appearance::ui_size(28.)
}

pub(crate) fn series_row_height(window: &Window) -> Pixels {
    window.pixel_snap(appearance::ui_size(68.))
}

pub(crate) fn rows_shown(rows: usize, window: &Window, cx: &App) -> usize {
    let room = content_room(window, cx) - appearance::ui_size(210.) - list_border(window) * 2.;
    let fit = (f32::from(room) / f32::from(series_row_height(window))).floor();
    (fit.max(0.) as usize).clamp(1, rows.clamp(1, 6))
}

fn list_border(window: &Window) -> Pixels {
    window.pixel_snap(px(1.))
}

fn reveal_whole(
    scroll: &ScrollHandle,
    bounds: Bounds<Pixels>,
    margin: Pixels,
    window: &mut Window,
    cx: &mut App,
) {
    let view = scroll.bounds();
    let delta = if bounds.bottom() + margin > view.bottom() {
        view.bottom() - (bounds.bottom() + margin)
    } else if bounds.top() - margin < view.top() {
        view.top() - (bounds.top() - margin)
    } else {
        return;
    };
    let scroll = scroll.clone();
    let previous = scroll.offset();
    window.defer(cx, move |window, _| {
        if scroll.offset() != previous {
            return;
        }
        let y = (previous.y + delta).clamp(-scroll.max_offset().y, px(0.));
        scroll.set_offset(point(previous.x, y));
        window.refresh();
    });
}

pub const SERIES_CONTEXT: &str = "RewriteSeries";

fn series_keys() -> SharedString {
    format!(
        "Up and Down select a commit pair. {} inspects its rewritten files, or the original's where it has no rewritten commit.",
        shortcuts::ENTER
    )
    .into()
}

pub const READING: &str = "Reading captured local history…";
pub const READING_FILES: &str = "Reading changed files…";
pub const READING_PREVIEW: &str = "Reading preview…";

fn failed_sentence(object: &str, words: &str) -> String {
    format!("Couldn't download {object}: {words}")
}

const LINE_LEAST: &str = "Downloading…";
pub const READING_ROW: &str = "Reading…";
pub const PREVIEW_UNAVAILABLE: &str = "Preview unavailable";
pub const FILES_UNAVAILABLE: &str = "Changed files unavailable";
pub(crate) const FILES_FAILURE_MOST: f32 = 200.;
pub const NO_FILE_TO_PREVIEW: &str = "No file to preview: the changed files could not be read.";
pub const NO_FILES: &str = "This commit has no changed files.";
pub const CHOOSE_FILE: &str = "Select a file to inspect its captured commit bytes.";
pub const NO_TEXT: &str = "This file's preview has no patch or source.";
pub const NO_DIAGRAMS: &str = "This file has no Mermaid diagrams.";
pub const LINKED: &str = "This file is stored as a link, which Diagrams never follows.";
pub const NO_LFS_OBJECT: &str =
    "This file's Git LFS object is not in the local store. No download was attempted.";
pub const NO_LFS_TEXT: &str = "This file's Git LFS object can't be shown as text.";
pub const NOT_DIAGRAMS: &str = "Diagrams shows Mermaid files and the Mermaid diagrams in Markdown.";

pub const TEXT_MODES: [(&str, &str); 4] = [
    ("Patch", "series-text-mode-0"),
    ("Before source", "series-text-mode-1"),
    ("After source", "series-text-mode-2"),
    ("Diagrams", "series-text-mode-3"),
];

pub const NO_COMMITS: &str = "The captured series has no commits to compare.";
pub const CHECKING: &str = "Checking the publication destination. Cancel remote check stops it.";

fn refusing(control: Button, id: &'static str, refused: Option<SharedString>) -> impl IntoElement {
    let disabled = refused.is_some();
    described(control.disabled(disabled), id, refused)
}

fn described(control: Button, id: &'static str, reason: Option<SharedString>) -> impl IntoElement {
    control
        .when_some(reason, |control, reason| {
            let control = Described(control).aria_description(reason.clone()).0;
            waiting_tooltip(control, id, reason.to_string())
        })
        .node_recorded()
}

pub const UNREVIEWABLE: &str = "Series not reviewable";
pub const EDIT_COMMITS: &str = "Edit local commits…";
pub const NOT_SHOWN: &str = "Return to this review's repository first";

struct Empty {
    title: Option<&'static str>,
    line: SharedString,
    description: SharedString,
    uncaptured: bool,
}

fn action_row(
    pending: bool,
    observe: impl Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) + 'static,
) -> impl Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) + 'static {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = pending;
    move |bounds, window, cx| {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(first) = bounds.first() {
            painted_actions::record(first.top(), pending);
        }
        observe(bounds, window, cx)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub mod painted_actions {
    use super::*;

    thread_local! {
        static TOPS: std::cell::RefCell<Option<Vec<(Pixels, bool)>>> =
            const { std::cell::RefCell::new(None) };
    }

    pub fn watch() {
        TOPS.with_borrow_mut(|tops| *tops = Some(Vec::new()));
    }

    pub fn take() -> Vec<(Pixels, bool)> {
        TOPS.with_borrow_mut(|tops| tops.take().unwrap_or_default())
    }

    pub fn record(top: Pixels, pending: bool) {
        TOPS.with_borrow_mut(|tops| {
            if let Some(tops) = tops {
                tops.push((top, pending));
            }
        });
    }
}

struct Described(Button);

impl InteractiveElement for Described {
    fn interactivity(&mut self) -> &mut gpui::Interactivity {
        self.0.interactivity()
    }
}

impl StatefulInteractiveElement for Described {}

pub struct FailureBox<'a> {
    pub id: &'static str,
    pub scrollbar: &'static str,
    pub label: &'static str,
    pub scroll: &'a ScrollHandle,
    pub rest: &'a Rc<Cell<Pixels>>,
    pub focus: &'a FocusHandle,
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static ENDED_LINE_COLOR: Cell<Option<Hsla>> = const { Cell::new(None) };
}

pub(crate) struct ReviewDownload {
    file: FileChange,
    commit: Option<String>,
    side: usize,
    pub(crate) failure: Option<SharedString>,
    seen: Cell<bool>,
    footer_widest: lfs_download::FooterWidest,
    cancelled: bool,
}

enum EndedLine {
    Downloaded(SharedString),
    Cancelled(SharedString),
}

impl ReviewDownload {
    fn object(&self) -> String {
        format!(
            "{}'s {} object",
            self.file.path().display(),
            ["Before", "After"][self.side]
        )
    }

    fn cancel(&self, status: &crate::host::LfsDownloadHostStatus) -> lfs_download::RunningCancel {
        status.running_cancel(&self.object())
    }
}

pub struct SeriesBrowser {
    host: Rc<dyn RecoveryHost>,
    pub repo: GitRepository,
    pub metadata: SerialExecutor,
    pub worker: Box<dyn ReviewWorker>,
    control: OperationControl,
    pub network_control: Option<OperationControl>,
    pub generation: u64,
    pub showing: system_preview::Showing,
    task: Option<Task<()>>,
    pub review: Option<Arc<RewriteReview>>,
    pub selected: usize,
    pub focus: FocusHandle,
    pub back: FocusHandle,
    pub(crate) rows_scroll: UniformListScrollHandle,
    rows_scroll_rest: Rc<Cell<Pixels>>,
    rows_layout: Option<(usize, Pixels)>,
    pub(crate) files_scroll: UniformListScrollHandle,
    pub(crate) files_scroll_rest: Rc<Cell<Pixels>>,
    pub inspecting: bool,
    pub inspected: Option<String>,
    pub(crate) messages: Option<[Option<Entity<EditorState>>; 2]>,
    pub notice: Option<String>,
    pub inspect_label: String,
    pub files: Vec<FileChange>,
    pub selected_file: Option<usize>,
    pub content: Option<Arc<ReviewContent>>,
    pub(crate) editor: Option<Entity<EditorState>>,
    pub(crate) decoration: Option<PatchDecorations>,
    pub(crate) patch: Option<Entity<diff_view::DiffView>>,
    pub text_mode: usize,
    pub pending: bool,
    empty_height: Rc<Cell<Pixels>>,
    preview_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub preview_error: Option<String>,
    pub failure_scroll: ScrollHandle,
    failure_scroll_rest: Rc<Cell<Pixels>>,
    pub failure_focus: FocusHandle,
    lfs_failure_line: lfs_download::FailureLine,
    pub(crate) lfs_download: Option<ReviewDownload>,
    pub(crate) asking: Option<ReviewDownload>,
    pub download_focus: [FocusHandle; 2],
    pub download_cancel: FocusHandle,
    ended_line: Option<(EndedLine, Task<()>)>,
    pub files_error: Option<String>,
    pub files_failure_scroll: ScrollHandle,
    files_failure_scroll_rest: Rc<Cell<Pixels>>,
    pub files_failure_focus: FocusHandle,
    error_scroll: NestedScroll,
    line_revealed: Rc<Cell<Option<usize>>>,
    pub network_pending: bool,
    pub error: Option<String>,
    pub remote: Entity<InputState>,
    pub remote_branch: Entity<InputState>,
    pub publication: Option<gitturtle_core::LeasedPublishPlan>,
    _subscriptions: Vec<Subscription>,
    pub closed: bool,
    pub body: FocusReveal,
}

impl Drop for SeriesBrowser {
    fn drop(&mut self) {
        self.control.cancel();
        self.worker.cancel();
        if let Some(control) = &self.network_control {
            control.cancel();
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl SeriesBrowser {
    pub fn drain_metadata(&self) {
        self.metadata.drain();
    }

    pub fn hold_metadata(&self) -> gitturtle_ui::operations::Held {
        self.metadata.hold()
    }

    pub fn invoke_select(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.select(row, window, cx);
    }

    pub fn invoke_inspect(&mut self, original: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.inspect(original, window, cx);
    }

    pub fn invoke_inspect_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.inspect_selected(window, cx);
    }

    pub fn invoke_inspect_messages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.inspect_messages(window, cx);
    }

    pub fn invoke_file(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.file(index, window, cx);
    }

    pub fn invoke_load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load(window, cx);
    }

    pub fn invoke_check_remote(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.check_remote(window, cx);
    }

    pub fn invoke_clear_content(&mut self) {
        self.clear_content();
    }

    pub fn invoke_prepare_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.prepare_editor(window, cx);
    }

    pub fn invoke_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close(window, cx);
    }

    pub fn invoke_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.back(window, cx);
    }

    pub fn invoke_follow_download(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.follow_download(window, cx);
    }

    pub fn set_review_for_test(&mut self, review: RewriteReview, window: &Window, cx: &App) {
        self.list(review, window, cx);
    }

    pub fn preview_retained_bytes_for_test(&self) -> usize {
        self.preview_retained_bytes()
    }

    pub fn message_editors(&self) -> Option<&[Option<Entity<EditorState>>; 2]> {
        self.messages.as_ref()
    }

    pub fn failure_scroll_offset(&self) -> Pixels {
        self.failure_scroll.offset().y
    }

    pub fn files_failure_scroll_offset(&self) -> Pixels {
        self.files_failure_scroll.offset().y
    }

    pub fn has_asking(&self) -> bool {
        self.asking.is_some()
    }

    pub fn has_lfs_download(&self) -> bool {
        self.lfs_download.is_some()
    }
}

impl SeriesBrowser {
    pub fn new(
        host: Rc<dyn RecoveryHost>,
        repo: GitRepository,
        remote: String,
        branch: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let worker = host.new_worker(cx);
        let mut this = Self {
            host: Rc::clone(&host),
            repo,
            metadata: SerialExecutor::new("rewrite-series-review"),
            worker,
            control: OperationControl::default(),
            network_control: None,
            generation: 0,
            showing: system_preview::Showing::next(),
            task: None,
            review: None,
            selected: 0,
            focus: cx.focus_handle().tab_stop(true),
            back: cx.focus_handle().tab_stop(true),
            rows_scroll: UniformListScrollHandle::new(),
            rows_scroll_rest: Default::default(),
            rows_layout: None,
            files_scroll: UniformListScrollHandle::new(),
            files_scroll_rest: Default::default(),
            inspecting: false,
            inspected: None,
            messages: None,
            notice: None,
            inspect_label: String::new(),
            files: vec![],
            selected_file: None,
            content: None,
            editor: None,
            decoration: None,
            patch: None,
            text_mode: 0,
            pending: false,
            empty_height: Default::default(),
            preview_bounds: Default::default(),
            preview_error: None,
            failure_scroll: ScrollHandle::new(),
            failure_scroll_rest: Default::default(),
            failure_focus: cx.focus_handle(),
            lfs_failure_line: lfs_download::FailureLine::new("series-lfs-failure", cx),
            lfs_download: None,
            asking: None,
            download_focus: [cx.focus_handle(), cx.focus_handle()],
            download_cancel: cx.focus_handle(),
            ended_line: None,
            files_error: None,
            files_failure_scroll: ScrollHandle::new(),
            files_failure_scroll_rest: Default::default(),
            files_failure_focus: cx.focus_handle(),
            error_scroll: NestedScroll::default(),
            line_revealed: Default::default(),
            network_pending: false,
            error: None,
            remote: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(remote)
                    .placeholder("Named remote")
            }),
            remote_branch: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(branch)
                    .placeholder("Remote branch")
            }),
            publication: None,
            _subscriptions: vec![],
            closed: false,
            body: FocusReveal::new(Trigger::Keyboard),
        };
        for input in [this.remote.clone(), this.remote_branch.clone()] {
            this._subscriptions
                .push(cx.subscribe_in(&input, window, |this, _, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        if this.publication.take().is_some() {
                            this.notice = Some(
                                "Destination changed. Check the named remote branch again before publishing."
                                    .into(),
                            );
                        }
                        cx.notify();
                    }
                }));
        }
        if let Some(sub) = host.observe_lfs_downloads(cx.entity().downgrade(), window, cx) {
            this._subscriptions.push(sub);
        }
        let (release_host, me) = (host, lfs_download::Asker::Review(cx.entity_id()));
        cx.on_release(move |_, cx| {
            release_host.lfs_download_left(me, cx);
        })
        .detach();
        this.load(window, cx);
        this
    }

    pub fn follow_download(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let me = lfs_download::Asker::Review(cx.entity_id());
        let status = self.host.lfs_download_status(me, cx);
        if status.running_for_asker
            && let Some(asking) = self.asking.take()
        {
            self.lfs_download = Some(asking);
        }
        let drawn = self
            .lfs_download
            .as_ref()
            .is_some_and(|asked| self.row_draws(asked));
        let away = if self.inspecting {
            self.back.clone()
        } else {
            self.focus.clone()
        };
        let current = self.current(cx);
        let Some(asked) = self
            .lfs_download
            .as_mut()
            .filter(|asked| asked.failure.is_none())
        else {
            return;
        };
        if status.running_for_asker {
            asked.cancelled |= status.cancelling;
            if status.operation_shown.is_some()
                && drawn
                && self.download_focus[asked.side].is_focused(window)
            {
                self.download_cancel.focus(window, cx);
            }
            return;
        }
        let cancel_focused = self.download_cancel.is_focused(window);
        match status.ended.flatten() {
            Some(words) if !asked.cancelled => {
                asked.failure = Some(words.clone());
                if cancel_focused && drawn {
                    self.download_focus[asked.side].focus(window, cx);
                } else if cancel_focused {
                    away.focus(window, cx);
                }
                let said = if drawn {
                    words.to_string()
                } else {
                    failed_sentence(&asked.object(), &words)
                };
                let _ = copy_feedback::alert(
                    window,
                    cx,
                    native_accessibility::bounded_accessible_text(said),
                );
                cx.notify();
            }
            Some(_) => {
                let Some(asked) = self.lfs_download.take() else {
                    return;
                };
                if cancel_focused && drawn {
                    self.download_focus[asked.side].focus(window, cx);
                } else if cancel_focused {
                    away.focus(window, cx);
                }
                if current {
                    let said: SharedString =
                        format!("Cancelled download of {}", asked.object()).into();
                    copy_feedback::announce(window, cx, said.clone());
                    if !drawn {
                        self.say_ended(EndedLine::Cancelled(said), cx);
                    }
                }
                cx.notify();
            }
            None => {
                let Some(asked) = self.lfs_download.take() else {
                    return;
                };
                let held = cancel_focused || self.download_focus[asked.side].is_focused(window);
                let shown = self.shows(&asked);
                if let Some(index) = shown.filter(|_| self.current(cx)) {
                    if held {
                        self.body.focus("series-file-preview", cx).focus(window, cx);
                    }
                    copy_feedback::announce(
                        window,
                        cx,
                        format!(
                            "Downloaded {}'s {} object",
                            asked.file.path().display(),
                            ["Before", "After"][asked.side]
                        ),
                    );
                    self.file(index, window, cx);
                } else if current {
                    if cancel_focused {
                        away.focus(window, cx);
                    }
                    let said: SharedString = format!("Downloaded {}", asked.object()).into();
                    copy_feedback::announce(window, cx, said.clone());
                    self.say_ended(EndedLine::Downloaded(said), cx);
                }
            }
        }
    }

    fn say_ended(&mut self, line: EndedLine, cx: &mut Context<Self>) {
        let ends = cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(copy_feedback::RESTORE_AFTER)
                .await;
            let _ = this.update(cx, |this, cx| {
                this.ended_line = None;
                cx.notify();
            });
        });
        self.ended_line = Some((line, ends));
        cx.notify();
    }

    fn shows(&self, asked: &ReviewDownload) -> Option<usize> {
        if !self.inspecting || self.inspected != asked.commit {
            return None;
        }
        self.selected_file
            .filter(|index| self.files.get(*index) == Some(&asked.file))
    }

    fn row_draws(&self, asked: &ReviewDownload) -> bool {
        let Some(index) = self.shows(asked) else {
            return false;
        };
        self.messages.is_none()
            && self.content.as_deref().is_some_and(|content| {
                preview_targets(content, &self.files[index])
                    .iter()
                    .any(|(side, _)| *side == asked.side)
            })
    }

    fn row_says(&self, asked: &ReviewDownload) -> bool {
        self.row_draws(asked)
            || (self.shows(asked).is_some() && self.messages.is_none() && self.reading_preview())
    }

    pub fn footer_line(
        &self,
        view: WeakEntity<Self>,
        width: Pixels,
        window: &Window,
        cx: &App,
    ) -> Option<AnyElement> {
        if let Some((ended, _)) = &self.ended_line {
            let (id, said, check) = match ended {
                EndedLine::Downloaded(said) => ("series-download-done", said, true),
                EndedLine::Cancelled(said) => ("series-download-cancelled", said, false),
            };
            let words = native_accessibility::text(id, said.clone())
                .min_w_0()
                .truncate()
                .text_size(appearance::ui_text(12.));
            #[cfg(any(test, feature = "test-support"))]
            let words = words.child(
                gpui::canvas(
                    |_, window, _| ENDED_LINE_COLOR.set(Some(window.text_style().color)),
                    |_, _, _, _| {},
                )
                .absolute()
                .size_0(),
            );
            return Some(
                div()
                    .debug_selector(move || id.into())
                    .size_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .when(check, |line| {
                        line.child(div().flex_none().child(control_icon("check")))
                    })
                    .child(words)
                    .into_any_element(),
            );
        }
        let asked = self
            .lfs_download
            .as_ref()
            .filter(|asked| !asked.seen.get())?;
        if self.row_says(asked) {
            return None;
        }
        if let Some(words) = &asked.failure {
            let said: SharedString = failed_sentence(&asked.object(), words).into();
            let whole = said.clone();
            return Some(
                div()
                    .debug_selector(|| "series-download-status".into())
                    .size_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .child(
                        native_accessibility::text("series-download-failure", said)
                            .debug_selector(|| "series-download-failure".into())
                            .min_w_0()
                            .truncate()
                            .text_size(appearance::ui_text(12.))
                            .text_color(rgb(appearance::labels(cx).warning))
                            .tooltip(move |window, cx| {
                                Tooltip::new(whole.clone()).build(window, cx)
                            }),
                    )
                    .into_any_element(),
            );
        }
        let me = lfs_download::Asker::Review(view.entity_id());
        let status = self.host.lfs_download_status(me, cx);
        if !status.running_for_asker {
            return None;
        }
        status.operation_shown?;
        let name = format!("Downloading {}", asked.object());
        let progress = status.operation_progress.as_ref().map_or_else(
            || SharedString::from(name.clone()),
            |progress| SharedString::from(format!("{name} · {progress}")),
        );
        let running = asked.cancel(&status);
        let object = asked.object();
        let form = lfs_download::line_cancel_form(LINE_LEAST, width, window);
        let room =
            lfs_download::footer_progress_room(&name, &asked.footer_widest, width, form, window);
        let line = div()
            .id("series-download-line")
            .role(Role::Group)
            .aria_label(name);
        #[cfg(any(test, feature = "test-support"))]
        native_accessibility::written::built(&line);
        Some(
            line.debug_selector(|| "series-download-status".into())
                .size_full()
                .min_w_0()
                .flex()
                .items_center()
                .child(lfs_download::running_form(
                    progress,
                    room,
                    (
                        &self.download_cancel,
                        Rc::new(move |window, cx| {
                            Self::cancel_download(&view, &object, window, cx)
                        }),
                    ),
                    running,
                    form,
                    window,
                    cx,
                ))
                .into_any_element(),
        )
    }

    fn cancel_download(view: &WeakEntity<Self>, object: &str, window: &mut Window, cx: &mut App) {
        let Some(view) = view.upgrade() else {
            return;
        };
        let me = lfs_download::Asker::Review(view.entity_id());
        let (host, named) = {
            let browser = view.read(cx);
            let named = browser
                .lfs_download
                .as_ref()
                .is_some_and(|asked| asked.failure.is_none() && asked.object() == object);
            (Rc::clone(&browser.host), named)
        };
        if named {
            host.cancel_lfs_download_operation(me, window, cx);
        }
    }

    fn current(&self, cx: &App) -> bool {
        !self.closed && self.host.is_current_repository(Some(self.repo.path()), cx)
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.closed {
            return;
        }
        self.closed = true;
        self.cancel_read();
        if let Some(control) = &self.network_control {
            control.cancel();
        }
        window.close_dialog(cx);
        let me = lfs_download::Asker::Review(cx.entity_id());
        self.host.lfs_download_left(me, cx);
        self.host.focus_workspace(window, cx);
        window.refresh();
    }

    pub(crate) fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.inspecting {
            self.inspecting = false;
            self.cancel_read();
            self.focus.focus(window, cx);
            cx.notify();
        } else {
            self.close(window, cx);
        }
    }

    fn cancel_read(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.control.cancel();
        self.worker.cancel();
        self.task = None;
        self.pending = false;
    }

    pub(crate) fn clear_content(&mut self) {
        self.showing = system_preview::Showing::next();
        self.content = None;
        self.editor = None;
        self.decoration = None;
        self.patch = None;
        self.selected_file = None;
        self.preview_error = None;
        if self
            .lfs_download
            .as_ref()
            .is_some_and(|asked| asked.failure.is_some() && asked.seen.get())
        {
            self.lfs_download = None;
        }
        self.failure_scroll = ScrollHandle::new();
        self.files_error = None;
        self.files_failure_scroll = ScrollHandle::new();
    }

    fn opener(&self, cx: &App) -> system_preview::Opener {
        let ring = self.host.focus_ring(cx).unwrap_or_default();
        let (body, room) = (self.body.scroll().clone(), appearance::button_ring_room(cx));
        let revealed = Rc::clone(&self.line_revealed);
        system_preview::Opener::new(self.host.preview_host(cx), self.showing)
            .ringed_by(ring)
            .on_line(move |answer, line, window, cx| {
                if revealed.replace(Some(answer)) != Some(answer) {
                    reveal_whole(&body, line, room, window, cx);
                }
            })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn preview_retained_bytes(&self) -> usize {
        self.content
            .as_ref()
            .map_or(0, |content| content.bytes().saturating_mul(4))
            + self
                .decoration
                .as_ref()
                .map_or(0, PatchDecorations::retained_bytes)
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_read();
        self.clear_content();
        self.review = None;
        self.publication = None;
        self.notice = None;
        self.error = None;
        self.pending = true;
        self.control = OperationControl::default();
        let generation = self.generation;
        let repo = self.repo.clone();
        let response = self
            .metadata
            .submit_controlled(self.control.clone(), move || {
                let Some(capture) = recovery_drafts::latest_rewrite(repo.path())? else {
                    return Ok(None);
                };
                repo.rewrite_review(&capture.base, &capture.original, &capture.branch)
                    .map(Some)
            });
        self.task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = response
                .await
                .unwrap_or_else(|_| Err(anyhow::anyhow!("Series review ended without a result")));
            let _ = this.update_in(cx, |this, window, cx| {
                if this.generation != generation || !this.current(cx) {
                    return;
                }
                this.pending = false;
                this.task = None;
                match result {
                    Ok(Some(review)) => {
                        this.list(review, window, cx);
                        this.focus.focus(window, cx);
                    }
                    Ok(None) => {}
                    Err(error) => this.error = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        }));
    }

    fn empty_reason(&self) -> Empty {
        let (title, line): (Option<&'static str>, SharedString) = if self.pending {
            (None, READING.into())
        } else if self.review.is_some() {
            (None, NO_COMMITS.into())
        } else if let Some(error) = &self.error {
            (Some(UNREVIEWABLE), error.clone().into())
        } else {
            (None, recovery_drafts::NO_CAPTURE.into())
        };
        let description =
            title.map_or_else(|| line.clone(), |title| format!("{title}. {line}").into());
        Empty {
            title,
            line,
            description,
            uncaptured: !self.pending && self.review.is_none() && self.error.is_none(),
        }
    }

    fn reading_files(&self) -> bool {
        self.inspecting && self.messages.is_none() && self.pending && self.selected_file.is_none()
    }

    pub(crate) fn reading_preview(&self) -> bool {
        self.inspecting && self.pending && self.selected_file.is_some()
    }

    fn modes_refusal(&self) -> Option<SharedString> {
        match self.content.as_deref() {
            Some(ReviewContent::Text { .. }) => None,
            Some(ReviewContent::Notice(notice)) => Some(notice.clone().into()),
            Some(_) => Some(NO_TEXT.into()),
            None if self.reading_preview() => Some(READING_PREVIEW.into()),
            None => match self.preview_error.as_ref().or(self.files_error.as_ref()) {
                Some(error) => Some(error.clone().into()),
                None if self.selected_file.is_some() => Some(NO_TEXT.into()),
                None => Some(CHOOSE_FILE.into()),
            },
        }
    }

    fn diagrams_refusal(&self) -> Option<SharedString> {
        match self.content.as_deref() {
            Some(ReviewContent::Text {
                diagrams: Some(_), ..
            }) => None,
            Some(ReviewContent::Text {
                old,
                new,
                lfs_missing,
                ..
            }) => Some(self.no_diagrams(old, new, *lfs_missing).into()),
            Some(ReviewContent::Images { .. } | ReviewContent::Rich(_)) => {
                Some(NOT_DIAGRAMS.into())
            }
            _ => self.modes_refusal(),
        }
    }

    fn no_diagrams(&self, old: &str, new: &str, lfs_missing: [bool; 2]) -> &'static str {
        let Some(file) = self.selected_file.and_then(|index| self.files.get(index)) else {
            return NOT_DIAGRAMS;
        };
        let (path, mode, text, missing) = if file.new_path.is_some() {
            (
                file.new_path.as_deref(),
                file.new_mode.as_str(),
                new,
                lfs_missing[1],
            )
        } else {
            (
                file.old_path.as_deref(),
                file.old_mode.as_str(),
                old,
                lfs_missing[0],
            )
        };
        let mermaid = path
            .and_then(|path| path.extension())
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| {
                extension.eq_ignore_ascii_case("mmd") || extension.eq_ignore_ascii_case("mermaid")
            });
        if !mermaid {
            return NOT_DIAGRAMS;
        }
        match rich_preview::Literal::of(mode, text) {
            Some(rich_preview::Literal::Link) => LINKED,
            Some(rich_preview::Literal::LfsPointer) if missing => NO_LFS_OBJECT,
            Some(rich_preview::Literal::LfsPointer) => NO_LFS_TEXT,
            None => NO_DIAGRAMS,
        }
    }

    fn edit_refusal(&self, window: &Window, cx: &App) -> Option<(SharedString, bool)> {
        self.host.edit_commits_refusal(self.repo.path(), window, cx)
    }

    fn edit_commits(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let refusal = self.edit_refusal(window, cx);
        let dimmed = refusal.as_ref().is_some_and(|(_, dimmed)| *dimmed);
        let refused = refusal.is_some();
        let action = control_refusing(
            empty_state::action("series-edit-commits", EDIT_COMMITS, "")
                .track_focus(&self.body.focus("series-edit-commits", cx))
                .on_click(cx.listener(|this, _, window, cx| {
                    if this.edit_refusal(window, cx).is_some() {
                        return;
                    }
                    let host = Rc::clone(&this.host);
                    this.close(window, cx);
                    host.open_interactive_rebase(window, cx);
                })),
            || "series-edit-commits".into(),
            refused,
            dimmed,
        );
        described(
            action,
            "series-edit-commits",
            refusal.map(|(reason, _)| reason),
        )
    }

    fn refusals(
        &self,
        empty: Option<&SharedString>,
        selected: Option<&gitturtle_core::SeriesRow>,
    ) -> [Option<SharedString>; 5] {
        let side = |missing: bool, why: &'static str| {
            empty
                .cloned()
                .or_else(|| missing.then(|| SharedString::from(why)))
        };
        let checking = self.network_pending.then(|| SharedString::from(CHECKING));
        [
            empty.cloned(),
            side(
                selected.is_some_and(|row| row.original.is_none()),
                "No original commit matches this one. Inspect rewritten files shows it.",
            ),
            side(
                selected.is_some_and(|row| row.rewritten.is_none()),
                "No rewritten commit matches this one. Inspect original files shows it.",
            ),
            empty.cloned().or_else(|| checking.clone()),
            if self.pending {
                Some(READING.into())
            } else {
                checking
            },
        ]
    }

    pub(crate) fn select(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .review
            .as_ref()
            .is_none_or(|review| row >= review.rows.len())
        {
            return;
        }
        self.selected = row;
        self.focus.focus(window, cx);
        self.keep_row_whole(row, window, cx);
        cx.notify();
    }

    fn keep_row_whole(&self, row: usize, window: &Window, cx: &App) {
        let rows = self.review.as_ref().map_or(0, |review| review.rows.len());
        let shown = rows_shown(rows, window, cx);
        let height = f32::from(series_row_height(window));
        let scroll = self.rows_scroll.0.borrow().base_handle.clone();
        let offset = scroll.offset();
        let top = (-f32::from(offset.y) / height).round() * height;
        let least = row.saturating_sub(shown - 1) as f32 * height;
        let most = row as f32 * height;
        let reach = rows.saturating_sub(shown) as f32 * height;
        let top = top.clamp(least, most).clamp(0., reach);
        scroll.set_offset(point(offset.x, px(-top)));
    }

    fn follow_rows(&mut self, shown: usize, height: Pixels, window: &Window, cx: &App) {
        let Some((was_shown, was_height)) = self.rows_layout.replace((shown, height)) else {
            return;
        };
        if (was_shown, was_height) == (shown, height) {
            return;
        }
        if was_height != height && was_height > Pixels::ZERO {
            let scroll = self.rows_scroll.0.borrow().base_handle.clone();
            let offset = scroll.offset();
            let rows = f32::from(offset.y) / f32::from(was_height);
            scroll.set_offset(point(offset.x, height * rows));
        }
        self.keep_row_whole(self.selected, window, cx);
    }

    pub fn list(&mut self, review: RewriteReview, window: &Window, cx: &App) {
        self.review = Some(Arc::new(review));
        self.selected = 0;
        self.keep_row_whole(0, window, cx);
    }

    pub(crate) fn inspect(&mut self, original: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(review) = &self.review else {
            return;
        };
        let Some(row) = review.rows.get(self.selected) else {
            return;
        };
        let commit = if original {
            row.original.map(|index| &review.original[index].commit)
        } else {
            row.rewritten.map(|index| &review.rewritten[index].commit)
        };
        let Some(commit) = commit else {
            return;
        };
        let oid = commit.oid.clone();
        self.inspected = Some(oid.clone());
        self.inspect_label = format!(
            "{} {} · {}",
            if original { "Original" } else { "Rewritten" },
            short_oid(&oid),
            commit.subject
        );
        self.cancel_read();
        self.clear_content();
        self.inspecting = true;
        self.back.focus(window, cx);
        self.messages = None;
        self.files.clear();
        self.error = None;
        self.pending = true;
        let generation = self.generation;
        let response = self.worker.submit_changes(self.repo.clone(), oid, 0);
        self.task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = response.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.generation != generation || !this.current(cx) || !this.inspecting {
                    return;
                }
                this.pending = false;
                this.task = None;
                let failed = match result {
                    Ok(Ok(files)) => {
                        this.files = files;
                        this.files_scroll.scroll_to_item(0, ScrollStrategy::Top);
                        None
                    }
                    Ok(Err(error)) => Some(format!("{error:#}")),
                    _ => Some(
                        "Changed-file read was interrupted. Return to the series and select the commit again."
                            .to_owned(),
                    ),
                };
                if let Some(error) = failed {
                    let _ = copy_feedback::alert(
                        window,
                        cx,
                        native_accessibility::bounded_accessible_text(format!(
                            "{FILES_UNAVAILABLE}: {error}"
                        )),
                    );
                    this.files_error = Some(error);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn inspect_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let original = self
            .review
            .as_ref()
            .and_then(|review| review.rows.get(self.selected))
            .is_some_and(|row| row.rewritten.is_none());
        self.inspect(original, window, cx);
    }

    fn inspect_messages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(review) = &self.review else {
            return;
        };
        let Some(row) = review.rows.get(self.selected) else {
            return;
        };
        let messages = [
            row.original
                .map(|index| review.original[index].commit.message.clone()),
            row.rewritten
                .map(|index| review.rewritten[index].commit.message.clone()),
        ];
        self.cancel_read();
        self.clear_content();
        self.inspecting = true;
        self.inspected = None;
        self.back.focus(window, cx);
        self.inspect_label = "Original and rewritten commit messages".into();
        self.messages = Some(messages.map(|message| {
            message.map(|message| text::editor(&message, "text", None, window, cx))
        }));
        cx.notify();
    }

    pub fn file(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(file) = self.files.get(index).cloned() else {
            return;
        };
        self.cancel_read();
        self.clear_content();
        self.selected_file = Some(index);
        self.pending = true;
        self.error = None;
        let generation = self.generation;
        let response = self.worker.submit_preview(self.repo.clone(), file);
        self.task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = response.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.generation != generation || !this.current(cx) || !this.inspecting {
                    return;
                }
                this.pending = false;
                this.task = None;
                match result {
                    Ok(Ok(content)) => {
                        this.content = Some(content);
                        this.prepare_editor(window, cx);
                    }
                    Ok(Err(error)) => this.preview_error = Some(format!("{error:#}")),
                    _ => {
                        this.preview_error =
                            Some("File preview was interrupted. Select it again.".into())
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn preview_read_hidden(&self, window: &Window) -> bool {
        self.reading_preview()
            && self.preview_bounds.get().is_some_and(|preview| {
                let line = empty_state::block_height(1, false, window);
                preview.center().y + line / 2. > self.body.scroll().bounds().bottom()
            })
    }

    fn drawn_mode(&self) -> usize {
        match self.content.as_deref() {
            Some(ReviewContent::Text { diagrams: None, .. }) if self.text_mode == 3 => 0,
            _ => self.text_mode,
        }
    }

    pub fn prepare_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mode = self.drawn_mode();
        if mode == 3 {
            return;
        }
        let Some(ReviewContent::Text {
            patch,
            old,
            new,
            presentation,
            ..
        }) = self.content.as_deref()
        else {
            return;
        };
        let value = [patch, old, new][mode];
        let (editor, decoration) = text::editor_with_decorations(
            value,
            if mode == 0 { "diff" } else { "text" },
            (mode == 0).then_some(presentation.as_ref()),
            window,
            cx,
        );
        self.decoration = decoration;
        self.patch = (mode == 0).then(|| diff_view::new(editor.clone(), presentation, window, cx));
        self.editor = Some(editor);
    }

    pub fn check_remote(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(review) = self.review.clone() else {
            return;
        };
        if self.network_pending || !self.current(cx) {
            return;
        }
        let remote = self.remote.read(cx).value().trim().to_owned();
        let branch = self.remote_branch.read(cx).value().trim().to_owned();
        let repo = self.repo.clone();
        let form = cx.entity().downgrade();
        if let Some(started) = self
            .host
            .start_publication_check(repo, review, remote, branch, form, window, cx)
        {
            self.network_control = started.control;
            self.network_pending = true;
            self.publication = None;
            self.error = None;
        }
        cx.notify();
    }

    fn publish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(plan) = self.publication.clone() else {
            return;
        };
        if self.network_pending
            || !self.current(cx)
            || plan.remote != self.remote.read(cx).value().trim()
            || plan.remote_ref
                != format!("refs/heads/{}", self.remote_branch.read(cx).value().trim())
        {
            return;
        }
        self.close(window, cx);
        if self
            .host
            .is_current_repository(Some(plan.root.as_path()), cx)
        {
            self.host.write_command(
                WriteCommand::PublishRewrite(Arc::new(plan)),
                "Publishing rewritten branch…",
                window,
                cx,
            );
        }
    }

    pub(crate) fn text_focus(&self, cx: &App) -> Vec<FocusHandle> {
        if self.messages.is_some() {
            return Vec::new();
        }
        let mode = self.drawn_mode();
        match self.content.as_deref() {
            Some(ReviewContent::Text { .. }) if mode == 3 => Vec::new(),
            Some(ReviewContent::Text { .. }) if mode == 0 => self
                .patch
                .iter()
                .map(|patch| patch.read(cx).focus_handle(cx))
                .collect(),
            Some(ReviewContent::Text { .. }) => self
                .editor
                .iter()
                .map(|editor| editor.read(cx).focus_handle(cx))
                .collect(),
            None if self.preview_error.is_some() => vec![self.failure_focus.clone()],
            _ => Vec::new(),
        }
    }

    fn scroll_failure(scroll: &ScrollHandle, down: bool, window: &Window, cx: &mut Context<Self>) {
        let line = empty_state::block_height(1, false, window);
        let (at, end) = (-scroll.offset().y, scroll.max_offset().y.max(Pixels::ZERO));
        let to = (if down { at + line } else { at - line }).clamp(Pixels::ZERO, end);
        if to != at {
            scroll.set_offset(point(scroll.offset().x, -to));
            cx.notify();
        }
    }

    fn render_content(
        &self,
        width: Pixels,
        height: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(messages) = &self.messages {
            let ring = self.host.focus_ring(cx);
            let accent = palette(cx).accent;
            let mut edges: Vec<_> = messages
                .iter()
                .map(|editor| {
                    let focus = editor.as_ref()?.read(cx).focus_handle(cx);
                    ring.as_ref()?.edge(&focus, rgb(accent))
                })
                .collect();
            return div()
                .size_full()
                .flex()
                .gap_2()
                .children(messages.iter().enumerate().map(|(side, editor)| {
                    let edge = edges[side].take();
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .p_2()
                        .child(if side == 0 {
                            "Original message"
                        } else {
                            "Rewritten message"
                        })
                        .child(editor.as_ref().map_or_else(
                            || {
                                div()
                                    .child("Commit absent in this series")
                                    .into_any_element()
                            },
                            |editor| {
                                div()
                                    .debug_selector(move || format!("series-message-{side}"))
                                    .flex_1()
                                    .min_h_0()
                                    .relative()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        editor_find::Editor::new(editor)
                                            .readonly(true)
                                            .size_full()
                                            .aria_label(if side == 0 {
                                                "Original commit message"
                                            } else {
                                                "Rewritten commit message"
                                            }),
                                    )
                                    .children(edge)
                                    .into_any_element()
                            },
                        ))
                }))
                .into_any_element();
        }
        let mode = self.drawn_mode();
        let failure = match self.content.as_deref() {
            Some(ReviewContent::Text { lfs_failed, .. }) if mode != 3 => {
                lfs_download::side_failures_line(*lfs_failed, ["Before", "After"])
            }
            _ => None,
        };
        let body = match self.content.as_deref() {
            Some(ReviewContent::Text {
                diagrams: Some(preview),
                ..
            }) if mode == 3 => {
                rich_preview::render_comparison(preview, false, self.opener(cx), width, window, cx)
            }
            Some(ReviewContent::Text { .. }) if mode == 0 => self.patch.as_ref().map_or_else(
                || div().into_any_element(),
                |patch| patch.clone().into_any_element(),
            ),
            Some(ReviewContent::Text { .. }) => self.editor.as_ref().map_or_else(
                || div().into_any_element(),
                |editor| {
                    editor_find::Editor::new(editor)
                        .readonly(true)
                        .size_full()
                        .aria_label("Commit file source")
                        .into_any_element()
                },
            ),
            Some(ReviewContent::Rich(preview)) => {
                rich_preview::render_comparison(preview, false, self.opener(cx), width, window, cx)
            }
            Some(ReviewContent::Images { old, new }) => div()
                .size_full()
                .flex()
                .children(
                    [("Before", old), ("After", new)]
                        .into_iter()
                        .map(|(label, side)| {
                            div()
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .p_2()
                                .child(if side.animation.is_some() {
                                    format!("{label} · first frame")
                                } else {
                                    label.into()
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .min_h_0()
                                        .when_some(side.render.clone(), |element, image| {
                                            element.child(gif_playback::static_image(image))
                                        })
                                        .when(side.render.is_none(), |element| {
                                            element.child(
                                                side.message.clone().unwrap_or("Absent".into()),
                                            )
                                        }),
                                )
                        }),
                )
                .into_any_element(),
            Some(ReviewContent::Notice(message)) => {
                div().p_3().child(message.clone()).into_any_element()
            }
            None if self.reading_preview() => {
                EmptyState::new("series-preview-reading", READING_PREVIEW).pane(cx)
            }
            _ => self.preview_prompt(height, window, cx),
        };
        let ring = self.host.focus_ring(cx);
        let targets = match (
            self.content.as_deref(),
            self.selected_file.and_then(|index| self.files.get(index)),
        ) {
            (Some(content), Some(file)) => preview_targets(content, file),
            _ => Vec::new(),
        };
        let me = lfs_download::Asker::Review(cx.entity_id());
        let short = !targets.is_empty() && {
            let line = if failure.is_some() {
                empty_state::block_height(1, false, window) + appearance::ui_size(16.)
            } else {
                px(0.)
            };
            let [full, without] = [false, true].map(|short| {
                let row = lfs_download::download_row(
                    targets.clone(),
                    false,
                    failure.is_some(),
                    short,
                    width,
                    (false, false),
                    Some(lfs_download::Asked {
                        focus: self.download_focus.clone(),
                        cancel: self.download_cancel.clone(),
                        state: lfs_download::AskedState::Resting,
                        on_cancel: Rc::new(|_, _| {}),
                    }),
                    |_, _, _, _| {},
                    window,
                    cx,
                );
                measured_height(row, width, window, cx)
            });
            let device = px(1. / window.scale_factor());
            without < full && height - line - full < comparison_floor(1., window) - device / 2.
        };
        let row = (!targets.is_empty()).then(|| {
            let status = self.host.lfs_download_status(me, cx);
            let busy = (status.operation_busy, status.operation_shown.is_some());
            use lfs_download::AskedState;
            let state = match self
                .lfs_download
                .as_ref()
                .filter(|asked| self.shows(asked).is_some())
            {
                Some(ReviewDownload {
                    failure: Some(words),
                    seen,
                    side,
                    ..
                }) => {
                    seen.set(true);
                    AskedState::Failed {
                        side: *side,
                        words: words.clone(),
                    }
                }
                Some(asked) if status.running_for_asker => AskedState::Running {
                    side: asked.side,
                    progress: status.operation_shown.map(|label| {
                        status.operation_progress.as_ref().map_or_else(
                            || label.into(),
                            |progress| SharedString::from(progress.clone()),
                        )
                    }),
                    cancel: asked.cancel(&status),
                },
                _ => AskedState::Resting,
            };
            let (view, object) = (
                cx.entity().downgrade(),
                self.lfs_download
                    .as_ref()
                    .map(ReviewDownload::object)
                    .unwrap_or_default(),
            );
            let asked = lfs_download::Asked {
                focus: self.download_focus.clone(),
                cancel: self.download_cancel.clone(),
                state,
                on_cancel: Rc::new(move |window, cx| {
                    Self::cancel_download(&view, &object, window, cx)
                }),
            };
            let (view, host, chosen) = (
                cx.entity().downgrade(),
                Rc::clone(&self.host),
                (
                    self.selected_file
                        .and_then(|index| self.files.get(index))
                        .cloned(),
                    self.inspected.clone(),
                ),
            );
            lfs_download::download_row(
                targets,
                false,
                failure.is_some(),
                short,
                width,
                busy,
                Some(asked),
                move |side, target, window, cx| {
                    if !view.upgrade().is_some_and(|view| view.read(cx).current(cx)) {
                        return;
                    }
                    if !host.open_lfs_download(target, me, window, cx) {
                        return;
                    }
                    let _ = view.update(cx, |this, _| {
                        if this
                            .lfs_download
                            .as_ref()
                            .is_some_and(|asked| asked.failure.is_none())
                        {
                            return;
                        }
                        if this
                            .lfs_download
                            .as_ref()
                            .is_some_and(|kept| kept.seen.get())
                        {
                            this.lfs_download = None;
                        }
                        let (file, commit) = chosen.clone();
                        this.ended_line = None;
                        this.asking = file.map(|file| ReviewDownload {
                            file,
                            commit,
                            side,
                            failure: None,
                            cancelled: false,
                            seen: Default::default(),
                            footer_widest: Default::default(),
                        });
                    });
                },
                window,
                cx,
            )
        });
        lfs_download::above_comparison_with_row(
            &self.lfs_failure_line,
            lfs_download::comparison_key(
                self.selected_file.and_then(|index| self.files.get(index)),
            ),
            failure,
            row,
            body,
            ring.as_ref(),
            window,
            cx,
        )
    }

    fn preview_prompt(
        &self,
        height: Pixels,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(error) = &self.preview_error {
            let state = EmptyState::new("series-preview-failed", error.clone())
                .titled(Some(PREVIEW_UNAVAILABLE))
                .centred(cx)
                .w_full()
                .min_h(height);
            let box_ = FailureBox {
                id: "series-preview-failure",
                scrollbar: "series-preview-failure-scrollbar",
                label: PREVIEW_UNAVAILABLE,
                scroll: &self.failure_scroll,
                rest: &self.failure_scroll_rest,
                focus: &self.failure_focus,
            };
            return Self::failure_box(state, box_, window, cx)
                .size_full()
                .into_any_element();
        }
        let line = if self.files_error.is_some() {
            NO_FILE_TO_PREVIEW
        } else if self.files.is_empty() && !self.pending {
            NO_FILES
        } else {
            CHOOSE_FILE
        };
        EmptyState::new("series-preview-empty", line).pane(cx)
    }

    pub fn failure_box(
        failure: impl IntoElement,
        region: FailureBox<'_>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> CuedList {
        let FailureBox {
            id,
            scrollbar,
            label,
            scroll,
            rest,
            focus,
        } = region;
        let cue = ScrollCue::new(scroll, Pixels::ZERO);
        let overflows = cue.kept();
        let tracked = overflows || focus.is_focused(window);
        let keys = scroll.clone();
        let observe_scroll = scroll.clone();
        let observe_rest = Rc::clone(rest);
        cue.list(
            div()
                .on_children_prepainted(cue.observe(move |_, _, _| {
                    observe_rest.set(observe_scroll.offset().y);
                }))
                .id(id)
                .size_full()
                .overflow_y_scroll()
                .track_scroll(scroll)
                .on_scroll(chain_scroll_wheel(scroll.clone(), Rc::clone(rest)))
                .when(tracked, |element| {
                    element
                        .track_focus(&focus.clone().tab_stop(overflows))
                        .role(Role::Group)
                        .aria_label(label)
                        .on_key_down(cx.listener(move |_, event: &KeyDownEvent, window, cx| {
                            let down = match event.keystroke.key.as_str() {
                                "up" => false,
                                "down" => true,
                                _ => return,
                            };
                            Self::scroll_failure(&keys, down, window, cx);
                            cx.stop_propagation();
                        }))
                })
                .child(failure),
            scrollbar,
        )
    }

    fn row(&self, index: usize, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(review) = &self.review else {
            return div().into_any_element();
        };
        let Some(row) = review.rows.get(index) else {
            return div().into_any_element();
        };
        let p = palette(cx);
        let selected = index == self.selected;
        let label = format!(
            "{}{}{}",
            row.change.label(),
            if row.reordered { " · reordered" } else { "" },
            if row.ambiguous {
                " · inspect correspondence"
            } else {
                ""
            }
        );
        let commit_labels = [
            (row.original, &review.original, "Original"),
            (row.rewritten, &review.rewritten, "Rewritten"),
        ]
        .map(|(commit_index, commits, side)| {
            commit_index.map_or_else(
                || (format!("{side}: absent"), "—".to_owned()),
                |commit_index| {
                    let commit = &commits[commit_index].commit;
                    let text = format!(
                        "{} · {} {}",
                        commit_index + 1,
                        short_oid(&commit.oid),
                        commit.subject
                    );
                    (format!("{side}: {text}"), text)
                },
            )
        });
        div()
            .id(("series-row", index))
            .debug_selector(move || format!("series-row-{index}"))
            .role(Role::ListBoxOption)
            .aria_selected(selected)
            .when(selected, |row| row.aria_active_descendant())
            .aria_position_in_set(index)
            .aria_label(format!(
                "{label}. {}. {}",
                commit_labels[0].0, commit_labels[1].0
            ))
            .w_full()
            .min_w_0()
            .h(series_row_height(window))
            .px_3()
            .py_2()
            .flex()
            .flex_col()
            .gap_1()
            .border_b_1()
            .border_color(rgb(p.border))
            .bg(rgb(if selected { p.selected } else { p.panel }))
            .hover(|style| style.bg(rgb(p.row_hover(selected))))
            .cursor_pointer()
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .text_size(appearance::ui_text(11.))
                    .text_color(rgb(p.muted))
                    .truncate()
                    .child(label),
            )
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .gap_3()
                    .children(commit_labels.into_iter().map(|(_, text)| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(appearance::ui_text(12.))
                            .child(text)
                    })),
            )
            .on_click(cx.listener(move |this, _, window, cx| this.select(index, window, cx)))
            .into_any_element()
    }
}

impl Render for SeriesBrowser {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let cap = dialog_max_height(window);
        let room = appearance::button_ring_room(cx);
        let lead = ghost_pull(window) + room;
        self.body.reveal(window, cx);
        let [
            messages,
            original,
            rewritten,
            reload,
            check,
            stop,
            publish,
            cancel,
        ] = [
            "inspect-series-messages",
            "inspect-original-commit",
            "inspect-rewritten-commit",
            "reload-series",
            "inspect-publication-remote",
            "cancel-remote-inspection",
            "publish-reviewed-rewrite",
            "cancel-publication-review",
        ]
        .map(|id| self.body.focus(id, cx));
        let [remote, remote_branch] =
            [&self.remote, &self.remote_branch].map(|field| field.read(cx).focus_handle(cx));
        let modes: Vec<_> = (0..4usize)
            .map(|mode| self.body.focus(("series-text-mode", mode), cx))
            .collect();
        let [files_focus, preview_focus] =
            ["series-files", "series-file-preview"].map(|id| self.body.focus(id, cx));
        let ring = self.host.focus_ring(cx);
        let text_ringed = ring
            .as_ref()
            .is_some_and(|ring| self.text_focus(cx).iter().any(|focus| ring.shows(focus)));
        let files_ringed = ring.as_ref().is_some_and(|ring| {
            self.files_error.is_some() && ring.shows(&self.files_failure_focus)
        });
        let cue = ScrollCue::revealing(&self.body, room);
        let ringed = ring.as_ref().is_some_and(|ring| ring.shows(&self.focus));
        let series = cx.entity().downgrade();
        let row_count = self.review.as_ref().map_or(0, |review| review.rows.len());
        let row_height = series_row_height(window);
        let shown = rows_shown(row_count, window, cx);
        if row_count > 0 {
            self.follow_rows(shown, row_height, window, cx);
        }
        let list_height = row_height * shown as f32 + list_border(window) * 2.;
        let rows_cue = ScrollCue::new(&self.rows_scroll.0.borrow().base_handle, Pixels::ZERO);
        let gutter = ScrollCue::gutter();
        let selected = self
            .review
            .as_ref()
            .and_then(|review| review.rows.get(self.selected))
            .cloned();
        let publication_valid = self.publication.as_ref().is_some_and(|plan| {
            plan.remote == self.remote.read(cx).value().trim()
                && plan.remote_ref
                    == format!("refs/heads/{}", self.remote_branch.read(cx).value().trim())
        });
        let empty = (row_count == 0).then(|| self.empty_reason());
        let modes_refused = self.modes_refusal();
        let diagrams_refused = self.diagrams_refusal();
        let drawn_mode = self.drawn_mode();
        let [
            messages_refused,
            original_refused,
            rewritten_refused,
            check_refused,
            reload_refused,
        ] = self.refusals(
            empty.as_ref().map(|empty| &empty.description),
            selected.as_ref(),
        );
        div()
            .debug_selector(|| "rewrite-review-content".into())
            .flex()
            .flex_col()
            .min_h_0()
            .pb(room)
            .child(
                cue.list(
                    div()
                        .on_children_prepainted(cue.observe(self.body.observe()))
                        .id("rewrite-review-body")
                        .debug_selector(|| "rewrite-review-body".into())
                        .min_w_0()
                        .min_h_0()
                        .p(room)
                        .m(-room)
                        .pl(lead)
                        .ml(-lead)
                        .when(self.inspecting, |element| element.h(cap))
                        .overflow_y_scroll()
                        .track_scroll(self.body.scroll())
                        .flex()
                        .flex_col()
                        .gap_2()
                        .on_action(cx.listener(
                            |this, _: &gpui_kit::component::input::Escape, window, cx| {
                                this.back(window, cx);
                                cx.stop_propagation();
                            },
                        ))
                        .on_action(cx.listener(|this, _: &ClearSearch, window, cx| {
                            this.back(window, cx);
                            cx.stop_propagation();
                        }))
                        .when(!self.inspecting, |element| {
                            element
                                .child(
                                    div()
                                        .text_size(appearance::ui_text(12.))
                                        .text_color(rgb(p.muted))
                                        .child("Original → rewritten · unique patch fingerprints identify likely correspondence. Changed patches may match by unique subject only. Ambiguous, combined and empty commits remain explicit; inspect both sides before publishing."),
                                )
                                .when_some(self.review.as_ref(), |element, review| {
                                    element.child(
                                        div().text_size(appearance::ui_text(11.)).child(format!(
                                            "{} · original {} → rewritten {} · base {}",
                                            review.branch,
                                            short_oid(&review.original_head),
                                            short_oid(&review.rewritten_head),
                                            short_oid(&review.base)
                                        )),
                                    )
                                })
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .flex_shrink_0()
                                        .on_children_prepainted(
                                            self.body.control(self.focus.clone(), room),
                                        )
                                        .child(
                                            div()
                                                .when(row_count > 0, |list| {
                                                    let (scroll, rest) = (
                                                        self.rows_scroll.clone(),
                                                        Rc::clone(&self.rows_scroll_rest),
                                                    );
                                                    list.on_children_prepainted(rows_cue.observe(
                                                        move |_, _, _| {
                                                            rest.set(
                                                                scroll
                                                                    .0
                                                                    .borrow()
                                                                    .base_handle
                                                                    .offset()
                                                                    .y,
                                                            );
                                                        },
                                                    ))
                                                })
                                                .id("series-focus-list")
                                                .debug_selector(|| "series-focus-list".into())
                                                .w_full()
                                                .min_w_0()
                                                .map(|list| {
                                                    if empty.is_some() {
                                                        list.min_h(list_height)
                                                    } else {
                                                        list.h(list_height)
                                                    }
                                                })
                                                .flex_shrink_0()
                                                .border_1()
                                                .border_color(rgb(if ringed {
                                                    p.accent
                                                } else {
                                                    p.border
                                                }))
                                                .rounded(px(6.))
                                                .overflow_hidden()
                                                .track_focus(&self.focus)
                                                .key_context(SERIES_CONTEXT)
                                                .role(if empty.is_some() {
                                                    Role::Group
                                                } else {
                                                    Role::ListBox
                                                })
                                                .when(empty.is_none(), |list| {
                                                    list.aria_size_of_set(row_count)
                                                })
                                                .aria_label("Original and rewritten commits")
                                                .aria_description(empty.as_ref().map_or_else(
                                                    series_keys,
                                                    |empty| empty.description.clone(),
                                                ))
                                                .on_key_down(cx.listener(
                                                    |this, event: &KeyDownEvent, window, cx| {
                                                        if !this.focus.is_focused(window) {
                                                            return;
                                                        }
                                                        match event.keystroke.key.as_str() {
                                                            "up" => this.select(
                                                                this.selected.saturating_sub(1),
                                                                window,
                                                                cx,
                                                            ),
                                                            "down" => this.select(
                                                                this.selected + 1,
                                                                window,
                                                                cx,
                                                            ),
                                                            "enter"
                                                                if !event.is_held
                                                                    && gpui_kit::base::enter_press_began_on(
                                                                        &this.focus,
                                                                        window,
                                                                        cx,
                                                                    ) =>
                                                            {
                                                                this.inspect_selected(window, cx)
                                                            }
                                                            "enter" => {}
                                                            _ => return,
                                                        }
                                                        cx.stop_propagation();
                                                    },
                                                ))
                                                .map(|list| match empty {
                                                    Some(empty) => {
                                                        let line = EmptyState::new(
                                                            "series-empty",
                                                            empty.line,
                                                        )
                                                        .titled(empty.title);
                                                        let line = if empty.uncaptured {
                                                            line.action(
                                                                self.edit_commits(window, cx),
                                                            )
                                                        } else {
                                                            line
                                                        };
                                                        let kept = Rc::clone(&self.empty_height);
                                                        let record = !self.pending;
                                                        let first_read = self.pending
                                                            && self.empty_height.get()
                                                                == Pixels::ZERO;
                                                        list.child(
                                                            div()
                                                                .on_children_prepainted(
                                                                    move |bounds, _, _| {
                                                                        if record {
                                                                            kept.set(
                                                                                bounds
                                                                                    .first()
                                                                                    .map_or(
                                                                                        Pixels::ZERO,
                                                                                        |state| {
                                                                                            state
                                                                                                .size
                                                                                                .height
                                                                                        },
                                                                                    ),
                                                                            );
                                                                        }
                                                                    },
                                                                )
                                                                .child(
                                                                    div()
                                                                        .px_3()
                                                                        .py_2()
                                                                        .when(
                                                                            self.pending,
                                                                            |state| {
                                                                                state.min_h(
                                                                                    self.empty_height
                                                                                        .get(),
                                                                                )
                                                                            },
                                                                        )
                                                                        .map(|state| {
                                                                            if first_read {
                                                                                state.child(
                                                                                    div()
                                                                                        .relative()
                                                                                        .w_full()
                                                                                        .child(empty_state::block_reserve(
                                                                                            recovery_drafts::NO_CAPTURE,
                                                                                            true,
                                                                                        ))
                                                                                        .child(
                                                                                            div()
                                                                                                .absolute()
                                                                                                .top_0()
                                                                                                .left_0()
                                                                                                .w_full()
                                                                                                .child(line.block(cx)),
                                                                                        ),
                                                                                )
                                                                            } else {
                                                                                state.child(
                                                                                    line.block(cx),
                                                                                )
                                                                            }
                                                                        }),
                                                                ),
                                                        )
                                                    }
                                                    None => list.flex().flex_col().child(
                                                        uniform_list(
                                                            "rewrite-series-list",
                                                            row_count,
                                                            cx.processor(
                                                                |this,
                                                                 range: std::ops::Range<usize>,
                                                                 window,
                                                                 cx| {
                                                                    range
                                                                        .map(|index| {
                                                                            this.row(
                                                                                index, window, cx,
                                                                            )
                                                                        })
                                                                        .collect::<Vec<_>>()
                                                                },
                                                            ),
                                                        )
                                                        .flex_1()
                                                        .min_h_0()
                                                        .mr(-gutter)
                                                        .pr(gutter)
                                                        .track_scroll(&self.rows_scroll)
                                                        .on_scroll(chain_uniform_list_wheel(
                                                            self.rows_scroll.clone(),
                                                            Rc::clone(&self.rows_scroll_rest),
                                                        )),
                                                    ),
                                                })
                                                .map(|list| {
                                                    if row_count == 0 {
                                                        native_accessibility::clips_children(list)
                                                            .into_any_element()
                                                    } else {
                                                        rows_cue
                                                            .list(list, "rewrite-series-scrollbar")
                                                            .into_any_element()
                                                    }
                                                }),
                                        ),
                                )
                                .child(
                                    edge_row(window)
                                        .on_children_prepainted(action_row(
                                            self.pending,
                                            self.body.controls(
                                                vec![
                                                    Some(messages.clone()),
                                                    Some(original.clone()),
                                                    Some(rewritten.clone()),
                                                    Some(reload.clone()),
                                                ],
                                                room,
                                            ),
                                        ))
                                        .child(refusing(
                                            edge_button(
                                                "inspect-series-messages",
                                                "Review messages",
                                            )
                                            .track_focus(&messages)
                                            .debug_selector(|| "inspect-series-messages".into())
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.inspect_messages(window, cx)
                                            })),
                                            "inspect-series-messages",
                                            messages_refused,
                                        ))
                                        .child(refusing(
                                            edge_button(
                                                "inspect-original-commit",
                                                "Inspect original files",
                                            )
                                            .track_focus(&original)
                                            .debug_selector(|| "inspect-original-commit".into())
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.inspect(true, window, cx)
                                            })),
                                            "inspect-original-commit",
                                            original_refused,
                                        ))
                                        .child(refusing(
                                            edge_button(
                                                "inspect-rewritten-commit",
                                                "Inspect rewritten files",
                                            )
                                            .track_focus(&rewritten)
                                            .debug_selector(|| "inspect-rewritten-commit".into())
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.inspect(false, window, cx)
                                            })),
                                            "inspect-rewritten-commit",
                                            rewritten_refused,
                                        ))
                                        .child(refusing(
                                            edge_button("reload-series", "Refresh series")
                                                .track_focus(&reload)
                                                .debug_selector(|| "reload-series".into())
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.load(window, cx)
                                                })),
                                            "reload-series",
                                            reload_refused,
                                        )),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap_2()
                                        .on_children_prepainted(self.body.controls(
                                            vec![Some(remote), Some(remote_branch)],
                                            room,
                                        ))
                                        .child(
                                            div().w(px(150.)).child(
                                                Input::new(&self.remote)
                                                    .aria_label("Publication remote")
                                                    .disabled(self.network_pending),
                                            ),
                                        )
                                        .child(
                                            div().w(px(170.)).child(
                                                Input::new(&self.remote_branch)
                                                    .aria_label("Publication remote branch")
                                                    .disabled(self.network_pending),
                                            ),
                                        ),
                                )
                                .child(
                                    edge_row(window)
                                        .on_children_prepainted(self.body.controls(
                                            vec![Some(check.clone()), Some(stop.clone())],
                                            room,
                                        ))
                                        .child(refusing(
                                            edge_button(
                                                "inspect-publication-remote",
                                                if self.network_pending {
                                                    "Checking remote…"
                                                } else {
                                                    "Check publication destination…"
                                                },
                                            )
                                            .track_focus(&check)
                                            .debug_selector(|| "inspect-publication-remote".into())
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.check_remote(window, cx)
                                            })),
                                            "inspect-publication-remote",
                                            check_refused,
                                        ))
                                        .when(self.network_pending, |element| {
                                            element.child(
                                                edge_button(
                                                    "cancel-remote-inspection",
                                                    "Cancel remote check",
                                                )
                                                .track_focus(&stop)
                                                .debug_selector(|| "cancel-remote-inspection".into())
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    if let Some(control) = &this.network_control {
                                                        control.cancel();
                                                    }
                                                    cx.notify();
                                                })),
                                            )
                                        }),
                                )
                                .when_some(self.notice.as_ref(), |element, notice| {
                                    element.child(
                                        div()
                                            .text_size(appearance::ui_text(12.))
                                            .text_color(rgb(p.warning))
                                            .child(notice.clone()),
                                    )
                                })
                                .when_some(self.publication.as_ref(), |element, plan| {
                                    element.child(
                                        div()
                                            .p_3()
                                            .flex_shrink_0()
                                            .flex()
                                            .flex_col()
                                            .gap_2()
                                            .border_1()
                                            .border_color(rgb(p.warning))
                                            .rounded(px(6.))
                                            .child(div().text_size(appearance::ui_text(12.)).child(
                                                format!(
                                                    "Publish to {} · {}\n{}\nExpected remote: {}\nReviewed replacement: {}",
                                                    plan.remote,
                                                    plan.remote_ref,
                                                    display_remote_url(&plan.remote_url),
                                                    plan.expected_remote_oid,
                                                    plan.new_oid
                                                ),
                                            ))
                                            .child(
                                                div().text_size(appearance::ui_text(11.)).child(
                                                    "This replaces the named remote branch's history. Collaborators may need to update their local branches. The exact lease refuses intervening remote updates; failures and uncertain outcomes are never retried automatically.",
                                                ),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .gap_2()
                                                    .on_children_prepainted(self.body.controls(
                                                        vec![
                                                            Some(publish.clone()),
                                                            Some(cancel.clone()),
                                                        ],
                                                        room,
                                                    ))
                                                    .child(
                                                        button(
                                                            "publish-reviewed-rewrite",
                                                            "Publish with exact lease",
                                                            "",
                                                            true,
                                                        )
                                                        .track_focus(&publish)
                                                        .disabled(
                                                            !publication_valid
                                                                || self.network_pending,
                                                        )
                                                        .on_click(cx.listener(
                                                            |this, _, window, cx| {
                                                                this.publish(window, cx)
                                                            },
                                                        )),
                                                    )
                                                    .child(
                                                        button(
                                                            "cancel-publication-review",
                                                            "Cancel publication review",
                                                            "",
                                                            false,
                                                        )
                                                        .track_focus(&cancel)
                                                        .on_click(cx.listener(
                                                            |this, _, _, cx| {
                                                                this.publication = None;
                                                                cx.notify();
                                                            },
                                                        )),
                                                    ),
                                            ),
                                    )
                                })
                        })
                        .when(self.inspecting, |element| {
                            element
                                .child(
                                    edge_row(window)
                                        .items_center()
                                        .on_children_prepainted(
                                            self.body.controls(vec![Some(self.back.clone())], room),
                                        )
                                        .child(
                                            button(
                                                "back-rewrite-series",
                                                "Back to series",
                                                "arrow-left",
                                                false,
                                            )
                                            .track_focus(&self.back)
                                            .debug_selector(|| "back-rewrite-series".into())
                                            .flex_shrink(1.)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.back(window, cx)
                                            })),
                                        )
                                        .child(
                                            div()
                                                .debug_selector(|| "rewrite-inspect-label".into())
                                                .flex_1()
                                                .min_w_0()
                                                .text_size(appearance::ui_text(12.))
                                                .child(self.inspect_label.clone()),
                                        ),
                                )
                                .when(self.messages.is_none(), |element| {
                                    let files_control = self.body.control(files_focus.clone(), room);
                                    let (files_scroll, files_rest) = (
                                        self.files_scroll.clone(),
                                        Rc::clone(&self.files_scroll_rest),
                                    );
                                    element.child(
                                        div()
                                            .debug_selector(|| "series-files".into())
                                            .track_focus(&files_focus)
                                            .on_any_mouse_down(|_, window, _| {
                                                window.prevent_default()
                                            })
                                            .on_children_prepainted(move |bounds, window, cx| {
                                                files_rest
                                                    .set(files_scroll.0.borrow().base_handle.offset().y);
                                                files_control(bounds, window, cx);
                                            })
                                            .map(|files| {
                                                if self.files_error.is_some() {
                                                    files
                                                        .flex()
                                                        .flex_col()
                                                        .min_h(px(130.))
                                                        .max_h(px(FILES_FAILURE_MOST))
                                                } else {
                                                    files.h(px(130.))
                                                }
                                            })
                                            .flex_shrink_0()
                                            .border_1()
                                            .border_color(rgb(if files_ringed {
                                                p.accent
                                            } else {
                                                p.border
                                            }))
                                            .rounded(px(6.))
                                            .overflow_hidden()
                                            .map(|files| {
                                                if self.reading_files() {
                                                    files.child(
                                                        div().px_3().py_2().child(
                                                            EmptyState::new(
                                                                "series-files-reading",
                                                                READING_FILES,
                                                            )
                                                            .block(cx),
                                                        ),
                                                    )
                                                } else if let Some(error) = &self.files_error {
                                                    let failure = div().px_3().py_2().child(
                                                        EmptyState::new(
                                                            "series-files-failed",
                                                            error.clone(),
                                                        )
                                                        .titled(Some(FILES_UNAVAILABLE))
                                                        .block(cx),
                                                    );
                                                    let region = FailureBox {
                                                        id: "series-files-failure",
                                                        scrollbar: "series-files-failure-scrollbar",
                                                        label: FILES_UNAVAILABLE,
                                                        scroll: &self.files_failure_scroll,
                                                        rest: &self.files_failure_scroll_rest,
                                                        focus: &self.files_failure_focus,
                                                    };
                                                    files.child(
                                                        Self::failure_box(
                                                            failure, region, window, cx,
                                                        )
                                                        .flex_1()
                                                        .min_h_0()
                                                        .w_full(),
                                                    )
                                                } else {
                                                    files.child(
                                                        uniform_list(
                                                            "series-files",
                                                            self.files.len(),
                                                            cx.processor(
                                                                |this,
                                                                 range: std::ops::Range<usize>,
                                                                 window,
                                                                 cx| {
                                                                    range
                                                                        .map(|index| {
                                                                            let file = &this.files
                                                                                [index];
                                                                            let control = button(
                                                                                (
                                                                                    "series-file",
                                                                                    index,
                                                                                ),
                                                                                file.path()
                                                                                    .to_string_lossy()
                                                                                    .into_owned(),
                                                                                "",
                                                                                this.selected_file
                                                                                    == Some(index),
                                                                            )
                                                                            .flex_1()
                                                                            .min_w_0()
                                                                            .h(appearance::ui_size(
                                                                                30.,
                                                                            ))
                                                                            .on_click(cx.listener(
                                                                                move |this,
                                                                                      _,
                                                                                      window,
                                                                                      cx| {
                                                                                    this.file(
                                                                                        index,
                                                                                        window, cx,
                                                                                    )
                                                                                },
                                                                            ));
                                                                            let reading = this
                                                                                .selected_file
                                                                                == Some(index)
                                                                                && this
                                                                                    .preview_read_hidden(
                                                                                        window,
                                                                                    );
                                                                            let control = if reading {
                                                                                Described(control)
                                                                                    .aria_description(
                                                                                        SharedString::from(
                                                                                            READING_PREVIEW,
                                                                                        ),
                                                                                    )
                                                                                    .0
                                                                            } else {
                                                                                control
                                                                            };
                                                                            div()
                                                                                .w_full()
                                                                                .h(appearance::ui_size(
                                                                                    30.,
                                                                                ))
                                                                                .flex()
                                                                                .items_center()
                                                                                .gap_2()
                                                                                .child(
                                                                                    control
                                                                                        .node_recorded(),
                                                                                )
                                                                                .when(
                                                                                    reading,
                                                                                    |row| {
                                                                                        row.child(
                                                                                            div()
                                                                                                .debug_selector(|| "series-file-reading".into())
                                                                                                .flex_shrink_0()
                                                                                                .pr_2()
                                                                                                .text_size(appearance::ui_text(11.))
                                                                                                .text_color(rgb(palette(cx).muted))
                                                                                                .child(READING_ROW),
                                                                                        )
                                                                                    },
                                                                                )
                                                                                .into_any_element()
                                                                        })
                                                                        .collect::<Vec<_>>()
                                                                },
                                                            ),
                                                        )
                                                        .size_full()
                                                        .p(room)
                                                        .track_scroll(&self.files_scroll)
                                                        .on_scroll(chain_uniform_list_wheel(
                                                            self.files_scroll.clone(),
                                                            Rc::clone(&self.files_scroll_rest),
                                                        )),
                                                    )
                                                }
                                            }),
                                    )
                                })
                                .when(self.messages.is_none(), |element| {
                                    element.child(
                                        div()
                                            .flex()
                                            .flex_wrap()
                                            .gap_2()
                                            .on_children_prepainted(self.body.controls(
                                                modes.iter().cloned().map(Some).collect(),
                                                room,
                                            ))
                                            .children(TEXT_MODES.into_iter().enumerate().map(
                                                |(mode, (label, key))| {
                                                    let refused = if mode == 3 {
                                                        diagrams_refused.clone()
                                                    } else {
                                                        modes_refused.clone()
                                                    };
                                                    let active =
                                                        drawn_mode == mode && refused.is_none();
                                                    refusing(
                                                        button(
                                                            ("series-text-mode", mode),
                                                            label,
                                                            "",
                                                            active,
                                                        )
                                                        .toggled(active)
                                                        .debug_selector(move || key.into())
                                                        .track_focus(&modes[mode])
                                                        .on_click(cx.listener(
                                                            move |this, _, window, cx| {
                                                                this.text_mode = mode;
                                                                this.prepare_editor(window, cx);
                                                                cx.notify();
                                                            },
                                                        )),
                                                        key,
                                                        refused,
                                                    )
                                                },
                                            )),
                                    )
                                })
                                .child(
                                    div()
                                        .debug_selector(|| "series-file-preview".into())
                                        .track_focus(&preview_focus)
                                        .on_any_mouse_down(|_, window, _| {
                                            window.prevent_default()
                                        })
                                        .on_children_prepainted(
                                            self.body.control(preview_focus.clone(), room),
                                        )
                                        .flex_1()
                                        .min_h(appearance::ui_size(100.))
                                        .flex()
                                        .flex_col()
                                        .border_1()
                                        .border_color(rgb(if text_ringed {
                                            p.accent
                                        } else {
                                            p.border
                                        }))
                                        .overflow_hidden()
                                        .child(
                                            in_frame(move |bounds, window, cx| {
                                                series
                                                    .update(cx, |this, cx| {
                                                        this.preview_bounds.set(Some(bounds));
                                                        this.render_content(
                                                            bounds.size.width,
                                                            bounds.size.height,
                                                            window,
                                                            cx,
                                                        )
                                                    })
                                                    .unwrap_or_else(|_| div().into_any_element())
                                            })
                                            .named("rewrite-comparison"),
                                        ),
                                )
                        })
                        .when_some(
                            self.error.as_ref().filter(|_| self.review.is_some()),
                            |element, error| {
                                element.child(native_accessibility::clips_children(
                                    div()
                                        .max_h(appearance::ui_size(100.))
                                        .flex_shrink_0()
                                        .id("series-review-error")
                                        .alert(error.clone())
                                        .overflow_y_scroll()
                                        .track_scroll(&self.error_scroll.handle)
                                        .on_prepaint(self.error_scroll.observe())
                                        .on_scroll(self.error_scroll.wheel())
                                        .text_size(appearance::ui_text(12.))
                                        .text_color(rgb(p.warning))
                                        .child(error.clone()),
                                ))
                            },
                        ),
                    "rewrite-review-scrollbar",
                )
                .min_h_0(),
            )
    }
}
