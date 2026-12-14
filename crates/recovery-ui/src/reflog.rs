//! A local reflog is an expiring Git record, separate from app activity.

use crate::host::{RecoveryHost, dialog_max_height, short_oid};
use crate::tags::FieldReturn;
use gitturtle_core::{
    Commit, FileChange, GitRepository, ReflogEntry, ReflogPage, ReflogRecoveryPlan, WriteCommand,
};
use gitturtle_diff_ui::{editor_find, text};
use gitturtle_ui::{
    a11y::{self as native_accessibility, static_text},
    appearance::{self, palette},
    controls::{button, edge_button, edge_row, ghost_pull, refusing},
    copy_feedback, counted,
    empty_state::EmptyState,
    focus_reveal::{FocusReveal, Trigger},
    focus_ring,
    scroll_cue::{ScrollCue, dialog_footer},
};
use gpui_kit::{
    base::{ElementExt, Selectable as _},
    component::{
        Disableable, WindowExt as _,
        button::{Button, ButtonVariants},
        dialog::{AlertDialog, Confirm},
        input::{EditorState, Enter, Input, InputEvent, InputState},
        scroll::{Scrollbar, ScrollbarMode},
    },
    prelude::FluentBuilder,
    *,
};
use std::{collections::HashSet, rc::Rc, sync::Arc};

/// The gap the kit's dialog leaves between its body and its footer, its
/// default 16 px padding.
pub const DIALOG_FOOTER_GAP: Pixels = px(16.);

/// The text size of a changed-file row at the default interface size.
pub const FILE_ROW_TEXT: f32 = 12.;
/// A changed-file row's line height in ems.
pub const FILE_ROW_LINE: f32 = std::f32::consts::GOLDEN_RATIO;
/// The changed-file list's height bound at the default interface size.
const FILE_LIST_BOUND: f32 = 110.;
/// The opacity of the last entry's details, kept drawn while the selected
/// entry's read runs.
pub const READING_FADE: f32 = 0.8;

pub fn file_row_height() -> Pixels {
    (appearance::ui_text(FILE_ROW_TEXT) * FILE_ROW_LINE).round()
}

pub fn file_rows_shown() -> usize {
    (FILE_LIST_BOUND / (FILE_ROW_TEXT * FILE_ROW_LINE).round()).floor() as usize
}

fn changed_files(count: usize) -> String {
    counted(count, "changed file", "changed files")
}

pub const TEXT_INSET: Pixels = appearance::FIELD_TEXT_INSET;

pub(crate) const REPEAT_PAUSE: std::time::Duration = std::time::Duration::from_millis(150);

struct Repeat {
    key: String,
    _pause: Task<()>,
}

#[derive(Clone, Default)]
pub(crate) struct CutEntries(pub(crate) Rc<std::cell::RefCell<HashSet<usize>>>);

pub(crate) fn entry_button(
    index: usize,
    id: ElementId,
    text: String,
    selected: bool,
    cut: &CutEntries,
    browser: WeakEntity<ReflogBrowser>,
    p: appearance::Palette,
) -> Button {
    let shown_cut = cut.0.borrow().contains(&index);
    let record = cut.clone();
    let measured = text.clone();
    Button::new(id)
        .debug_selector(move || format!("reflog-entry-{index}"))
        .ghost()
        .w_full()
        .h_auto()
        .min_h(appearance::ui_size(36.))
        .pl(TEXT_INSET)
        .child(
            div()
                .debug_selector(move || format!("reflog-entry-text-{index}"))
                .flex_1()
                .min_w_0()
                .whitespace_nowrap()
                .text_ellipsis()
                .line_height(relative(1.))
                .child(text.clone())
                .on_prepaint(move |room, window, cx| {
                    let style = window.text_style();
                    let size = style.font_size.to_pixels(window.rem_size());
                    let run = style.to_run(measured.len());
                    let width = window
                        .text_system()
                        .shape_line(measured.into(), size, &[run], None)
                        .width();
                    let mut entries = record.0.borrow_mut();
                    let changed = if width > room.size.width {
                        entries.insert(index)
                    } else {
                        entries.remove(&index)
                    };
                    drop(entries);
                    if changed {
                        let _ = browser.update(cx, |_, cx| cx.notify());
                    }
                }),
        )
        .when(shown_cut, |entry| entry.tooltip(text.clone()))
        .accessibility_label(text)
        .selected(selected)
        .toggled(selected)
        .when(selected, |entry| {
            entry
                .bg(rgb(p.selected))
                .hover(|entry| entry.bg(rgb(p.row_hover(true))))
        })
}

