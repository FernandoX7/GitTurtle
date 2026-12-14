#![forbid(unsafe_code)]

use crate::{
    host::{
        FailureCallback, LfsDownloadHostStatus, RecoveryHost, ReopenCallback, ReviewContent,
        ReviewWorker, ReviewingCallback,
    },
    interactive_rebase::{InteractiveRebaseHost, RebasePlanCallback},
    recovery::{PREPARING as RECOVERY_PREPARING, StashBrowser, build_stashes_dialog},
    reflog::{ReflogBrowser, build_reflog_dialog, prepare_show_reflog},
    rewrite_review::SeriesBrowser,
    tags::{
        TagBrowser, TagForm, build_create_tag_dialog, build_tag_details_dialog, build_tags_dialog,
    },
};
use futures::channel::oneshot;
use gitturtle_core::{
    BoundedBlob, CommitRecoveryPlan, FileChange, GitRepository, LfsDownloadTarget, RemoteConfig,
    RewriteReview, StashEntry, Tag, TextPreview, WriteCommand,
};
use gitturtle_diff_model::patch::PatchPresentation;
use gitturtle_diff_ui::text;
use gitturtle_preview::{MAX_INPUT_BYTES, detect_lfs_pointer};
use gitturtle_preview_ui::{
    PreviewHost,
    lfs_download::Asker,
    rich_preview::{self, Side},
    test_support::TestPreviewHost,
    types::{ImageMetadata, ImageSide, render_image},
};
use gitturtle_ui::{
    ClearSearch,
    appearance::{
        self, DEFAULT_CODE_TEXT_SIZE, DEFAULT_INTERFACE_TEXT_SIZE, ThemeChoice, ThemeChoiceExt as _,
    },
    focus_reveal::{FocusReveal, Trigger},
    focus_ring::{FocusRing, PaintedOutline},
    image_lifetime,
    operations::SerialExecutor,
};
use gpui_kit::{
    App, AppContext as _, Background, Bounds, Context, Entity, FocusHandle, Hsla, KeyBinding,
    Keystroke, Modifiers, Pixels, PlatformInput, Point, Render, ScaledPixels, ScrollDelta,
    ScrollEvent, ScrollHandle, Subscription, TestAppContext, TouchPhase, VisualTestContext,
    WeakEntity, Window,
    component::{FocusRing as KitFocusRing, Root, Theme, WindowExt as _, scroll::Scrollbar},
    div,
    gpui::Empty,
    linear_color_stop, linear_gradient, point,
    prelude::*,
    px, rgb,
};
use std::{
    any::Any,
    cell::RefCell,
    collections::VecDeque,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

pub const TOOLTIP_DELAY: std::time::Duration = std::time::Duration::from_millis(500);

/// Initializes a test GPUI application context with Midnight theme, keybindings
/// needed by recovery-ui inputs/search filters, and image lifetime tracking.
pub fn init_app(cx: &mut TestAppContext) {
    gitturtle_prefs::fresh_test_settings_directory();
    cx.update(|cx| {
        gpui_kit::init(cx);
        image_lifetime::init(cx);
        gitturtle_ui::menu::set_overlay_room(cx);
        gitturtle_ui::menu::bind_keys(cx);
        cx.bind_keys([
            KeyBinding::new("escape", ClearSearch, Some("SearchInput")),
            KeyBinding::new(
                if cfg!(target_os = "macos") {
                    "cmd-r"
                } else {
                    "ctrl-r"
                },
                gitturtle_ui::actions::Refresh,
                None,
            ),
            KeyBinding::new(
                "enter",
                gpui_kit::NoAction,
                Some(crate::rewrite_review::SERIES_CONTEXT),
            ),
        ]);
        ThemeChoice::Midnight.apply(None, cx);
        Theme::global_mut(cx).button_focus_ring = appearance::BUTTON_FOCUS_RING;
        crate::interactive_rebase::init(cx);
    });
}

/// Blank root view wrapped in `Root`, giving `crates/recovery-ui` tests a
/// `Window` + dialog host without instantiating `GitTurtle`.
pub struct TestWindowRoot {
    pub draw_count: usize,
    pub focus: FocusHandle,
    pub focus_ring: FocusRing,
    pub active_stashes: Rc<RefCell<Option<WeakEntity<StashBrowser>>>>,
}

struct TestWindowActionHost;

impl Render for TestWindowActionHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl gpui_kit::base::RootPlugin for TestWindowActionHost {
    fn decorate(
        &self,
        surface: gpui_kit::AnyElement,
        root: &gpui_kit::base::Root,
        _: &mut Window,
        _: &mut App,
    ) -> impl IntoElement {
        let Ok(view) = root.view().clone().downcast::<TestWindowRoot>() else {
            return surface;
        };
        div()
            .size_full()
            .on_action(move |_: &gitturtle_ui::actions::Refresh, window, cx| {
                if window.has_active_sheet(cx) || !window.has_active_dialog(cx) {
                    return;
                }
                let active_stashes = Rc::clone(&view.read(cx).active_stashes);
                let Some(browser) = active_stashes
                    .borrow()
                    .as_ref()
                    .and_then(WeakEntity::upgrade)
                else {
                    return;
                };
                let dialog = browser.read(cx).dialog_focus.clone();
                if !dialog.is_some_and(|focus| focus.contains_focused(window, cx)) {
                    return;
                }
                browser.update(cx, |browser, cx| browser.refresh_saved_stashes(window, cx));
            })
            .child(surface)
            .into_any_element()
    }
}

impl Render for TestWindowRoot {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.draw_count += 1;
        self.focus_ring.begin_frame(window, cx);
        div()
            .track_focus(&self.focus)
            .size_full()
            .children(gitturtle_ui::copy_feedback::announcement(window, cx))
            .children(gitturtle_ui::copy_feedback::alert_announcement(window, cx))
            .child(self.focus_ring.pointer_listener())
    }
}

/// Opens a blank `Root` window configured for deterministic tests.
pub fn init_window(cx: &mut TestAppContext) -> (Entity<TestWindowRoot>, &mut VisualTestContext) {
    cx.executor().allow_parking();
    init_app(cx);
    cx.update(|cx| {
        cx.set_reduce_motion(true);
    });
    let captured: Rc<RefCell<Option<Entity<TestWindowRoot>>>> = Rc::default();
    let observed = captured.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        gpui_kit::base::Root::register_plugin(cx, |_, _| TestWindowActionHost);
        let view = cx.new(|cx| TestWindowRoot {
            draw_count: 0,
            focus: cx.focus_handle(),
            focus_ring: FocusRing::default(),
            active_stashes: Rc::default(),
        });
        *observed.borrow_mut() = Some(view.clone());
        Root::new(view, window, cx)
    });
    let root = captured.borrow_mut().take().expect("window root view");
    draw(cx);
    (root, cx)
}

/// Mutable state recorded/controlled by [`TestRecoveryHost`].
pub struct TestRecoveryState {
    pub repository: Option<GitRepository>,
    pub operation_busy: Option<&'static str>,
    pub operation_shown: Option<&'static str>,
    pub busy_reason: &'static str,
    pub focus_ring: Option<FocusRing>,
    pub root_focus: Option<FocusHandle>,
    pub active_stashes: Rc<RefCell<Option<WeakEntity<StashBrowser>>>>,
    pub operations: SerialExecutor,
    pub tag_read_generation: u64,
    pub recovery_generation: u64,
    pub active_preparations: Vec<u64>,
    pub next_preparation_id: u64,
    pub error_details: Vec<String>,
    pub reported_errors: Vec<String>,
    pub confirmed_writes: Vec<(String, String, &'static str, WriteCommand)>,
    pub executed_writes: Vec<(WriteCommand, &'static str)>,
    pub inspected_tags: Vec<Tag>,
    pub create_tag_opened: usize,
    pub deleted_remote_tags: Vec<(Tag, Arc<RemoteConfig>)>,
    pub amend_submissions: usize,
    pub stash_submissions: usize,
    pub stash_restores: usize,
    pub stash_browser_cleared: usize,
    pub reopen_stashes_calls: usize,
    pub create_branch_from_stash_calls: Vec<StashEntry>,
    pub opened_lfs_downloads: Vec<(LfsDownloadTarget, Asker)>,
    pub lfs_status: LfsDownloadHostStatus,
    pub lfs_running: Option<Asker>,
    pub lfs_ended: Option<(Asker, Option<gpui_kit::SharedString>)>,
    pub lfs_progress: Option<String>,
    pub lfs_cancelling_words: Option<&'static str>,
    pub lfs_cancelling: bool,
    pub lfs_signal: Option<Entity<()>>,
    pub lfs_left: usize,
    pub cancelled_lfs: usize,
    pub edit_commits_refusal: Option<(gpui_kit::SharedString, bool)>,
    pub interactive_rebase_opened: usize,
    pub publication_checks: Vec<(String, String)>,
    pub focused_workspace: usize,
    pub open_confirm_dialogs: bool,
    pub persisted_drafts: Vec<(gitturtle_prefs::recovery_drafts::Key, Option<String>)>,
}

impl Default for TestRecoveryState {
    fn default() -> Self {
        Self {
            repository: None,
            operation_busy: None,
            operation_shown: None,
            busy_reason: gitturtle_ui::controls::BUSY_REASON,
            focus_ring: Some(FocusRing::default()),
            root_focus: None,
            active_stashes: Rc::default(),
            operations: SerialExecutor::new("recovery-ui-test-ops"),
            tag_read_generation: 0,
            recovery_generation: 0,
            active_preparations: Vec::new(),
            next_preparation_id: 1,
            error_details: Vec::new(),
            reported_errors: Vec::new(),
            confirmed_writes: Vec::new(),
            executed_writes: Vec::new(),
            inspected_tags: Vec::new(),
            create_tag_opened: 0,
            deleted_remote_tags: Vec::new(),
            amend_submissions: 0,
            stash_submissions: 0,
            stash_restores: 0,
            stash_browser_cleared: 0,
            reopen_stashes_calls: 0,
            create_branch_from_stash_calls: Vec::new(),
            opened_lfs_downloads: Vec::new(),
            lfs_status: LfsDownloadHostStatus::default(),
            lfs_running: None,
            lfs_ended: None,
            lfs_progress: None,
            lfs_cancelling_words: None,
            lfs_cancelling: false,
            lfs_signal: None,
            lfs_left: 0,
            cancelled_lfs: 0,
            edit_commits_refusal: None,
            interactive_rebase_opened: 0,
            publication_checks: Vec::new(),
            focused_workspace: 0,
            open_confirm_dialogs: true,
            persisted_drafts: Vec::new(),
        }
    }
}

/// Test [`RecoveryHost`] implementation enabling standalone `gitturtle-recovery-ui`
/// tests without instantiating `GitTurtle`.
pub struct TestRecoveryHost {
    pub state: Rc<RefCell<TestRecoveryState>>,
    preview_host: Rc<dyn PreviewHost>,
}

impl TestRecoveryHost {
    pub fn rc(repository: Option<GitRepository>) -> Rc<Self> {
        Rc::new(Self {
            state: Rc::new(RefCell::new(TestRecoveryState {
                repository,
                ..Default::default()
            })),
            preview_host: TestPreviewHost::rc(),
        })
    }

    pub fn hold_operations(&self) -> gitturtle_ui::operations::Held {
        self.state.borrow().operations.hold()
    }

    pub fn set_busy(&self, busy: Option<&'static str>) {
        let mut state = self.state.borrow_mut();
        state.operation_busy = busy;
        state.operation_shown = busy;
    }

    pub fn set_repository(&self, repository: Option<GitRepository>) {
        self.state.borrow_mut().repository = repository;
    }

    pub fn drain_operations(&self) {
        let operations = self.state.borrow().operations.clone();
        operations.drain();
    }

    pub fn notify_lfs(&self, cx: &mut App) {
        let signal = self.state.borrow().lfs_signal.clone();
        if let Some(signal) = signal {
            signal.update(cx, |_, cx| cx.notify());
        }
    }

    pub fn simulate_lfs_download(&self, asker: Asker, window: &mut Window, cx: &mut App) {
        {
            let mut state = self.state.borrow_mut();
            state.lfs_running = Some(asker);
            state.lfs_cancelling = false;
            state.lfs_progress = None;
            if state.lfs_ended.as_ref().is_some_and(|(by, _)| *by == asker) {
                state.lfs_ended = None;
            }
            state.operation_busy = Some("Download object");
        }
        self.notify_lfs(cx);
        let state_ref = Rc::clone(&self.state);
        window
            .spawn(cx, async move |cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(200))
                    .await;
                let _ = cx.update(|window, cx| {
                    let signal = {
                        let mut state = state_ref.borrow_mut();
                        if state.lfs_running == Some(asker)
                            && state.operation_busy == Some("Download object")
                        {
                            state.operation_shown = Some("Download object");
                            state.lfs_signal.clone()
                        } else {
                            None
                        }
                    };
                    if let Some(signal) = signal {
                        signal.update(cx, |_, cx| cx.notify());
                    }
                    window.refresh();
                });
            })
            .detach();
    }