fn log_keys(entries: &[ReflogEntry]) -> Vec<u64> {
    use std::hash::{Hash, Hasher};
    let mut below = std::collections::HashMap::<u64, usize>::new();
    let mut keys: Vec<u64> = entries
        .iter()
        .rev()
        .map(|entry| {
            let mut line = std::hash::DefaultHasher::new();
            (
                &entry.reference,
                &entry.previous_oid,
                &entry.oid,
                entry.timestamp,
                &entry.message,
            )
                .hash(&mut line);
            let line = line.finish();
            let count = below.entry(line).or_default();
            let mut key = std::hash::DefaultHasher::new();
            (line, *count).hash(&mut key);
            *count += 1;
            key.finish()
        })
        .collect();
    keys.reverse();
    keys
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReadPlace {
    Log,
    Entry,
    Recovery,
}

impl ReadPlace {
    fn slots<T>(self, element: Option<T>) -> (Option<T>, Option<T>, Option<T>) {
        match self {
            Self::Log => (element, None, None),
            Self::Entry => (None, element, None),
            Self::Recovery => (None, None, element),
        }
    }
}

fn reveal_landed(
    scroll: ScrollHandle,
    room: Pixels,
) -> impl FnOnce(Bounds<Pixels>, &mut Window, &mut App) + 'static {
    move |error, window, cx| {
        let drawn_at = scroll.offset().y;
        window.defer(cx, move |window, _| {
            let offset = scroll.offset();
            let view = scroll.bounds();
            let error = error + point(px(0.), offset.y - drawn_at);
            let mut by = Pixels::ZERO;
            if error.bottom() + room > view.bottom() {
                by = view.bottom() - (error.bottom() + room);
            }
            if error.top() - room + by < view.top() {
                by = view.top() - (error.top() - room);
            }
            let y = (offset.y + by).clamp(-scroll.max_offset().y, Pixels::ZERO);
            if y != offset.y {
                scroll.set_offset(point(offset.x, y));
                window.refresh();
            }
        });
    }
}

fn label(
    id: &'static str,
    value: impl Into<SharedString>,
) -> native_accessibility::StaticText<Stateful<Div>> {
    native_accessibility::text(id, value).ml(TEXT_INSET)
}

/// Configures the `AlertDialog` hosting `browser`, returning the prepared
/// dialog. Callers should focus [`ReflogBrowser::prepare_show`] after opening.
pub fn build_reflog_dialog(
    dialog: AlertDialog,
    browser: Entity<ReflogBrowser>,
    window: &mut Window,
    cx: &App,
) -> AlertDialog {
    let done = browser.clone();
    let cancel = browser.clone();
    dialog
        .title(
            native_accessibility::dialog_title("reflog-title", "Local reflog and recovery")
                .ml(TEXT_INSET),
        )
        .width(appearance::dialog_width(px(740.), window))
        .max_h(dialog_max_height(window))
        .gap(DIALOG_FOOTER_GAP - appearance::button_ring_room(cx))
        .content(move |content, _, _| content.min_h_0().child(browser.clone()))
        .footer(dialog_footer("Done", None))
        .on_ok(move |_, _, cx| {
            done.update(cx, |this, _| this.cancel());
            true
        })
        .on_cancel(move |_, _, cx| {
            cancel.update(cx, |this, _| this.cancel());
            true
        })
}

/// Marks `browser` to reveal its filter on next layout and returns the filter
/// focus handle so callers can focus it right after opening the dialog.
pub fn prepare_show_reflog(browser: &Entity<ReflogBrowser>, cx: &mut App) -> FocusHandle {
    let filter = browser.read(cx).query.read(cx).focus_handle(cx);
    browser.update(cx, |browser, _| browser.reveal_filter = true);
    filter
}

type WaitingRead = Box<dyn FnOnce(&mut ReflogBrowser, &mut Window, &mut Context<ReflogBrowser>)>;

pub struct ReflogBrowser {
    host: Rc<dyn RecoveryHost>,
    repo: GitRepository,
    reader: gitturtle_ui::operations::SerialExecutor,
    pub task: Option<Task<()>>,
    reading: bool,
    waiting: Option<WaitingRead>,
    repeat: Option<Repeat>,
    #[cfg(any(test, feature = "test-support"))]
    pub submitted: usize,
    field_return: FieldReturn,
    pub(crate) cancellation: gitturtle_core::HistoryCancellation,
    pub scope: Entity<InputState>,
    pub query: Entity<InputState>,
    pub name: Entity<InputState>,
    pub page: Option<ReflogPage>,
    keys: Vec<u64>,
    pub selected: Option<ReflogEntry>,
    pub details: Option<ReflogEntry>,
    pub commit: Option<Commit>,
    pub changes: Vec<FileChange>,
    pub message: Option<Entity<EditorState>>,
    pub content: FocusReveal,
    pub entries: FocusReveal,
    reveal_filter: bool,
    reveal_error: bool,
    pub files_scroll: ScrollHandle,
    cut_entries: CutEntries,
    pub pending: bool,
    cancel_read: focus_ring::LoadingCancel,
    pub error: Option<String>,
    #[cfg(any(test, feature = "test-support"))]
    pub superseded: Vec<Option<String>>,
    _subscriptions: Vec<Subscription>,
}

impl Drop for ReflogBrowser {
    fn drop(&mut self) {
        self.cancellation.cancel();
    }
}

#[cfg(any(test, feature = "test-support"))]
pub trait ReflogOpener: Sized + 'static {
    fn open_reflog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<ReflogBrowser>>;
}

#[cfg(any(test, feature = "test-support"))]
impl ReflogBrowser {
    pub async fn open_selected<H: ReflogOpener>(
        app: &Entity<H>,
        cx: &mut gpui_kit::VisualTestContext,
    ) -> Entity<Self> {
        let browser = cx
            .update(|window, cx| app.update(cx, |app, cx| app.open_reflog(window, cx)))
            .expect("the Reflog opens");
        let read = browser.update(cx, |this, _| this.task.take());
        read.expect("the log is read").await;
        let entry = browser.read_with(cx, |this, _| {
            let page = this.page.as_ref().expect("the log loaded");
            page.entries.first().expect("the log has an entry").clone()
        });
        cx.update(|window, cx| browser.update(cx, |this, cx| this.select(entry, window, cx)));
        let read = browser.update(cx, |this, _| this.task.take());
        read.expect("the commit is read").await;
        cx.executor().run_until_parked();
        browser
    }

    pub fn drain_reader(&self) {
        self.reader.drain();
    }

    pub fn hold_reader(&self) -> gitturtle_ui::operations::Held {
        self.reader.hold()
    }

    pub fn select_newest(browser: &Entity<Self>, cx: &mut gpui_kit::VisualTestContext) {
        let entry = browser.read_with(cx, |this, _| {
            let page = this.page.as_ref().expect("the log loaded");
            page.entries.first().expect("the log has an entry").clone()
        });
        cx.update(|window, cx| browser.update(cx, |this, cx| this.select(entry, window, cx)));
        browser.read_with(cx, |browser, _| browser.reader.drain());
        cx.executor().run_until_parked();
        assert!(
            browser.read_with(cx, |browser, _| !browser.pending
                && browser.commit.is_some()),
            "the selected entry's commit is read"
        );
        drop(browser.update(cx, |this, _| this.task.take()));
    }

    pub fn started_a_read(&self) -> bool {
        self.reader.drain();
        self.pending || self.task.is_some() || self.error.is_some()
    }

    pub fn filter_focus(&self, cx: &App) -> FocusHandle {
        self.query.read(cx).focus_handle(cx)
    }

    pub fn focused_index(&self, window: &Window, cx: &App) -> Option<usize> {
        self.focused_entry(&self.matches(cx), window, cx)
    }

    pub fn cancel_read_handle(&self) -> &FocusHandle {
        self.cancel_read.handle()
    }

    pub fn is_reading(&self) -> bool {
        self.reading
    }

    pub fn entry_focus_at(&self, index: usize, cx: &mut App) -> FocusHandle {
        let matches = self.matches(cx);
        let key = self
            .entry_keys(&matches)
            .into_iter()
            .nth(index)
            .expect("entry index");
        self.entries.focus(key, cx)
    }

    pub fn invoke_click_entry(
        &mut self,
        index: usize,
        entry: ReflogEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.click_entry(index, entry, window, cx);
    }

    pub fn invoke_select(
        &mut self,
        entry: ReflogEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select(entry, window, cx);
    }

    pub fn invoke_refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh(window, cx);
    }

    pub fn invoke_recover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.recover(window, cx);
    }

    pub fn invoke_cancel(&mut self) {
        self.cancel();
    }

    pub fn entry_focus(&self, index: usize, cx: &App) -> Option<FocusHandle> {
        let matches = self.matches(cx);
        let key = self.entry_keys(&matches).into_iter().nth(index)?;
        Some(self.entries.focus(key, cx))
    }

    pub fn matched_entries(&self, cx: &App) -> Vec<ReflogEntry> {
        self.matches(cx)
    }
}