    pub fn set_lfs_progress(&self, progress: Option<&str>, cx: &mut App) {
        self.state.borrow_mut().lfs_progress = progress.map(str::to_owned);
        self.notify_lfs(cx);
    }

    pub fn set_lfs_cancelling_words(&self, words: Option<&'static str>) {
        self.state.borrow_mut().lfs_cancelling_words = words;
    }

    pub fn simulate_lfs_download_end(
        &self,
        failure: Option<&str>,
        window: &mut Window,
        cx: &mut App,
    ) {
        {
            let mut state = self.state.borrow_mut();
            let asker = state.lfs_running.take();
            state.lfs_cancelling = false;
            state.lfs_progress = None;
            if state.operation_busy == Some("Download object") {
                state.operation_busy = None;
            }
            state.lfs_ended = asker.map(|by| (by, failure.map(gpui_kit::SharedString::from)));
        }
        let state_ref = Rc::clone(&self.state);
        window.defer(cx, move |window, _| {
            let mut state = state_ref.borrow_mut();
            if state.operation_busy.is_none() {
                state.operation_shown = None;
                window.refresh();
            }
        });
        self.notify_lfs(cx);
    }
}

impl RecoveryHost for TestRecoveryHost {
    fn is_current_repository(&self, path: Option<&Path>, _cx: &App) -> bool {
        let state = self.state.borrow();
        match (path, state.repository.as_ref()) {
            (Some(target), Some(repo)) => repo.path() == target,
            (None, None) => true,
            _ => false,
        }
    }

    fn dialog_refusal(&self, path: Option<&Path>, cx: &App) -> (bool, bool) {
        let state = self.state.borrow();
        let wrong_repo = !self.is_current_repository(path, cx);
        let busy = state.operation_busy.is_some();
        (wrong_repo || busy, state.operation_shown.is_some())
    }

    fn operation_busy(&self, _cx: &App) -> Option<&'static str> {
        self.state.borrow().operation_busy
    }

    fn operation_shown(&self, _cx: &App) -> Option<&'static str> {
        self.state.borrow().operation_shown
    }

    fn busy_reason(&self, _cx: &App) -> &'static str {
        self.state.borrow().busy_reason
    }

    fn show_busy_look(&self, _cx: &mut App) {
        let mut state = self.state.borrow_mut();
        if state.operation_shown.is_none() {
            state.operation_shown = state.operation_busy;
        }
    }

    fn focus_ring(&self, _cx: &App) -> Option<FocusRing> {
        self.state.borrow().focus_ring.clone()
    }

    fn operations(&self, _cx: &App) -> Option<SerialExecutor> {
        Some(self.state.borrow().operations.clone())
    }

    fn preview_host(&self, _cx: &App) -> Rc<dyn PreviewHost> {
        Rc::clone(&self.preview_host)
    }

    fn new_worker(&self, _cx: &App) -> Box<dyn ReviewWorker> {
        Box::new(TestReviewWorker::new())
    }

    fn show_error_details(&self, error: &str, window: &mut Window, cx: &mut App) {
        self.state.borrow_mut().error_details.push(error.to_owned());
        let full: Arc<str> = Arc::from(error.to_owned());
        let mark = gitturtle_ui::copy_feedback::Mark::new("copy-operation-details", &*full);
        window.open_alert_dialog(cx, move |dialog, window, cx| {
            let full = Arc::clone(&full);
            let copy_mark = mark.clone();
            dialog
                .title("Git operation details")
                .width(appearance::dialog_width(px(680.), window))
                .max_h(crate::host::dialog_max_height(window))
                .child(div().text_xs().child(full.to_string()))
                .child(
                    gitturtle_ui::copy_feedback::copy_button(mark.clone(), "Copy details", "", cx)
                        .on_click(move |_, window, cx| {
                            gitturtle_ui::copy_feedback::copy(
                                window,
                                cx,
                                Some(copy_mark.clone()),
                                "operation details",
                                full.to_string(),
                            )
                        }),
                )
                .footer(gitturtle_ui::scroll_cue::dialog_footer("Close", None))
        });
    }

    fn confirm_git_write(
        &self,
        title: String,
        explanation: String,
        action: &'static str,
        command: WriteCommand,
        reopen: Option<ReopenCallback>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let open_dialog = self.state.borrow().open_confirm_dialogs;
        self.state.borrow_mut().confirmed_writes.push((
            title.clone(),
            explanation.clone(),
            action,
            command.clone(),
        ));
        if !open_dialog {
            return;
        }
        let reopen_cancel = Rc::new(RefCell::new(reopen));
        let reopen_ok = Rc::clone(&reopen_cancel);
        let state = Rc::clone(&self.state);
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let reopen_cancel = Rc::clone(&reopen_cancel);
            let reopen_ok = Rc::clone(&reopen_ok);
            let state = Rc::clone(&state);
            let command = command.clone();
            dialog
                .kind(gpui_kit::component::dialog::DialogKind::Alert)
                .title(title.clone())
                .child(
                    gitturtle_ui::a11y::static_text(
                        div()
                            .id("operation-consequences")
                            .debug_selector(|| "operation-consequences".into()),
                        explanation.clone(),
                    )
                    .child(explanation.clone()),
                )
                .footer(gitturtle_ui::scroll_cue::dialog_footer(
                    action,
                    Some("Cancel"),
                ))
                .on_cancel(move |_, window, cx| {
                    if let Some(cb) = reopen_cancel.borrow_mut().take() {
                        window.defer(cx, move |window, cx| cb(window, cx));
                    }
                    true
                })
                .on_ok(move |_, _, _| {
                    let _ = reopen_ok.borrow_mut().take();
                    state
                        .borrow_mut()
                        .executed_writes
                        .push((command.clone(), action));
                    true
                })
        });
    }

    fn write_command(
        &self,
        command: WriteCommand,
        busy_label: &'static str,
        _window: &mut Window,
        _cx: &mut App,
    ) {
        self.state
            .borrow_mut()
            .executed_writes
            .push((command, busy_label));
    }

    fn tag_read_generation(&self, _cx: &App) -> Option<u64> {
        Some(self.state.borrow().tag_read_generation)
    }

    fn start_tag_read(&self, _cx: &mut App) -> Option<(u64, GitRepository)> {
        let mut state = self.state.borrow_mut();
        let repo = state.repository.clone()?;
        state.tag_read_generation += 1;
        Some((state.tag_read_generation, repo))
    }

    fn finish_tag_read(&self, _generation: u64, _window: &mut Window, _cx: &mut App) {}

    fn cancel_tag_action(&self, _window: Option<&mut Window>, _cx: &mut App) {}

    fn inspect_tag(&self, tag: Tag, _window: &mut Window, _cx: &mut App) {
        self.state.borrow_mut().inspected_tags.push(tag);
    }

    fn open_create_tag(&self, _window: &mut Window, _cx: &mut App) {
        self.state.borrow_mut().create_tag_opened += 1;
    }

    fn prepare_remote_tag_delete(
        &self,
        tag: Tag,
        remote: Arc<RemoteConfig>,
        _window: &mut Window,
        _cx: &mut App,
    ) {
        self.state
            .borrow_mut()
            .deleted_remote_tags
            .push((tag, remote));
    }

    fn amend_submit(
        &self,
        repository: Option<PathBuf>,
        _expected: Arc<CommitRecoveryPlan>,
        _message: String,
        _on_failure: FailureCallback,
        _window: &mut Window,
        cx: &mut App,
    ) -> bool {
        if !self.is_current_repository(repository.as_deref(), cx)
            || self.operation_busy(cx).is_some()
        {
            return false;
        }
        self.state.borrow_mut().amend_submissions += 1;
        true
    }

    fn stash_submit(
        &self,
        repository: Option<PathBuf>,
        _name: String,
        _include_untracked: bool,
        _keep_index: bool,
        _staged_only: bool,
        _selected_paths: Option<Vec<PathBuf>>,
        _on_failure: FailureCallback,
        _window: &mut Window,
        cx: &mut App,
    ) -> bool {
        if !self.is_current_repository(repository.as_deref(), cx)
            || self.operation_busy(cx).is_some()
        {
            return false;
        }
        self.state.borrow_mut().stash_submissions += 1;
        true
    }

    fn prepare_stash_restore(
        &self,
        repository: PathBuf,
        stash: StashEntry,
        restore_index: bool,
        pop: bool,
        on_failure: FailureCallback,
        on_reviewing: ReviewingCallback,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<u64> {
        if !self.is_current_repository(Some(&repository), cx) || self.operation_busy(cx).is_some() {
            return None;
        }
        let (id, repo, operations) = {
            let mut state = self.state.borrow_mut();
            let repo = state.repository.clone()?;
            let id = state.next_preparation_id;
            state.next_preparation_id += 1;
            state.active_preparations.push(id);
            state.stash_restores += 1;
            state.operation_busy = Some(RECOVERY_PREPARING);
            state.operation_shown = None;
            (id, repo, state.operations.clone())
        };
        let state_ref = Rc::clone(&self.state);
        let stash_clone = stash.clone();
        let response = operations.submit_read(move || {
            let plan = repo.stash_apply_plan(&stash_clone, restore_index)?;
            Ok(plan)
        });
        let action_title = if pop { "Pop stash" } else { "Restore stash" };
        let preview_host = Rc::clone(&self.preview_host);
        let _ = preview_host;
        let busy_state = Rc::clone(&self.state);
        window
            .spawn(cx, async move |cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(200))
                    .await;
                let _ = cx.update(|window, _| {
                    let mut state = busy_state.borrow_mut();
                    if state.active_preparations.contains(&id)
                        && state.operation_busy == Some(RECOVERY_PREPARING)
                    {
                        state.operation_shown = Some(RECOVERY_PREPARING);
                        window.refresh();
                    }
                });
            })
            .detach();
        window
            .spawn(cx, async move |cx| {
                let result = response.await.unwrap_or_else(|_| {
                    Err(anyhow::anyhow!("Recovery preparation was interrupted."))
                });
                let _ = cx.update(|window, cx| {
                    let still_active = {
                        let mut state = state_ref.borrow_mut();
                        if state.operation_busy == Some(RECOVERY_PREPARING) {
                            state.operation_busy = None;
                            state.operation_shown = None;
                        }
                        let active = state.active_preparations.contains(&id);
                        state.active_preparations.retain(|entry| *entry != id);
                        let same_repo = state
                            .repository
                            .as_ref()
                            .is_some_and(|r| r.path() == repository);
                        active && same_repo
                    };
                    if !still_active {
                        return;
                    }
                            match result {
                        Ok(plan) => {
                            if on_reviewing(window, cx) {
                                let explanation = if pop {
                                    format!(
                                        "Apply “{}” ({}) onto {} at {} and remove it from the stash list if it applies cleanly.\n\n{}",
                                        stash.name,
                                        crate::host::short_oid(&stash.oid),
                                        plan.current.branch,
                                        crate::host::short_oid(&plan.current.head),
                                        if restore_index {
                                            "Restore the original staged state as well as working files."
                                        } else {
                                            "Restore tracked changes into the working files without recreating the stash's staged state."
                                        }
                                    )
                                } else {
                                    format!(
                                        "Restore “{}” ({}) onto {} at {}.\n\n{}",
                                        stash.name,
                                        crate::host::short_oid(&stash.oid),
                                        plan.current.branch,
                                        crate::host::short_oid(&plan.current.head),
                                        if restore_index {
                                            "Restore the original staged state as well as working files. Git may refuse if that staged state cannot be recreated safely."
                                        } else {
                                            "Restore tracked changes into the working files without recreating the stash's staged state. Saved untracked files are restored when present."
                                        }
                                    )
                                };
                                let command = if pop {
                                    gitturtle_core::RecoveryCommand::PopStash { plan }
                                } else {
                                    gitturtle_core::RecoveryCommand::ApplyStash { plan }
                                };
                                let reopen_host = TestRecoveryHost {
                                    state: Rc::clone(&state_ref),
                                    preview_host: TestPreviewHost::rc(),
                                };
                                reopen_host.confirm_git_write(
                                    action_title.into(),
                                    explanation,
                                    action_title,
                                    WriteCommand::Recovery(command.into()),
                                    None,
                                    window,
                                    cx,
                                );
                            }
                        }
                        Err(error) => {
                            on_failure(format!("{error:#}"), window, cx);
                        }
                    }
                });
            })
            .detach();
        Some(id)
    }

    fn recovery_preparation_active(&self, generation: u64, _cx: &App) -> bool {
        self.state
            .borrow()
            .active_preparations
            .contains(&generation)
    }

    fn cancel_recovery_preparation(&self, generation: u64, _cx: &mut App) {
        let mut state = self.state.borrow_mut();
        if state.active_preparations.contains(&generation) {
            state.active_preparations.retain(|id| *id != generation);
            if state.operation_busy == Some(RECOVERY_PREPARING) {
                state.operation_busy = None;
                state.operation_shown = None;
            }
        }
    }

    fn clear_stash_browser(&self, _cx: &mut App) {
        let mut state = self.state.borrow_mut();
        state.stash_browser_cleared += 1;
        *state.active_stashes.borrow_mut() = None;
    }

    fn create_branch_from_stash(
        &self,
        _browser: Entity<StashBrowser>,
        _repository: GitRepository,
        stash: StashEntry,
        _acted: Option<FocusHandle>,
        _window: &mut Window,
        _cx: &mut App,
    ) {
        self.state
            .borrow_mut()
            .create_branch_from_stash_calls
            .push(stash);
    }

    fn reopen_stashes(
        &self,
        browser: WeakEntity<StashBrowser>,
        acted: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.state.borrow_mut().reopen_stashes_calls += 1;
        if self.operation_busy(cx).is_some()
            || window.has_active_dialog(cx)
            || window.has_active_sheet(cx)
        {
            return;
        }
        let Some(browser) = browser.upgrade() else {
            return;
        };
        let focus = acted.unwrap_or_else(|| browser.read(cx).stash_focus.clone());
        show_stashes_dialog(&self.state, browser.clone(), &focus, true, window, cx);
        browser.update(cx, |browser, cx| browser.read_again(window, cx));
    }

    fn recovery_generation_next(&self, _cx: &mut App) -> Option<u64> {
        let mut state = self.state.borrow_mut();
        state.recovery_generation += 1;
        Some(state.recovery_generation)
    }

    fn recovery_generation_matches(&self, expected: u64, _cx: &App) -> bool {
        self.state.borrow().recovery_generation == expected
    }

    fn report_operation_error(&self, error: &anyhow::Error, _cx: &mut App) {
        self.state
            .borrow_mut()
            .reported_errors
            .push(format!("{error:#}"));
    }

    fn open_lfs_download(
        &self,
        target: LfsDownloadTarget,
        asker: Asker,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        if self.operation_busy(cx).is_some() {
            return false;
        }
        self.state
            .borrow_mut()
            .opened_lfs_downloads
            .push((target, asker));
        window.open_alert_dialog(cx, |dialog, _, _| {
            dialog
                .title("Download LFS object")
                .child(div().debug_selector(|| "lfs-download-file".into()))
        });
        true
    }

    fn observe_lfs_downloads(
        &self,
        browser: WeakEntity<SeriesBrowser>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Subscription> {
        let signal = {
            let mut state = self.state.borrow_mut();
            state
                .lfs_signal
                .get_or_insert_with(|| cx.new(|_| ()))
                .clone()
        };
        Some(window.observe(&signal, cx, move |_, window, cx| {
            let _ = browser.update(cx, |browser, cx| browser.follow_download(window, cx));
        }))
    }

    fn lfs_download_status(&self, asker: Asker, _cx: &App) -> LfsDownloadHostStatus {
        let state = self.state.borrow();
        if state.lfs_running.is_some() || state.lfs_ended.is_some() {
            LfsDownloadHostStatus {
                running_for_asker: state.lfs_running == Some(asker),
                operation_busy: state.operation_busy.is_some(),
                operation_shown: state.operation_shown,
                operation_progress: state.lfs_progress.clone(),
                ended: state
                    .lfs_ended
                    .as_ref()
                    .filter(|(by, _)| *by == asker)
                    .map(|(_, failure)| failure.clone()),
                cancelling: state.lfs_cancelling,
            }
        } else {
            state.lfs_status.clone()
        }
    }

    fn lfs_download_left(&self, asker: Asker, _cx: &mut App) {
        let mut state = self.state.borrow_mut();
        state.lfs_left += 1;
        if state.lfs_running == Some(asker) {
            state.lfs_running = Some(Asker::Compare);
        }
        if state.lfs_ended.as_ref().is_some_and(|(by, _)| *by == asker) {
            state.lfs_ended = None;
        }
    }

    fn cancel_lfs_download_operation(&self, asker: Asker, _window: &mut Window, cx: &mut App) {
        {
            let mut state = self.state.borrow_mut();
            state.cancelled_lfs += 1;
            if state.lfs_running == Some(asker) {
                state.lfs_cancelling = true;
                let words = state
                    .lfs_cancelling_words
                    .unwrap_or(gitturtle_ui::controls::CANCELLING_PROGRESS);
                state.lfs_progress = Some(words.to_owned());
            }
        }
        self.notify_lfs(cx);
    }

    fn edit_commits_refusal(
        &self,
        repo_path: &Path,
        _window: &Window,
        cx: &App,
    ) -> Option<(gpui_kit::SharedString, bool)> {
        if let Some(refusal) = self.state.borrow().edit_commits_refusal.clone() {
            return Some(refusal);
        }
        let (refused, dimmed) =
            crate::host::RecoveryHost::dialog_refusal(self, Some(repo_path), cx);
        refused.then(|| (self.busy_reason(cx).into(), dimmed))
    }

    fn open_interactive_rebase(&self, _window: &mut Window, _cx: &mut App) {
        self.state.borrow_mut().interactive_rebase_opened += 1;
    }

    fn start_publication_check(
        &self,
        _repo: GitRepository,
        _review: Arc<RewriteReview>,
        remote: String,
        branch: String,
        _browser: WeakEntity<SeriesBrowser>,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<crate::PublicationCheckStarted> {
        self.state
            .borrow_mut()
            .publication_checks
            .push((remote, branch));
        Some(crate::PublicationCheckStarted { control: None })
    }

    fn focus_workspace(&self, _window: &mut Window, _cx: &mut App) {
        self.state.borrow_mut().focused_workspace += 1;
    }

    fn short_date(&self, timestamp: i64) -> String {
        format!("t{timestamp}")
    }

    fn full_date(&self, timestamp: i64) -> String {
        format!("timestamp {timestamp}")
    }
}

impl InteractiveRebaseHost for TestRecoveryHost {
    fn dialog_refusal(&self, path: Option<&Path>, cx: &App) -> (bool, bool) {
        RecoveryHost::dialog_refusal(self, path, cx)
    }

    fn close_rebase_dialog(&self, _path: Option<&Path>, window: &mut Window, cx: &mut App) {
        window.close_dialog(cx);
        window.refresh();
        if let Some(focus) = self.state.borrow().root_focus.clone() {
            focus.focus(window, cx);
        }
    }

    fn focus_ring_shows(&self, focus: &FocusHandle, cx: &App) -> bool {
        let _ = cx;
        self.state
            .borrow()
            .focus_ring
            .as_ref()
            .is_some_and(|ring| ring.shows(focus))
    }

    fn read_rebase_plan(
        &self,
        path: Option<&Path>,
        base: String,
        on_done: RebasePlanCallback,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        if !self.is_current_repository(path, cx) || self.operation_busy(cx).is_some() {
            return false;
        }
        let Some(repo) = self.state.borrow().repository.clone() else {
            return false;
        };
        let operations = self.state.borrow().operations.clone();
        let response = operations.submit_read(move || repo.interactive_rebase_plan(&base));
        let state_ref = Rc::clone(&self.state);
        state_ref.borrow_mut().operation_busy = Some(crate::interactive_rebase::PREPARING);
        let expected_path = path.map(Path::to_owned);
        window
            .spawn(cx, async move |cx| {
                let result = response.await.unwrap_or_else(|_| {
                    Err(anyhow::anyhow!(
                        "Rebase preparation was interrupted. Review the sequence again."
                    ))
                });
                let _ = cx.update(|window, cx| {
                    {
                        let mut state = state_ref.borrow_mut();
                        if state.operation_busy == Some(crate::interactive_rebase::PREPARING) {
                            state.operation_busy = None;
                        }
                    }
                    let current = state_ref
                        .borrow()
                        .repository
                        .as_ref()
                        .map(|r| r.path().to_owned());
                    if current == expected_path {
                        on_done(result, window, cx);
                    }
                });
            })
            .detach();
        true
    }

    fn confirm_rebase_start(
        &self,
        path: Option<&Path>,
        explanation: String,
        command: WriteCommand,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        if !self.is_current_repository(path, cx) || self.operation_busy(cx).is_some() {
            return false;
        }
        window.close_dialog(cx);
        self.confirm_git_write(
            "Start interactive rebase".into(),
            explanation,
            "Start rebase",
            command,
            None,
            window,
            cx,
        );
        window.refresh();
        true
    }

    fn persist_recovery_draft(
        &self,
        key: gitturtle_prefs::recovery_drafts::Key,
        value: Option<String>,
        _window: &mut Window,
        _cx: &mut App,
    ) {
        self.state.borrow_mut().persisted_drafts.push((key, value));
    }

    fn confirm_rebase_continue(
        &self,
        path: &Path,
        explanation: String,
        command: WriteCommand,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        if !self.is_current_repository(Some(path), cx) || self.operation_busy(cx).is_some() {
            return false;
        }
        window.close_dialog(cx);
        self.confirm_git_write(
            "Continue interactive rebase".into(),
            explanation,
            "Continue rebase",
            command,
            None,
            window,
            cx,
        );
        window.refresh();
        true
    }

    fn open_rewrite_review(&self, _window: &mut Window, _cx: &mut App) {
        self.state.borrow_mut().interactive_rebase_opened += 1;
    }
}

enum WorkerJob {
    Changes {
        repo: GitRepository,
        oid: String,
        parent: usize,
        reply: oneshot::Sender<anyhow::Result<Vec<FileChange>>>,
    },
    Preview {
        repo: GitRepository,
        file: FileChange,
        reply: oneshot::Sender<anyhow::Result<Arc<ReviewContent>>>,
    },
}

struct WorkerGate {
    jobs: VecDeque<WorkerJob>,
    held: bool,
    running: bool,
    closed: bool,
}

/// Standalone [`ReviewWorker`] backed by a dedicated OS thread with test hold
/// and idle-wait primitives.
pub struct TestReviewWorker {
    gate: Arc<(Mutex<WorkerGate>, Condvar)>,
    cancelled: Arc<AtomicBool>,
}

struct HoldGuard(Arc<(Mutex<WorkerGate>, Condvar)>);

impl Drop for HoldGuard {
    fn drop(&mut self) {
        let (lock, cv) = &*self.0;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        guard.held = false;
        cv.notify_all();
    }
}

impl Default for TestReviewWorker {
    fn default() -> Self {
        Self::new()
    }
}

impl TestReviewWorker {
    pub fn new() -> Self {
        let gate = Arc::new((
            Mutex::new(WorkerGate {
                jobs: VecDeque::new(),
                held: false,
                running: false,
                closed: false,
            }),
            Condvar::new(),
        ));
        let cancelled = Arc::new(AtomicBool::new(false));
        let worker_gate = Arc::clone(&gate);
        let worker_cancel = Arc::clone(&cancelled);
        let _ = std::thread::Builder::new()
            .name("gitturtle-recovery-test-worker".into())
            .spawn(move || {
                loop {
                    let job = {
                        let (lock, cv) = &*worker_gate;
                        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                        guard.running = false;
                        cv.notify_all();
                        while (guard.held || guard.jobs.is_empty()) && !guard.closed {
                            guard = cv.wait(guard).unwrap_or_else(|e| e.into_inner());
                        }
                        if guard.closed {
                            break;
                        }
                        let Some(job) = guard.jobs.pop_front() else {
                            continue;
                        };
                        guard.running = true;
                        job
                    };
                    match job {
                        WorkerJob::Changes {
                            repo,
                            oid,
                            parent,
                            reply,
                        } => {
                            let res = if worker_cancel.load(Ordering::Acquire) {
                                Err(anyhow::anyhow!("cancelled"))
                            } else {
                                repo.changes_with_renames(&oid, parent)
                            };
                            let _ = reply.send(res);
                        }
                        WorkerJob::Preview { repo, file, reply } => {
                            let res = if worker_cancel.load(Ordering::Acquire) {
                                Err(anyhow::anyhow!("cancelled"))
                            } else {
                                prepare_test_review_content(&repo, &file)
                            };
                            let _ = reply.send(res);
                        }
                    }
                }
            });
        Self { gate, cancelled }
    }
}

impl Drop for TestReviewWorker {
    fn drop(&mut self) {
        let (lock, cv) = &*self.gate;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        guard.closed = true;
        guard.held = false;
        cv.notify_all();
    }
}

impl ReviewWorker for TestReviewWorker {
    fn submit_changes(
        &self,
        repo: GitRepository,
        oid: String,
        parent: usize,
    ) -> oneshot::Receiver<anyhow::Result<Vec<FileChange>>> {
        let (tx, rx) = oneshot::channel();
        self.cancelled.store(false, Ordering::Release);
        let (lock, cv) = &*self.gate;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        guard.jobs.push_back(WorkerJob::Changes {
            repo,
            oid,
            parent,
            reply: tx,
        });
        cv.notify_all();
        rx
    }

    fn submit_preview(
        &self,
        repo: GitRepository,
        file: FileChange,
    ) -> oneshot::Receiver<anyhow::Result<Arc<ReviewContent>>> {
        let (tx, rx) = oneshot::channel();
        self.cancelled.store(false, Ordering::Release);
        let (lock, cv) = &*self.gate;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        guard.jobs.push_back(WorkerJob::Preview {
            repo,
            file,
            reply: tx,
        });
        cv.notify_all();
        rx
    }

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    fn wait_idle(&self) {
        let (lock, cv) = &*self.gate;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        while guard.running || (!guard.held && !guard.jobs.is_empty()) {
            guard = cv.wait(guard).unwrap_or_else(|e| e.into_inner());
        }
    }

    fn hold(&self) -> Box<dyn Any> {
        let (lock, cv) = &*self.gate;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        guard.held = true;
        cv.notify_all();
        Box::new(HoldGuard(Arc::clone(&self.gate)))
    }
}

fn read_side_bytes(
    repo: &GitRepository,
    oid: Option<&str>,
    _path: Option<&Path>,
) -> anyhow::Result<Option<Vec<u8>>> {
    let Some(oid) = oid else {
        return Ok(None);
    };
    match repo.blob_bounded(oid, MAX_INPUT_BYTES, None)? {
        BoundedBlob::Bytes(bytes) => {
            if let Some(pointer) = detect_lfs_pointer(&bytes)
                && let gitturtle_core::LocalLfsObject::Verified(object) =
                    repo.local_lfs_read(&pointer.oid, pointer.size, MAX_INPUT_BYTES)?
            {
                return Ok(Some(object));
            }
            Ok(Some(bytes))
        }
        BoundedBlob::TooLarge { .. } => Ok(None),
    }
}

fn prepare_test_image_side(
    repo: &GitRepository,
    oid: Option<&str>,
    path: Option<&Path>,
) -> Box<ImageSide> {
    let name = path
        .and_then(|p| p.file_name())
        .and_then(|s| s.to_str())
        .unwrap_or("image");
    match (oid, read_side_bytes(repo, oid, path)) {
        (None, _) => Box::new(ImageSide {
            animation: None,
            captured: None,
            system_preview: None,
            literal_source: None,
            image: None,
            render: None,
            message: Some("Absent on this side".into()),
            bytes: 0,
            lfs_pointer: None,
        }),
        (Some(_), Ok(Some(bytes))) => {
            let captured: Arc<[u8]> = Arc::from(bytes.as_slice());
            let system_preview = gitturtle_preview_ui::system_preview::offer(&bytes, &|| Ok(()))
                .ok()
                .flatten();
            match gitturtle_preview::decode_image(&bytes, name, 2048) {
                Ok(decoded) => {
                    let meta = ImageMetadata {
                        width: decoded.width,
                        height: decoded.height,
                        original_width: decoded.original_width,
                        original_height: decoded.original_height,
                        format: decoded.format.clone(),
                    };
                    let render = render_image(decoded).ok();
                    Box::new(ImageSide {
                        animation: None,
                        captured: Some(captured),
                        system_preview,
                        literal_source: None,
                        image: Some(meta),
                        render,
                        message: None,
                        bytes: bytes.len(),
                        lfs_pointer: None,
                    })
                }
                Err(error) => Box::new(ImageSide {
                    animation: None,
                    captured: Some(captured),
                    system_preview,
                    literal_source: None,
                    image: None,
                    render: None,
                    message: Some(format!("{error:#}")),
                    bytes: bytes.len(),
                    lfs_pointer: None,
                }),
            }
        }
        (Some(_), Ok(None)) => Box::new(ImageSide {
            animation: None,
            captured: None,
            system_preview: None,
            literal_source: None,
            image: None,
            render: None,
            message: Some("Image unavailable".into()),
            bytes: 0,
            lfs_pointer: None,
        }),
        (Some(_), Err(error)) => Box::new(ImageSide {
            animation: None,
            captured: None,
            system_preview: None,
            literal_source: None,
            image: None,
            render: None,
            message: Some(format!("{error:#}")),
            bytes: 0,
            lfs_pointer: None,
        }),
    }
}

fn prepare_test_rich_side(
    repo: &GitRepository,
    oid: Option<&str>,
    path: Option<&Path>,
    fallback: &Path,
) -> Side {
    let target = path.unwrap_or(fallback);
    match (oid, read_side_bytes(repo, oid, path)) {
        (None, _) => Side::unavailable(target, false, None),
        (Some(_), Ok(Some(bytes))) => Side::prepare(bytes, target, || Ok(()))
            .unwrap_or_else(|error| Side::unavailable(target, true, Some(format!("{error:#}")))),
        (Some(_), Ok(None)) => Side::unavailable(target, true, None),
        (Some(_), Err(error)) => Side::unavailable(target, true, Some(format!("{error:#}"))),
    }
}

pub fn prepare_test_review_content(
    repo: &GitRepository,
    file: &FileChange,
) -> anyhow::Result<Arc<ReviewContent>> {
    let path = file.path();
    let is_pdf = path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"));
    if is_pdf || gitturtle_preview::model3d::is_model_path(path) {
        let old = prepare_test_rich_side(
            repo,
            file.old_oid.as_deref(),
            file.old_path.as_deref(),
            path,
        );
        let new = prepare_test_rich_side(
            repo,
            file.new_oid.as_deref(),
            file.new_path.as_deref(),
            path,
        );
        return Ok(Arc::new(ReviewContent::Rich(rich_preview::Comparison {
            old: Arc::new(old),
            new: Arc::new(new),
        })));
    }
    if gitturtle_preview::is_image_path(path) {
        let old = prepare_test_image_side(repo, file.old_oid.as_deref(), file.old_path.as_deref());
        let new = prepare_test_image_side(repo, file.new_oid.as_deref(), file.new_path.as_deref());
        return Ok(Arc::new(ReviewContent::Images { old, new }));
    }
    let sources =
        repo.text_preview_with_algorithm(file, gitturtle_core::DiffAlgorithm::default())?;
    let resolved = repo.resolved_lfs_text(file, &sources.old, &sources.new)?;
    let (preview, old_bytes, new_bytes) = match resolved.text {
        Some(lfs_sources) => (lfs_sources.preview, lfs_sources.old, lfs_sources.new),
        None => (sources.preview, sources.old, sources.new),
    };
    let mut content = match preview {
        TextPreview::Patch(patch) => {
            let old = String::from_utf8(old_bytes)?;
            let new = String::from_utf8(new_bytes)?;
            let presentation = Arc::new(PatchPresentation::prepare(&patch));
            ReviewContent::Text {
                diagrams: None,
                patch,
                old,
                new,
                presentation,
                lfs_missing: resolved.missing,
                lfs_failed: resolved.failed,
            }
        }
        TextPreview::Binary => ReviewContent::Notice("Binary or non-UTF-8 file changed.".into()),
        TextPreview::TooLarge {
            old_bytes,
            new_bytes,
        } => ReviewContent::Notice(format!("Large file · {old_bytes} -> {new_bytes} bytes")),
        TextPreview::Submodule { old_oid, new_oid } => ReviewContent::Notice(format!(
            "Submodule {} -> {}",
            old_oid.as_deref().unwrap_or("Absent"),
            new_oid.as_deref().unwrap_or("Absent")
        )),
    };
    if let ReviewContent::Text {
        diagrams,
        old,
        new,
        lfs_failed,
        ..
    } = &mut content
    {
        let mermaid_theme = gitturtle_preview::mermaid::MermaidTheme::Dark;
        if let Some(markdown) = gitturtle_preview_ui::markdown_view::prepare_with_theme(
            old,
            new,
            file,
            *lfs_failed,
            resolved.pointers,
            mermaid_theme,
            || Ok(()),
        )? {
            *diagrams = markdown.diagrams().map(Arc::new);
        } else {
            *diagrams = rich_preview::prepare_mermaid_with_theme(
                old,
                new,
                file,
                *lfs_failed,
                mermaid_theme,
                || Ok(()),
            )?
            .map(Arc::new);
        }
    }
    Ok(Arc::new(content))
}

pub fn git(path: &Path, args: &[&str]) {
    let output = std::process::Command::new("git")
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgSign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .current_dir(path)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env(
            gitturtle_core::test_fixture::FSYNC_NONE_ENV.0,
            gitturtle_core::test_fixture::FSYNC_NONE_ENV.1,
        )
        .output()
        .expect("git test command spawned");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

pub fn fixture_repository(directory: PathBuf) -> GitRepository {
    gitturtle_core::test_fixture::init_fixture_repo(&directory)
        .expect("fixture repository initializes");
    GitRepository::open(&directory).expect("fixture repository opens")
}

pub fn tagged_repository(directory: &Path) -> GitRepository {
    let repo = fixture_repository(directory.join("repository"));
    for index in 0..3 {
        let message = format!("Commit {index}");
        git(
            repo.path(),
            &["commit", "--quiet", "--allow-empty", "-m", &message],
        );
        git(repo.path(), &["tag", &format!("v0.{index}")]);
    }
    repo
}

pub fn add_remotes(fixture: &Path, repo: &GitRepository, count: usize) {
    for index in 0..count {
        let bare = fixture.join(format!("remote-{index:02}.git"));
        let bare_str = bare.to_str().expect("UTF-8 bare path");
        git(fixture, &["init", "--quiet", "--bare", bare_str]);
        git(
            repo.path(),
            &["remote", "add", &format!("remote-{index:02}"), bare_str],
        );
    }
}

pub fn selectors(name: &str, count: usize) -> Vec<&'static str> {
    (0..count)
        .map(|index| &*format!("{name}-{index}").leak())
        .collect()
}

pub fn draw(cx: &mut VisualTestContext) {
    gitturtle_ui::scroll_cue::settling::reset();
    gitturtle_ui::test_support::draw(cx);
}

pub fn frame(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
}

pub fn rendered(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("rendered {selector}"))
}