impl ReflogBrowser {
    pub fn new(
        host: Rc<dyn RecoveryHost>,
        repo: GitRepository,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let scope = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value("HEAD")
                .placeholder("HEAD or local branch name")
        });
        let query = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Filter log by message, object ID, or selector")
        });
        let scope_subscription = cx.subscribe(&scope, |_: &mut Self, _, _: &InputEvent, cx| {
            cx.notify();
        });
        let query_subscription = cx.subscribe(&query, |_: &mut Self, _, _: &InputEvent, cx| {
            cx.notify();
        });
        Self {
            host,
            repo,
            reader: gitturtle_ui::operations::SerialExecutor::new("reflog-browser"),
            task: None,
            reading: false,
            waiting: None,
            repeat: None,
            #[cfg(any(test, feature = "test-support"))]
            submitted: 0,
            field_return: Default::default(),
            cancellation: Default::default(),
            scope,
            query,
            name: cx.new(|cx| InputState::new(window, cx).placeholder("recovery/my-commit")),
            page: None,
            keys: Vec::new(),
            selected: None,
            details: None,
            commit: None,
            changes: Vec::new(),
            message: None,
            content: FocusReveal::new(Trigger::Keyboard),
            entries: FocusReveal::new(Trigger::Keyboard),
            reveal_filter: false,
            reveal_error: false,
            files_scroll: ScrollHandle::new(),
            cut_entries: CutEntries::default(),
            pending: false,
            cancel_read: focus_ring::LoadingCancel::new(cx),
            error: None,
            #[cfg(any(test, feature = "test-support"))]
            superseded: Vec::new(),
            _subscriptions: vec![scope_subscription, query_subscription],
        }
    }

    pub fn cancel(&mut self) {
        self.cancellation.cancel();
        self.task = None;
        self.reading = false;
        self.waiting = None;
        self.pending = false;
        self.drop_kept_details();
    }

    pub(crate) fn reading_over_details(&self) -> bool {
        self.commit.is_some() && self.details.is_none()
    }

    fn drop_kept_details(&mut self) {
        if self.reading_over_details() {
            self.commit = None;
            self.message = None;
            self.changes.clear();
        }
    }

    pub(crate) fn leave_loading_row(&self, window: &mut Window, cx: &mut App) {
        let to = match self.read_place() {
            ReadPlace::Log => None,
            ReadPlace::Entry => self.selected.as_ref().and_then(|entry| {
                let matches = self.matches(cx);
                let index = matches.iter().take(100).position(|e| e == entry)?;
                let key = self.entry_keys(&matches).swap_remove(index);
                Some(self.entries.focus(key, cx))
            }),
            ReadPlace::Recovery => Some(self.content.focus("review-reflog-recovery", cx)),
        };
        let to = to.unwrap_or_else(|| self.query.read(cx).focus_handle(cx));
        self.cancel_read.release_to(&to, window, cx);
    }

    fn read_place(&self) -> ReadPlace {
        match (&self.selected, &self.details) {
            (None, _) => ReadPlace::Log,
            (Some(_), None) => ReadPlace::Entry,
            (Some(_), Some(_)) => ReadPlace::Recovery,
        }
    }

    fn focused_entry(&self, matches: &[ReflogEntry], window: &Window, cx: &App) -> Option<usize> {
        self.entry_keys(matches)
            .into_iter()
            .position(|key| self.entries.focus(key, cx).is_focused(window))
    }

    fn focus_on_commit(&self, window: &Window, cx: &mut App) -> bool {
        let review = self.content.focus("review-reflog-recovery", cx);
        let name = self.name.read(cx).focus_handle(cx);
        let message = (self.message.as_ref()).map(|message| message.read(cx).focus_handle(cx));
        [Some(review), Some(name), message]
            .into_iter()
            .flatten()
            .any(|focus| focus.contains_focused(window, cx))
    }

    fn focus_on_log(&self, window: &Window, cx: &mut App) -> bool {
        self.focused_entry(&self.matches(cx), window, cx).is_some()
            || self.content.focus("copy-reflog-oid", cx).is_focused(window)
            || self.focus_on_commit(window, cx)
    }

    fn entry_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        let matches = self.matches(cx);
        let count = matches.len().min(100);
        let Some(current) = self.focused_entry(&matches, window, cx) else {
            return;
        };
        let target = match event.keystroke.key.as_str() {
            "up" => current.saturating_sub(1),
            "down" => (current + 1).min(count - 1),
            "home" => 0,
            "end" => count - 1,
            _ => return,
        };
        cx.stop_propagation();
        if event.is_held {
            self.repeat = Some(Repeat {
                key: event.keystroke.key.clone(),
                _pause: cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(REPEAT_PAUSE).await;
                    let _ = this.update_in(cx, |this, window, cx| this.end_repeat(window, cx));
                }),
            });
        }
        let focus = self
            .entries
            .focus(self.entry_keys(&matches).swap_remove(target), cx);
        window.focus(&focus, cx);
        if self.selected.as_ref() != Some(&matches[target]) {
            self.select(matches[target].clone(), window, cx);
        }
        cx.notify();
    }

    fn entry_key_up(&mut self, event: &KeyUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        if (self.repeat.as_ref()).is_some_and(|repeat| repeat.key == event.keystroke.key) {
            self.end_repeat(window, cx);
        }
    }

    fn end_repeat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.repeat = None;
        if !self.reading
            && let Some(waiting) = self.waiting.take()
        {
            waiting(self, window, cx);
        }
    }

    fn current(&self, cx: &App) -> bool {
        self.host.is_current_repository(Some(self.repo.path()), cx)
            && self.host.operation_busy(cx).is_none()
    }

    fn read<T: Send + 'static>(
        &mut self,
        operation: impl FnOnce(GitRepository) -> anyhow::Result<T> + Send + 'static,
        receive: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cancellation.cancel();
        self.pending = true;
        self.error = None;
        if self.reading || self.repeat.is_some() {
            self.waiting = Some(Box::new(move |this, window, cx| {
                this.submit(operation, receive, window, cx)
            }));
            cx.notify();
        } else {
            self.submit(operation, receive, window, cx);
        }
    }

    fn submit<T: Send + 'static>(
        &mut self,
        operation: impl FnOnce(GitRepository) -> anyhow::Result<T> + Send + 'static,
        receive: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let repo = self.repo.clone();
        self.cancellation = Default::default();
        let cancellation = self.cancellation.clone();
        let response = self.reader.submit_read(move || {
            gitturtle_core::run_cancellable_inspection(cancellation, || operation(repo))
        });
        self.reading = true;
        #[cfg(any(test, feature = "test-support"))]
        {
            self.submitted += 1;
        }
        self.task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = response.await.unwrap_or_else(|_| {
                Err(anyhow::anyhow!(
                    "Reflog read interrupted. Refresh to try again."
                ))
            });
            let _ = this.update_in(cx, |this, window, cx| {
                this.reading = false;
                if this.waiting.is_some() {
                    #[cfg(any(test, feature = "test-support"))]
                    this.superseded
                        .push(result.err().map(|error| format!("{error:#}")));
                    if this.repeat.is_none()
                        && let Some(waiting) = this.waiting.take()
                    {
                        waiting(this, window, cx);
                    }
                    return;
                }
                this.pending = false;
                let left_cancel = this.cancel_read.holds_focus(window);
                this.leave_loading_row(window, cx);
                let place = this.read_place();
                if !this.current(cx) {
                    this.error = Some(
                        "The repository changed or an operation started. Reopen the reflog when it finishes."
                            .into(),
                    );
                } else {
                    match result {
                        Ok(value) => receive(this, value, window, cx),
                        Err(error) => this.error = Some(format!("{error:#}")),
                    }
                }
                this.drop_kept_details();
                match place {
                    ReadPlace::Log => this.reveal_filter = true,
                    ReadPlace::Entry => this.reveal_error = this.error.is_some() && !left_cancel,
                    ReadPlace::Recovery => this.reveal_error = this.error.is_some(),
                }
                if let Some(error) = &this.error {
                    copy_feedback::alert(
                        window,
                        cx,
                        native_accessibility::bounded_accessible_text(error.as_str()),
                    );
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn confirm_in_field(&mut self, confirm: &Confirm, window: &mut Window, cx: &mut Context<Self>) {
        let scope = self.scope.read(cx).focus_handle(cx);
        let filter = self.query.read(cx).focus_handle(cx);
        let name = self.name.read(cx).focus_handle(cx);
        let from_field = self.field_return.take();
        let Some(field) = [&scope, &filter, &name]
            .into_iter()
            .find(|field| from_field && !confirm.secondary && field.is_focused(window))
        else {
            cx.propagate();
            return;
        };
        if *field == scope {
            self.refresh(window, cx);
        } else if *field == name {
            self.recover(window, cx);
        } else if let Some(entry) = self.matches(cx).first() {
            self.select(entry.clone(), window, cx);
        }
    }

    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.focus_on_log(window, cx) {
            let filter = self.query.read(cx).focus_handle(cx);
            window.focus(&filter, cx);
            self.reveal_filter = true;
        }
        let scope = self.scope.read(cx).value().trim().to_owned();
        let reference = if scope == "HEAD" || scope.starts_with("refs/heads/") {
            scope
        } else {
            format!("refs/heads/{scope}")
        };
        self.selected = None;
        self.details = None;
        self.commit = None;
        self.message = None;
        self.changes.clear();
        self.page = None;
        self.keys = Vec::new();
        self.read(
            move |repo| {
                let page = repo.reflog(&reference)?;
                let keys = log_keys(&page.entries);
                Ok((page, keys))
            },
            |this, (page, keys), _, _| {
                this.page = Some(page);
                this.keys = keys;
            },
            window,
            cx,
        );
    }

    pub(crate) fn entry_keys(&self, matches: &[ReflogEntry]) -> Vec<ElementId> {
        matches
            .iter()
            .take(100)
            .map(|entry| {
                let key = self.keys.get(entry.ordinal).copied();
                let key = key.unwrap_or(entry.ordinal as u64);
                ElementId::NamedInteger("reflog-entry".into(), key)
            })
            .collect()
    }

    pub(crate) fn matches(&self, cx: &App) -> Vec<ReflogEntry> {
        let query = self.query.read(cx).value().trim().to_lowercase();
        self.page
            .as_ref()
            .map(|page| {
                page.entries
                    .iter()
                    .filter(|entry| {
                        entry.oid.contains(&query)
                            || entry.selector.to_lowercase().contains(&query)
                            || entry.message.to_lowercase().contains(&query)
                    })
                    .take(101)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    fn click_entry(
        &mut self,
        index: usize,
        entry: ReflogEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let matches = self.matches(cx);
        if (self.focused_entry(&matches, window, cx).is_some() || self.focus_on_commit(window, cx))
            && let Some(key) = self.entry_keys(&matches).into_iter().nth(index)
        {
            let focus = self.entries.focus(key, cx);
            window.focus(&focus, cx);
        }
        self.select(entry, window, cx);
    }

    pub fn select(&mut self, entry: ReflogEntry, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = Some(entry.clone());
        self.details = None;
        let landed = entry.clone();
        self.name.update(cx, |input, cx| {
            if input.value().is_empty() {
                input.set_value(format!("recovery/{}", short_oid(&entry.oid)), window, cx);
            }
        });
        self.read(
            move |repo| {
                let commit = repo.inspect_reflog_commit(&entry)?;
                let changes = repo.changes(&entry.oid, 0)?;
                Ok((commit, changes))
            },
            |this, (commit, changes), window, cx| {
                let text = format!("{}\n\n{}", commit.subject, commit.body);
                this.message = Some(text::editor(&text, "text", None, window, cx));
                this.commit = Some(commit);
                this.changes = changes;
                this.details = Some(landed);
            },
            window,
            cx,
        );
    }

    pub(crate) fn recover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending || !self.current(cx) {
            return;
        }
        let Some(entry) = self.details.clone() else {
            return;
        };
        let name = self.name.read(cx).value().trim().to_owned();
        self.read(
            move |repo| repo.reflog_recovery_plan(&entry, &name),
            |this, plan: ReflogRecoveryPlan, window, cx| {
                if !this
                    .host
                    .is_current_repository(Some(this.repo.path()), cx)
                    || this.host.operation_busy(cx).is_some()
                {
                    return;
                }
                window.close_dialog(cx);
                this.host.confirm_git_write(
                    "Create recovery branch".into(),
                    format!(
                        "Repository: {}\nNew branch: {}\nCommit: {}\n{}\n\nSelected from {} at {}.\n\nCreate a new local branch pointing to this available commit. Your current branch, index, working files, and active Git operation stay as they are. Nothing is checked out, reset, fetched, or pushed.\n\nThe reflog and commit are revalidated before writing. If the log expires or changes, refresh and review again.",
                        this.repo.path().display(),
                        plan.branch,
                        plan.entry.oid,
                        plan.commit.subject,
                        plan.entry.selector,
                        this.host.full_date(plan.entry.timestamp),
                    ),
                    "Create recovery branch",
                    WriteCommand::RecoverReflog(Arc::new(plan)),
                    None,
                    window,
                    cx,
                );
            },
            window,
            cx,
        );
    }
}

impl Render for ReflogBrowser {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let body_height = (window.viewport_size().height - px(240.)).max(px(120.));
        let matches = self.matches(cx);
        let unavailable = self.pending || !self.current(cx);
        let dimmed = self.pending
            || !self.host.is_current_repository(Some(self.repo.path()), cx)
            || self.host.operation_shown(cx).is_some();
        self.entries.reveal(window, cx);
        self.content.reveal(window, cx);
        let room = appearance::button_ring_room(cx);
        let content_height = px(590.).min(body_height) + room;
        let list_height = (px(230.) + room * 2.).min(content_height - room * 2.);
        let file_row = file_row_height();
        let files_shown = file_rows_shown();
        let files_scroll = self.changes.len().min(100) > files_shown;
        if std::mem::take(&mut self.reveal_filter)
            && self.query.read(cx).focus_handle(cx).is_focused(window)
        {
            let filter = 2
                + usize::from(self.page.is_some())
                + usize::from(self.page.as_ref().is_some_and(|page| page.truncated));
            self.content.scroll().scroll_to_item(filter);
        }
        let scope = self.scope.read(cx).focus_handle(cx);
        let read_log = self.content.focus("refresh-reflog", cx);
        let filter = self.query.read(cx).focus_handle(cx);
        let name = self.name.read(cx).focus_handle(cx);
        let copy = self.content.focus("copy-reflog-oid", cx);
        let review = self.content.focus("review-reflog-recovery", cx);
        let keys = self.entry_keys(&matches);
        let entries: Vec<_> = keys
            .iter()
            .map(|key| self.entries.focus(key.clone(), cx))
            .collect();
        let selected_entry = matches
            .iter()
            .take(100)
            .position(|entry| self.selected.as_ref() == Some(entry));
        let stop = entries
            .iter()
            .position(|focus| focus.is_focused(window))
            .or(selected_entry)
            .unwrap_or(0);
        let place = self.read_place();
        let loading = self.pending.then(|| {
            div()
                .flex()
                .gap_2()
                .on_children_prepainted(
                    self.content
                        .controls(vec![None, Some(self.cancel_read.handle().clone())], room),
                )
                .child(
                    label(
                        "reflog-loading",
                        match place {
                            ReadPlace::Log => "Reading local reflog…",
                            ReadPlace::Entry => "Reading the selected commit…",
                            ReadPlace::Recovery => "Checking the entry and branch name…",
                        },
                    )
                    .text_size(appearance::ui_text(12.)),
                )
                .child(
                    button("cancel-reflog-read", "Cancel", "", false)
                        .track_focus(self.cancel_read.handle())
                        .debug_selector(|| "cancel-reflog-read".into())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.cancel();
                            this.leave_loading_row(window, cx);
                            cx.notify();
                        })),
                )
        });
        let (loading_above, loading_below, loading_after_review) = place.slots(loading);
        let kept = self.reading_over_details();
        let (loading_below, loading_over) = if kept {
            (None, loading_below)
        } else {
            (loading_below, None)
        };
        let fade = |element: Div| element.when(kept, |element| element.opacity(READING_FADE));
        let out_of_reach = |element: Stateful<Div>| {
            native_accessibility::hidden_from_assistive_technology(element, kept)
        };
        let reveal_error = std::mem::take(&mut self.reveal_error);
        let error = self.error.as_ref().map(|error| {
            native_accessibility::static_text(
                div()
                    .id("reflog-error")
                    .debug_selector(|| "reflog-error".into())
                    .child(error.clone()),
                native_accessibility::bounded_accessible_text(error.as_str()),
            )
            .ml(TEXT_INSET)
            .text_size(appearance::ui_text(12.))
            .text_color(rgb(p.warning))
            .when(reveal_error, |error| {
                error.on_prepaint(reveal_landed(self.content.scroll().clone(), room))
            })
        });
        let (error_above, error_below, error_after_review) = place.slots(error);
        let show_entry = self.entries.items(entries.clone(), room);
        let show_list = self.content.group(entries.clone(), Pixels::ZERO);
        let cue = ScrollCue::revealing(&self.entries, room);
        let shown =
            |focus: FocusHandle| div().on_children_prepainted(self.content.control(focus, room));
        let lead = (ghost_pull(window) - TEXT_INSET).max(px(0.)) + room;
        let (copy_row, review_row) = (edge_row(window), edge_row(window));
        let content = div()
            .on_children_prepainted(self.content.observe())
            .id("reflog-browser-content")
            .debug_selector(|| "reflog-browser-content".into())
            .flex()
            .flex_col()
            .gap_3()
            .max_h(content_height)
            .min_h_0()
            .px(room)
            .mx(-room)
            .pl(lead)
            .ml(-lead)
            .pb(room)
            .overflow_y_scroll()
            .track_scroll(self.content.scroll())
            .child(
                label(
                    "reflog-explanation",
                    "Git records local reference movements here, including actions by other tools. HEAD belongs to this worktree; branch logs are shared. Entries expire, and unreachable objects may be pruned. This is not a permanent backup or a complete activity history.",
                )
                .text_size(appearance::ui_text(12.))
                .text_color(rgb(p.muted)),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .on_children_prepainted(
                        self.content
                            .controls(vec![Some(scope), Some(read_log.clone())], room),
                    )
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&self.scope).aria_label("Reflog scope: HEAD or local branch name")),
                    )
                    .child(
                        button("refresh-reflog", "Read log", "refresh", false)
                            .track_focus(&read_log)
                            .debug_selector(|| "refresh-reflog".into())
                            .disabled(self.pending && place == ReadPlace::Log)
                            .on_click(cx.listener(|this, _, window, cx| this.refresh(window, cx))),
                    ),
            )
            .when_some(self.page.as_ref(), |element, page| {
                element
                    .child(
                        label(
                            "reflog-scope-summary",
                            format!(
                                "{} · {} · newest first",
                                page.reference,
                                counted(page.entries.len(), "retained entry", "retained entries")
                            ),
                        )
                        .text_size(appearance::ui_text(12.)),
                    )
                    .when(page.truncated, |element| {
                        element.child(
                            label(
                                "reflog-limit",
                                "Showing the newest 1,000 records within a 4 MiB tail. Older records are outside this bounded view.",
                            )
                            .text_size(appearance::ui_text(12.))
                            .text_color(rgb(p.warning)),
                        )
                    })
            })
            .child(
                shown(filter)
                    .py(room)
                    .my(-room)
                    .child(
                        Input::new(&self.query)
                            .aria_label("Filter loaded reflog entries")
                            .cleanable(true),
                    ),
            )
            .children(loading_above)
            .children(error_above)
            .child(
                div()
                    .debug_selector(|| "reflog-entries".into())
                    .flex()
                    .flex_col()
                    .flex_shrink_0()
                    .on_children_prepainted(show_list)
                    .child(cue.list(
                        div()
                            .on_children_prepainted(cue.observe(show_entry))
                            .id("reflog-list")
                            .debug_selector(|| "reflog-list".into())
                            .max_h(list_height)
                            .p(room)
                            .m(-room)
                            .overflow_y_scroll()
                            .track_scroll(self.entries.scroll())
                            .on_key_down(cx.listener(Self::entry_key))
                            .on_key_up(cx.listener(Self::entry_key_up))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .children(
                                matches
                                    .iter()
                                    .take(100)
                                    .zip(entries)
                                    .zip(keys)
                                    .enumerate()
                                    .map(|(index, ((entry, focus), id))| {
                                        let entry = entry.clone();
                                        let text = format!(
                                            "{} · {} · {} · {}",
                                            entry.selector,
                                            short_oid(&entry.oid),
                                            self.host.full_date(entry.timestamp),
                                            if entry.message.is_empty() {
                                                "Reference updated"
                                            } else {
                                                &entry.message
                                            }
                                        );
                                        entry_button(
                                            index,
                                            id,
                                            text,
                                            self.selected.as_ref() == Some(&entry),
                                            &self.cut_entries,
                                            cx.entity().downgrade(),
                                            p,
                                        )
                                        .track_focus(&focus)
                                        .tab_stop(index == stop)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.click_entry(index, entry.clone(), window, cx)
                                        }))
                                    }),
                            )
                            .when(
                                matches.is_empty() && self.page.is_some() && !self.pending,
                                |element| {
                                    element.child(div().ml(TEXT_INSET).child(
                                        if self
                                            .page
                                            .as_ref()
                                            .is_some_and(|page| page.entries.is_empty())
                                        {
                                            EmptyState::new(
                                                "reflog-empty",
                                                "No reflog records for this scope",
                                            )
                                            .tooltip(
                                                "Reflog recording may be disabled, the branch may not exist, or older entries may have expired.",
                                            )
                                        } else {
                                            EmptyState::new(
                                                "reflog-empty",
                                                "No loaded entries match this filter",
                                            )
                                        }
                                        .block(cx),
                                    ))
                                },
                            ),
                        "reflog-list-scrollbar",
                    )),
            )
            .when(matches.len() > 100, |element| {
                element.child(
                    label(
                        "reflog-match-limit",
                        "Showing 100 matches. Narrow the filter to find another retained entry.",
                    )
                    .text_size(appearance::ui_text(12.)),
                )
            })
            .when_some(self.selected.as_ref(), |element, entry| {
                let oid = entry.oid.clone();
                let mark = copy_feedback::Mark::new("copy-reflog-oid", &entry.oid);
                let copy_mark = mark.clone();
                element
                    .child(
                        label(
                            "reflog-selected-object",
                            format!(
                                "{}\nCommit: {}\nPrevious: {}",
                                entry.selector, entry.oid, entry.previous_oid
                            ),
                        )
                        .text_size(appearance::ui_text(12.)),
                    )
                    .child(
                        shown(copy.clone()).ml(TEXT_INSET).child(
                            copy_row.child(
                                copy_feedback::edge_copy_hash_button(mark, "Copy commit ID", cx)
                                    .track_focus(&copy)
                                    .on_click(move |_, window, cx| {
                                        copy_feedback::copy(
                                            window,
                                            cx,
                                            Some(copy_mark.clone()),
                                            "commit ID",
                                            oid.clone(),
                                        )
                                    }),
                            ),
                        ),
                    )
                    .children(loading_below)
                    .children(error_below)
            })
            .when_some(self.commit.as_ref(), |element, commit| {
                let metadata = format!(
                    "{} · {}\n{} · {} against {}",
                    commit.author,
                    self.host.full_date(commit.timestamp),
                    counted(commit.parents.len(), "parent", "parents"),
                    changed_files(self.changes.len()),
                    if commit.parents.len() > 1 {
                        "first parent"
                    } else {
                        "parent or empty tree"
                    }
                );
                element
                    .child(
                        div()
                            .relative()
                            .child(if kept {
                                div()
                                    .debug_selector(|| "reflog-commit-metadata".into())
                                    .ml(TEXT_INSET)
                                    .text_size(appearance::ui_text(12.))
                                    .invisible()
                                    .child(metadata)
                                    .into_any_element()
                            } else {
                                label("reflog-commit-metadata", metadata)
                                    .text_size(appearance::ui_text(12.))
                                    .into_any_element()
                            })
                            .children(
                                loading_over.map(|row| row.absolute().top_0().left_0().right_0()),
                            ),
                    )
                    .when_some(self.message.as_ref(), |element, message| {
                        let focus = message.read(cx).focus_handle(cx).tab_stop(!kept);
                        let ring = self
                            .host
                            .focus_ring(cx)
                            .and_then(|ring| ring.edge(&focus, rgb(p.accent)));
                        element.child(out_of_reach(
                            fade(shown(focus))
                                .id("reflog-commit-message")
                                .debug_selector(|| "reflog-commit-message".into())
                                .relative()
                                .flex_shrink_0()
                                .child(
                                    editor_find::Editor::new(message)
                                        .readonly(true)
                                        .h(px(110.))
                                        .aria_label("Reflog commit message"),
                                )
                                .children(ring),
                        ))
                    })
                    .child(out_of_reach(
                        fade(div())
                            .id("reflog-commit-files-pane")
                            .relative()
                            .flex_shrink_0()
                            .child(native_accessibility::clips_children(
                                div()
                                    .id("reflog-commit-files")
                                    .debug_selector(|| "reflog-commit-files".into())
                                    .max_h(file_row * files_shown as f32)
                                    .overflow_y_scroll()
                                    .track_scroll(&self.files_scroll)
                                    .flex()
                                    .flex_col()
                                    .when(files_scroll, |list| list.pr(Scrollbar::width()))
                                    .children(self.changes.iter().take(100).enumerate().map(
                                        |(index, file)| {
                                            let text = format!(
                                                "{} · {}",
                                                file.status.label(),
                                                file.path().display()
                                            );
                                            static_text(
                                                div()
                                                    .id(("reflog-commit-file", index))
                                                    .debug_selector(move || {
                                                        format!("reflog-commit-file-{index}")
                                                    }),
                                                text.clone(),
                                            )
                                            .ml(TEXT_INSET)
                                            .flex_shrink_0()
                                            .h(file_row)
                                            .text_size(appearance::ui_text(FILE_ROW_TEXT))
                                            .line_height(file_row)
                                            .whitespace_nowrap()
                                            .overflow_hidden()
                                            .text_ellipsis()
                                            .child(text)
                                        },
                                    )),
                            ))
                            .when(files_scroll, |list| {
                                list.child(
                                    Scrollbar::vertical(&self.files_scroll)
                                        .id("reflog-files-scrollbar")
                                        .mode(ScrollbarMode::Always),
                                )
                            }),
                    ))
                    .when(self.changes.len() > 100, |element| {
                        element.child(out_of_reach(
                            fade(div()).id("reflog-file-limit-pane").child(
                                label("reflog-file-limit", "Showing the first 100 changed paths.")
                                    .text_size(appearance::ui_text(12.)),
                            ),
                        ))
                    })
                    .child(fade(div()).child(
                        label(
                            "reflog-recovery-name-label",
                            "Create a new branch at this commit to keep it reachable",
                        )
                        .text_size(appearance::ui_text(12.)),
                    ))
                    .child(
                        fade(shown(name)).child(
                            Input::new(&self.name).aria_label("New recovery branch name"),
                        ),
                    )
                    .child(
                        fade(shown(review.clone())).ml(TEXT_INSET).child(
                            review_row.child(
                                edge_button("review-reflog-recovery", "Review recovery branch…")
                                    .track_focus(&review)
                                    .debug_selector(|| "review-reflog-recovery".into())
                                    .map(|review| {
                                        refusing(
                                            review,
                                            || "review-reflog-recovery".into(),
                                            unavailable,
                                            dimmed,
                                        )
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.recover(window, cx)
                                    })),
                            ),
                        ),
                    )
                    .children(loading_after_review)
                    .children(error_after_review)
            });
        div()
            .on_action(cx.listener(|this, _: &Enter, _, cx| {
                this.field_return.note(cx);
                cx.propagate();
            }))
            .on_action(cx.listener(Self::confirm_in_field))
            .relative()
            .min_h_0()
            .flex()
            .flex_col()
            .child(native_accessibility::clips_children(content))
            .child(
                div()
                    .debug_selector(|| "reflog-browser-scrollbar".into())
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right(-Scrollbar::width() - room)
                    .w(Scrollbar::width())
                    .child(
                        Scrollbar::vertical(self.content.scroll())
                            .id("reflog-browser-scrollbar")
                            .mode(ScrollbarMode::Always)
                            .viewport_from_layout(),
                    ),
            )
    }
}