pub fn logical(bounds: Bounds<ScaledPixels>, scale: f32) -> Bounds<Pixels> {
    let logical = |value: ScaledPixels| px(value.as_f32() / scale);
    Bounds::from_corners(
        point(logical(bounds.left()), logical(bounds.top())),
        point(logical(bounds.right()), logical(bounds.bottom())),
    )
}

pub fn park_pointer(cx: &mut VisualTestContext) {
    cx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::default());
    draw(cx);
}

pub fn hovered_tooltips(cx: &mut VisualTestContext, selector: &'static str) -> usize {
    const SHOW_DELAY: std::time::Duration = std::time::Duration::from_millis(500);
    let popover = cx.read(|cx| Background::from(Theme::global(cx).tokens.popover));
    let popups = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| quad.background == popover)
                .map(|quad| quad.bounds)
                .collect::<Vec<_>>()
        })
    };
    let before = popups(cx);
    let control = rendered(cx, selector);
    cx.simulate_mouse_move(control.center(), None, Modifiers::default());
    cx.executor().advance_clock(SHOW_DELAY);
    draw(cx);
    let shown = popups(cx)
        .into_iter()
        .filter(|popup| !before.contains(popup))
        .count();
    cx.simulate_mouse_move(point(px(-1.), px(-1.)), None, Modifiers::default());
    cx.executor().advance_clock(SHOW_DELAY);
    draw(cx);
    shown
}

pub fn content_mask(cx: &mut VisualTestContext, control: &'static str) -> Bounds<Pixels> {
    let surface = rendered(cx, control);
    cx.simulate_mouse_move(surface.center(), None, Modifiers::default());
    draw(cx);
    cx.update(|window, _| {
        let scale = window.scale_factor();
        let device = px(1. / scale);
        let masks = window
            .painted_quads()
            .into_iter()
            .filter(|quad| {
                let drawn = logical(quad.bounds, scale);
                !quad.background.is_transparent()
                    && [
                        (drawn.left(), surface.left()),
                        (drawn.top(), surface.top()),
                        (drawn.right(), surface.right()),
                        (drawn.bottom(), surface.bottom()),
                    ]
                    .into_iter()
                    .all(|(drawn, expected)| (drawn - expected).abs() < device)
            })
            .map(|quad| logical(quad.content_mask.bounds, scale))
            .collect::<Vec<_>>();
        match masks.as_slice() {
            [mask, rest @ ..] if rest.iter().all(|other| other == mask) => *mask,
            _ => panic!("one hovered fill of {control} at {surface:?}, masked by {masks:?}"),
        }
    })
}

pub fn holds(mask: Bounds<Pixels>, ring: Bounds<Pixels>) -> bool {
    let slack = px(0.01);
    mask.left() <= ring.left() + slack
        && mask.top() <= ring.top() + slack
        && mask.right() + slack >= ring.right()
        && mask.bottom() + slack >= ring.bottom()
}

fn layout(
    cx: &mut VisualTestContext,
    selectors: &[&'static str],
    ring: KitFocusRing,
) -> (Vec<Bounds<Pixels>>, Vec<Bounds<Pixels>>) {
    let mut quads: Vec<Bounds<Pixels>> = cx.update(|window, cx| {
        let scale = window.scale_factor();
        let color = Theme::global(cx).ring.alpha(ring.opacity);
        let width = ring.width;
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| {
                let widths = quad.border_widths;
                !(width > px(0.)
                    && quad.background.is_transparent()
                    && quad.border_color == color
                    && [widths.top, widths.right, widths.bottom, widths.left]
                        .into_iter()
                        .all(|side| (side.as_f32() / scale - f32::from(width)).abs() < 0.01))
            })
            .map(|quad| logical(quad.bounds, scale))
            .collect()
    });
    let key = |bounds: &Bounds<Pixels>| {
        (
            bounds.left(),
            bounds.top(),
            bounds.size.width,
            bounds.size.height,
        )
    };
    quads.sort_by(|a, b| key(a).partial_cmp(&key(b)).expect("finite bounds"));
    let elements = selectors
        .iter()
        .map(|selector| rendered(cx, selector))
        .collect();
    (quads, elements)
}

fn first_move(
    (before_quads, before_elements): &(Vec<Bounds<Pixels>>, Vec<Bounds<Pixels>>),
    (after_quads, after_elements): &(Vec<Bounds<Pixels>>, Vec<Bounds<Pixels>>),
    selectors: &[&'static str],
) -> Option<String> {
    if before_quads.len() != after_quads.len() {
        return Some(format!(
            "the painted quads: {} instead of {}",
            after_quads.len(),
            before_quads.len()
        ));
    }
    let quad = before_quads
        .iter()
        .zip(after_quads)
        .enumerate()
        .find(|(_, (before, after))| before != after)
        .map(|(index, (before, after))| {
            format!("painted quad {index} from {before:?} to {after:?}")
        });
    quad.or_else(|| {
        selectors
            .iter()
            .zip(before_elements.iter().zip(after_elements))
            .find(|(_, (before, after))| before != after)
            .map(|(selector, (before, after))| format!("{selector} from {before:?} to {after:?}"))
    })
}

fn wheel(cx: &mut VisualTestContext, position: Point<Pixels>) {
    scroll_down(cx, position, ScrollDelta::Lines(point(0., -3.)));
}

pub fn scroll_down(cx: &mut VisualTestContext, position: Point<Pixels>, delta: ScrollDelta) {
    cx.simulate_mouse_move(position, None, Modifiers::default());
    draw(cx);
    cx.simulate_event(ScrollEvent {
        position,
        delta,
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
        source: Default::default(),
    });
    draw(cx);
}

pub fn install_ring(
    cx: &mut VisualTestContext,
    _host: &TestRecoveryHost,
    notify: &Entity<TestWindowRoot>,
    ring: KitFocusRing,
) {
    cx.update(|window, cx| {
        Theme::global_mut(cx).button_focus_ring = ring;
        notify.update(cx, |_, cx| cx.notify());
        window.refresh();
    });
    draw(cx);
}

pub fn assert_rings_whole(cx: &mut VisualTestContext, controls: &[&'static str]) {
    let installed = cx.read(|cx| Theme::global(cx).button_focus_ring);
    assert_eq!(installed, appearance::BUTTON_FOCUS_RING);
    let footprint = installed.gap + installed.width;
    let mut clipped = Vec::new();
    for &control in controls {
        let mask = content_mask(cx, control);
        let ring = rendered(cx, control).dilate(footprint);
        if !holds(mask, ring) {
            clipped.push(format!("{control}: ring {ring:?}, mask {mask:?}"));
        }
    }
    assert!(
        clipped.is_empty(),
        "rings lie outside their content masks:\n{}",
        clipped.join("\n")
    );
}

pub fn assert_room_moves_nothing(
    cx: &mut VisualTestContext,
    host: &TestRecoveryHost,
    notify: &Entity<TestWindowRoot>,
    controls: &[&'static str],
    fixed: &[&'static str],
) {
    let installed = cx.read(|cx| Theme::global(cx).button_focus_ring);
    let footprint = installed.gap + installed.width;
    let selectors = [controls, fixed].concat();
    park_pointer(cx);
    let with_room = layout(cx, &selectors, installed);
    install_ring(
        cx,
        host,
        notify,
        KitFocusRing {
            width: px(0.),
            gap: px(0.),
            ..installed
        },
    );
    park_pointer(cx);
    let without_room = layout(cx, &selectors, installed);
    if let Some(moved) = first_move(&without_room, &with_room, &selectors) {
        panic!("the room moves {moved}");
    }
    for &control in controls {
        let mask = content_mask(cx, control);
        let ring = rendered(cx, control).dilate(footprint);
        assert!(
            !holds(mask, ring),
            "without room the ring around {control}, {ring:?}, is clipped to {mask:?}"
        );
    }
    install_ring(cx, host, notify, installed);
}

pub fn assert_room_for_rings(
    cx: &mut VisualTestContext,
    host: &TestRecoveryHost,
    notify: &Entity<TestWindowRoot>,
    controls: &[&'static str],
    fixed: &[&'static str],
) {
    assert_rings_whole(cx, controls);
    let installed = cx.read(|cx| Theme::global(cx).button_focus_ring);
    let selectors = [controls, fixed].concat();
    park_pointer(cx);
    let with_room = layout(cx, &selectors, installed);
    for &control in controls {
        let center = rendered(cx, control).center();
        wheel(cx, center);
        park_pointer(cx);
        let after = layout(cx, &selectors, installed);
        if let Some(moved) = first_move(&with_room, &after, &selectors) {
            panic!("a wheel step over {control} scrolls content that fits: it moves {moved}");
        }
    }
    assert_room_moves_nothing(cx, host, notify, controls, fixed);
}

pub fn assert_ring_painted(cx: &mut VisualTestContext, selector: &'static str, at: &str) {
    let control = rendered(cx, selector);
    let ring = cx.read(|cx| Theme::global(cx).button_focus_ring);
    let around = control.dilate(ring.gap + ring.width);
    let painted = cx.update(|window, _| {
        let scale = window.scale_factor();
        window.painted_quads().into_iter().any(|quad| {
            let near = |device: ScaledPixels, logical: Pixels| {
                (device.as_f32() - logical.as_f32() * scale).abs() <= 1.
            };
            quad.border_widths.top.as_f32() > 0.
                && !quad.border_color.is_transparent()
                && near(quad.bounds.left(), around.left())
                && near(quad.bounds.top(), around.top())
                && near(quad.bounds.right(), around.right())
                && near(quad.bounds.bottom(), around.bottom())
        })
    });
    assert!(
        painted,
        "{at}: {selector} {control:?} draws its ring {around:?}"
    );
}

pub fn set_interface_text_size(
    cx: &mut VisualTestContext,
    notify: &Entity<TestWindowRoot>,
    interface: u8,
) {
    cx.update(|window, cx| {
        appearance::apply_text_sizes(interface, DEFAULT_CODE_TEXT_SIZE, window, cx);
        notify.update(cx, |_, cx| cx.notify());
    });
    draw(cx);
    park_pointer(cx);
}

fn scrollbar_track(cx: &mut VisualTestContext, list: &'static str, room: Pixels) -> Bounds<Pixels> {
    let column = rendered(cx, list).dilate(-room);
    Bounds::from_corners(
        point(column.right() - Scrollbar::width(), column.top()),
        column.bottom_right(),
    )
}

pub fn painted_thumb(cx: &mut VisualTestContext, track: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
    let thumbs: Vec<_> = cx.update(|window, _| {
        let scale = window.scale_factor();
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| !quad.background.is_transparent())
            .map(|quad| logical(quad.bounds, scale))
            .filter(|fill| holds(track, *fill) && fill.size.height < track.size.height - px(0.5))
            .collect()
    });
    assert!(thumbs.len() <= 1, "one thumb in {track:?}, not {thumbs:?}");
    thumbs.first().copied()
}

pub fn painted_thumb_fill(cx: &mut VisualTestContext, track: Bounds<Pixels>) -> Option<Background> {
    let thumbs: Vec<_> = cx.update(|window, _| {
        let scale = window.scale_factor();
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| !quad.background.is_transparent())
            .filter(|quad| {
                let fill = logical(quad.bounds, scale);
                holds(track, fill) && fill.size.height < track.size.height - px(0.5)
            })
            .map(|quad| quad.background)
            .collect()
    });
    assert!(thumbs.len() <= 1, "one thumb in {track:?}, not {thumbs:?}");
    thumbs.first().copied()
}

pub fn painted_track_fill(cx: &mut VisualTestContext, track: Bounds<Pixels>) -> Option<Background> {
    let fills: Vec<_> = cx.update(|window, _| {
        let scale = window.scale_factor();
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| !quad.background.is_transparent())
            .filter(|quad| {
                let fill = logical(quad.bounds, scale);
                holds(track, fill) && fill.size.height >= track.size.height - px(0.5)
            })
            .map(|quad| quad.background)
            .collect()
    });
    assert!(fills.len() <= 1, "one track in {track:?}, not {fills:?}");
    fills.first().copied()
}

pub fn scroll_list_to(cx: &mut VisualTestContext, scroll: &ScrollHandle, fraction: f32) {
    let end = scroll.max_offset().y;
    scroll.set_offset(point(px(0.), -end * fraction));
    cx.update(|window, _| window.refresh());
    draw(cx);
    park_pointer(cx);
}

pub fn assert_scroll_cue(
    cx: &mut VisualTestContext,
    notify: &Entity<TestWindowRoot>,
    scroll: &ScrollHandle,
    list: &'static str,
    room: Pixels,
    rows: &[&'static str],
) {
    let ring = cx.read(|cx| Theme::global(cx).button_focus_ring);
    assert_eq!(ring, appearance::BUTTON_FOCUS_RING);
    let footprint = ring.gap + ring.width;
    for size in [13, 18] {
        set_interface_text_size(cx, notify, size);
        scroll_list_to(cx, scroll, 0.);
        assert!(
            scroll.max_offset().y > px(0.),
            "at {size} pt the rows of {list} overflow it"
        );
        let track = scrollbar_track(cx, list, room);
        let covered: Vec<_> = rows
            .iter()
            .map(|row| (row, rendered(cx, row).dilate(footprint)))
            .filter(|(_, ring)| ring.intersects(&track) && ring.right() > track.left() + px(0.01))
            .collect();
        assert!(
            covered.is_empty(),
            "at {size} pt the track {track:?} of {list} overlaps rings {covered:?}"
        );

        let top = painted_thumb(cx, track)
            .unwrap_or_else(|| panic!("at {size} pt {list} paints a thumb at its top"));
        let inset = top.top() - track.top();
        assert!(
            inset >= px(0.) && inset < px(8.),
            "at its top the thumb {top:?} starts with the track {track:?} of {list}"
        );
        for fraction in [0.5, 1.] {
            scroll_list_to(cx, scroll, fraction);
            let thumb = painted_thumb(cx, track).unwrap_or_else(|| {
                panic!("at {size} pt {list} paints a thumb scrolled to {fraction}")
            });
            let travel = track.size.height - thumb.size.height - inset * 2.;
            let along = (thumb.top() - track.top() - inset) / travel;
            assert!(
                (along - fraction).abs() < 0.02,
                "at {size} pt, scrolled to {fraction} of its reach, the thumb {thumb:?} of \
                 {list} lies {along} along its track {track:?}"
            );
        }
        let end = painted_thumb(cx, track).expect("a thumb at the end");
        assert!(
            (track.bottom() - end.bottom() - inset).abs() < px(0.5),
            "at its end the thumb {end:?} ends with the track {track:?} of {list}"
        );
        scroll_list_to(cx, scroll, 0.);
    }
    set_interface_text_size(cx, notify, DEFAULT_INTERFACE_TEXT_SIZE);
}

pub fn assert_no_scroll_cue(
    cx: &mut VisualTestContext,
    notify: &Entity<TestWindowRoot>,
    list: &'static str,
    room: Pixels,
    rows: &[&'static str],
) {
    let inset = room;
    for size in [13, 18] {
        set_interface_text_size(cx, notify, size);
        let track = scrollbar_track(cx, list, room);
        assert_eq!(
            painted_thumb(cx, track),
            None,
            "at {size} pt {list} paints a thumb"
        );
        let bounds = rendered(cx, list);
        for row in rows {
            let row_bounds = rendered(cx, row);
            assert!(
                (row_bounds.left() - bounds.left() - inset).abs() < px(0.01)
                    && (bounds.right() - row_bounds.right() - inset).abs() < px(0.01),
                "at {size} pt {row} {row_bounds:?} lies {inset:?} inside {list} {bounds:?}"
            );
        }
    }
    set_interface_text_size(cx, notify, DEFAULT_INTERFACE_TEXT_SIZE);
}

pub fn kit_dialog_footer_gap(cx: &mut TestAppContext) -> Pixels {
    struct Blank;
    impl Render for Blank {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().size_full()
        }
    }
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
    });
    let (_, cx) = cx.add_window_view(|window, cx| Root::new(cx.new(|_| Blank), window, cx));
    cx.update(|window, cx| {
        window.open_alert_dialog(cx, |dialog, _, _| {
            dialog
                .child(div().debug_selector(|| "probe-body".into()).h(px(80.)))
                .footer(div().debug_selector(|| "probe-footer".into()).h(px(80.)))
        })
    });
    draw(cx);
    rendered(cx, "probe-footer").top() - rendered(cx, "probe-body").bottom()
}

pub fn first_frame_fades(
    cx: &mut VisualTestContext,
    list: Bounds<Pixels>,
    input: impl FnOnce(&mut Window, &mut App),
) -> (Option<Pixels>, Option<Pixels>) {
    cx.update(|window, cx| {
        input(window, cx);
        window.draw(cx).clear(cx);
        fades_in(window, cx, list)
    })
}

pub fn painted_fades(
    cx: &mut VisualTestContext,
    list: Bounds<Pixels>,
) -> (Option<Pixels>, Option<Pixels>) {
    cx.update(|window, cx| fades_in(window, cx, list))
}

pub fn painted_fades_on(
    cx: &mut VisualTestContext,
    list: Bounds<Pixels>,
    surface: u32,
) -> (Option<Pixels>, Option<Pixels>) {
    cx.update(|window, _| fades_over(window, list, surface))
}

pub fn fades_in(
    window: &Window,
    cx: &App,
    list: Bounds<Pixels>,
) -> (Option<Pixels>, Option<Pixels>) {
    fades_over(window, list, appearance::palette(cx).canvas)
}

fn fades_over(
    window: &Window,
    list: Bounds<Pixels>,
    surface: u32,
) -> (Option<Pixels>, Option<Pixels>) {
    let surface: Hsla = rgb(surface).into();
    let toward = |angle: f32| {
        linear_gradient(
            angle,
            linear_color_stop(surface.opacity(0.), 0.),
            linear_color_stop(surface, 1.),
        )
    };
    let (up, down) = (toward(0.), toward(180.));
    let near = |a: Pixels, b: Pixels| (a - b).abs() < px(0.5);
    let scale = window.scale_factor();
    let (mut top, mut bottom) = (None, None);
    for quad in window.painted_quads() {
        let band = logical(quad.bounds, scale);
        if !near(band.left(), list.left()) || !near(band.right(), list.right()) {
            continue;
        }
        if quad.background == up && near(band.top(), list.top()) {
            assert!(top.is_none(), "one fade along {list:?}'s top");
            top = Some(band.size.height);
        } else if quad.background == down && near(band.bottom(), list.bottom()) {
            assert!(bottom.is_none(), "one fade along {list:?}'s bottom");
            bottom = Some(band.size.height);
        }
    }
    (top, bottom)
}

pub fn space(cx: &mut VisualTestContext) {
    let keystroke = Keystroke::parse("space").expect("a keystroke");
    cx.simulate_event(gpui_kit::KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(gpui_kit::KeyUpEvent { keystroke });
}

pub fn enter(cx: &mut VisualTestContext, down: bool) {
    let keystroke = Keystroke::parse("enter").expect("enter keystroke");
    if down {
        cx.simulate_event(gpui_kit::KeyDownEvent {
            keystroke,
            is_held: false,
            prefer_character_input: false,
        });
    } else {
        cx.simulate_event(gpui_kit::KeyUpEvent { keystroke });
    }
}

pub fn ring_around(cx: &mut VisualTestContext, control: Bounds<Pixels>) -> Option<PaintedOutline> {
    let accent: Hsla = cx.read(|cx| rgb(appearance::palette(cx).accent).into());
    gitturtle_ui::test_support::painted_outlines_where(cx, move |color| {
        color.a > 0.
            && Hsla {
                a: accent.a,
                ..color
            } == accent
    })
    .into_iter()
    .filter(|ring| {
        ring.bounds.left() <= control.left()
            && ring.bounds.top() <= control.top()
            && ring.bounds.right() >= control.right()
            && ring.bounds.bottom() >= control.bottom()
    })
    .min_by(|a, b| {
        let area = |ring: &PaintedOutline| {
            f32::from(ring.bounds.size.width) * f32::from(ring.bounds.size.height)
        };
        area(a).total_cmp(&area(b))
    })
}

pub const REPEATS: [(&str, &[Option<bool>]); 4] = [
    ("an X11 repeat", &[Some(false)]),
    ("another X11 repeat", &[Some(false)]),
    ("a release and its press", &[None, Some(false)]),
    ("a held repeat", &[Some(true)]),
];

pub fn enter_key(cx: &mut VisualTestContext, down: Option<bool>) {
    let keystroke = Keystroke::parse("enter").expect("a keystroke");
    let input = match down {
        Some(is_held) => PlatformInput::KeyDown(gpui_kit::KeyDownEvent {
            keystroke,
            is_held,
            prefer_character_input: false,
        }),
        None => PlatformInput::KeyUp(gpui_kit::KeyUpEvent { keystroke }),
    };
    cx.update(|window, cx| window.dispatch_event(input, cx));
}

pub fn painted_popups(cx: &mut VisualTestContext) -> Vec<Bounds<ScaledPixels>> {
    let popover = cx.read(|cx| Background::from(Theme::global(cx).tokens.popover));
    cx.update(|window, _| {
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| quad.background == popover)
            .map(|quad| quad.bounds)
            .collect()
    })
}

pub fn open_tags_browser<'a>(
    cx: &'a mut TestAppContext,
    repo: &GitRepository,
) -> (
    Rc<TestRecoveryHost>,
    Entity<TestWindowRoot>,
    Entity<TagBrowser>,
    &'a mut VisualTestContext,
) {
    let (root, cx) = init_window(cx);
    let host = TestRecoveryHost::rc(Some(repo.clone()));
    let list = repo.tags().expect("read tags");
    let committed = repo.branches().is_ok_and(|b| !b.is_empty()) || !list.tags.is_empty();
    let browser = cx.update(|window, cx| {
        let dyn_host: Rc<dyn RecoveryHost> = host.clone();
        let browser = cx.new(|cx| {
            TagBrowser::new(
                dyn_host,
                Some(repo.path().to_owned()),
                list,
                committed,
                window,
                cx,
            )
        });
        let shown = browser.clone();
        window.open_alert_dialog(cx, move |dialog, window, cx| {
            build_tags_dialog(dialog, shown.clone(), window, cx)
        });
        browser
    });
    draw(cx);
    (host, root, browser, cx)
}

pub fn open_tag_details<'a>(
    cx: &'a mut TestAppContext,
    repo: &GitRepository,
    tag: &Tag,
) -> (
    Rc<TestRecoveryHost>,
    Entity<TestWindowRoot>,
    FocusReveal,
    &'a mut VisualTestContext,
) {
    let (root, cx) = init_window(cx);
    let host = TestRecoveryHost::rc(Some(repo.clone()));
    let details = Arc::new(repo.tag_details(tag).expect("read tag details"));
    let remotes = Arc::new(repo.remote_configs().expect("read remotes"));
    let list = FocusReveal::new(Trigger::Keyboard);
    let list_for_dialog = list.clone();
    let path = Some(repo.path().to_owned());
    cx.update(|window, cx| {
        let dyn_host: Rc<dyn RecoveryHost> = host.clone();
        let annotation = (!details.message.is_empty())
            .then(|| text::editor(&details.message, "text", None, window, cx));
        window.open_alert_dialog(cx, move |dialog, window, cx| {
            build_tag_details_dialog(
                dialog,
                dyn_host.clone(),
                path.clone(),
                Arc::clone(&details),
                Arc::clone(&remotes),
                annotation.clone(),
                list_for_dialog.clone(),
                window,
                cx,
            )
        });
    });
    draw(cx);
    (host, root, list, cx)
}

pub fn open_tag_form<'a>(
    cx: &'a mut TestAppContext,
    repo: &GitRepository,
    target: &str,
) -> (
    Rc<TestRecoveryHost>,
    Entity<TestWindowRoot>,
    Entity<TagForm>,
    &'a mut VisualTestContext,
) {
    let (root, cx) = init_window(cx);
    let host = TestRecoveryHost::rc(Some(repo.clone()));
    let form = cx.update(|window, cx| {
        let dyn_host: Rc<dyn RecoveryHost> = host.clone();
        let form = cx.new(|cx| {
            TagForm::new(
                dyn_host,
                Some(repo.path().to_owned()),
                target.to_owned(),
                window,
                cx,
            )
        });
        let shown = form.clone();
        window.open_alert_dialog(cx, move |dialog, window, _| {
            build_create_tag_dialog(dialog, shown.clone(), window)
        });
        form
    });
    draw(cx);
    (host, root, form, cx)
}

pub fn show_reflog_browser(browser: Entity<ReflogBrowser>, window: &mut Window, cx: &mut App) {
    let filter = prepare_show_reflog(&browser, cx);
    window.open_alert_dialog(cx, move |dialog, window, cx| {
        build_reflog_dialog(dialog, browser.clone(), window, cx)
    });
    window.focus(&filter, cx);
}

pub fn show_stashes_dialog(
    state: &Rc<RefCell<TestRecoveryState>>,
    browser: Entity<StashBrowser>,
    focus: &FocusHandle,
    settled: bool,
    window: &mut Window,
    cx: &mut App,
) {
    *state.borrow().active_stashes.borrow_mut() = Some(browser.downgrade());
    let shown = browser.clone();
    window.open_alert_dialog(cx, move |dialog, window, _| {
        build_stashes_dialog(dialog, shown.clone(), settled, window)
    });
    let dialog_focus = window.focused(cx);
    browser.update(cx, |b, _| b.dialog_focus = dialog_focus);
    focus.focus(window, cx);
    if let Some(ring) = state.borrow().focus_ring.as_ref() {
        ring.mark(window);
    }
    window.refresh();
}

pub fn open_stash_browser(
    host: &Rc<TestRecoveryHost>,
    repo: &GitRepository,
    cx: &mut VisualTestContext,
) -> Entity<StashBrowser> {
    let browser = cx.update(|window, cx| {
        let dyn_host: Rc<dyn RecoveryHost> = host.clone();
        let browser = cx.new(|cx| StashBrowser::new(dyn_host, repo.clone(), window, cx));
        let focus = browser.read(cx).stash_focus.clone();
        show_stashes_dialog(&host.state, browser.clone(), &focus, false, window, cx);
        browser
    });
    browser.read_with(cx, |browser, _| browser.metadata.drain());
    draw(cx);
    browser
}

pub fn assert_the_canvas_keeps_its_ring(
    cx: &mut VisualTestContext,
    selector: &'static str,
    at: &str,
) {
    let canvas = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{at} draws the model {selector}"));
    let accent: Hsla = cx.read(|cx| rgb(appearance::palette(cx).accent).into());
    let edge = |cx: &mut VisualTestContext| -> Option<Hsla> {
        cx.update(|window, _| {
            let scale = window.scale_factor();
            let at = |drawn: f32, laid: Pixels| (drawn / scale - f32::from(laid)).abs() < 0.5;
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| {
                    at(quad.bounds.origin.x.0, canvas.origin.x)
                        && at(quad.bounds.origin.y.0, canvas.origin.y)
                        && at(quad.bounds.size.width.0, canvas.size.width)
                        && at(quad.bounds.size.height.0, canvas.size.height)
                        && quad.border_widths.left.0 > 0.
                })
                .map(|quad| quad.border_color)
                .next_back()
        })
    };
    let ringed = |cx: &mut VisualTestContext| {
        edge(cx).is_some_and(|color| {
            [
                (color.h, accent.h),
                (color.s, accent.s),
                (color.l, accent.l),
            ]
            .iter()
            .all(|(a, b)| (a - b).abs() < 0.01)
        })
    };
    assert!(
        !ringed(cx),
        "{at}: an unfocused canvas draws its plain edge"
    );
    cx.simulate_click(canvas.center(), Modifiers::none());
    frame(cx);
    assert!(
        !ringed(cx),
        "{at}: a click focuses the canvas without its ring"
    );
    cx.simulate_keystrokes("f");
    frame(cx);
    assert!(
        ringed(cx),
        "{at}: a key on the focused canvas draws its ring"
    );
    cx.simulate_mouse_move(
        canvas.center() + point(px(9.), px(7.)),
        None,
        Modifiers::none(),
    );
    frame(cx);
    cx.simulate_mouse_move(point(px(2.), px(2.)), None, Modifiers::none());
    frame(cx);
    assert!(
        ringed(cx),
        "{at}: moving the pointer over the canvas and away keeps its ring: {:?}",
        edge(cx)
    );
}

pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64) * 8;
    let mut msg = data.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for &chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, &word) in chunk.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(word);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        for (slot, delta) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(delta);
        }
    }
    h.iter().map(|word| format!("{word:08x}")).collect()
}

pub fn painted_fills(cx: &mut VisualTestContext, selector: &'static str) -> Vec<Background> {
    let bounds = cx.debug_bounds(selector).expect(selector);
    cx.update(|window, _| {
        let scale = window.scale_factor();
        let near = |device: ScaledPixels, logical: Pixels| {
            (device.as_f32() - logical.as_f32() * scale).abs() < 0.5
        };
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| {
                !quad.background.is_transparent()
                    && near(quad.bounds.left(), bounds.left())
                    && near(quad.bounds.top(), bounds.top())
                    && near(quad.bounds.right(), bounds.right())
                    && near(quad.bounds.bottom(), bounds.bottom())
            })
            .map(|quad| quad.background)
            .collect()
    })
}

pub fn decorated_patch_content() -> ReviewContent {
    let patch = "diff --git a/notes.txt b/notes.txt\n--- a/notes.txt\n+++ b/notes.txt\n\
                 @@ -1,3 +1,3 @@\n context\n-old line\n+new line\n tail\n"
        .to_owned();
    let old = "context\nold line\ntail\n".to_owned();
    let new = "context\nnew line\ntail\n".to_owned();
    let presentation = Arc::new(PatchPresentation::prepare(&patch));
    ReviewContent::Text {
        diagrams: None,
        patch,
        old,
        new,
        presentation,
        lfs_missing: [false; 2],
        lfs_failed: [None; 2],
    }
}

pub fn view_node<T: 'static>(
    cx: &mut VisualTestContext,
    build: impl FnOnce(&mut Window, &mut App) -> T + 'static,
) -> T {
    struct Probe<F, T> {
        build: Option<F>,
        out: Rc<RefCell<Option<T>>>,
    }
    impl<F, T> Render for Probe<F, T>
    where
        F: FnOnce(&mut Window, &mut App) -> T + 'static,
        T: 'static,
    {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            if let Some(build) = self.build.take() {
                *self.out.borrow_mut() = Some(build(window, cx));
            }
            div().size_full()
        }
    }
    let out = Rc::new(RefCell::new(None));
    let out_clone = Rc::clone(&out);
    let build_cell = Rc::new(RefCell::new(Some(build)));
    let (_, probe) = cx.add_window_view(move |_, _| Probe {
        build: build_cell.borrow_mut().take(),
        out: out_clone,
    });
    probe.update(|window, cx| window.draw(cx).clear(cx));
    out.borrow_mut().take().expect("probe built view node")
}

pub fn open_empty_root_check(cx: &mut TestAppContext) -> Entity<Empty> {
    cx.update(|cx| cx.new(|_| Empty))
}
