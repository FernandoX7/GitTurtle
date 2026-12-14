use futures::channel::oneshot;
use gitturtle_core::{
    CommitRecoveryPlan, FileChange, GitRepository, LfsDownloadTarget, OperationControl,
    RemoteConfig, RewriteReview, StashEntry, Tag, WriteCommand,
};
use gitturtle_diff_model::patch::PatchPresentation;
use gitturtle_preview_ui::{
    PreviewHost,
    lfs_download::{Asker, RunningCancel},
    rich_preview,
    types::ImageSide,
};
use gitturtle_ui::{appearance, focus_ring::FocusRing, operations::SerialExecutor};
use gpui_kit::*;
#[cfg(any(test, feature = "test-support"))]
use std::any::Any;
use std::{
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

pub type FailureCallback = Box<dyn FnOnce(String, &mut Window, &mut App)>;
pub type ReviewingCallback = Box<dyn FnOnce(&mut Window, &mut App) -> bool>;
pub type ReopenCallback = Box<dyn FnOnce(&mut Window, &mut App)>;

/// Preview payload surfaced by [`ReviewWorker`] for [`crate::recovery::StashBrowser`]
/// and [`crate::rewrite_review::SeriesBrowser`].
pub enum ReviewContent {
    Rich(rich_preview::Comparison),
    Text {
        diagrams: Option<Arc<rich_preview::Comparison>>,
        patch: String,
        old: String,
        new: String,
        presentation: Arc<PatchPresentation>,
        lfs_missing: [bool; 2],
        lfs_failed: [Option<gitturtle_core::LfsObjectFailure>; 2],
    },
    Images {
        old: Box<ImageSide>,
        new: Box<ImageSide>,
    },
    Notice(String),
}

impl ReviewContent {
    /// Whether this preview holds a Git LFS pointer whose local store state can
    /// change (missing object that may arrive, or failed object other than TooLarge).
    pub fn has_changeable_lfs(&self) -> bool {
        match self {
            Self::Images { old, new } => {
                old.lfs_pointer.is_some()
                    || new.lfs_pointer.is_some()
                    || old.literal_is_pointer()
                    || new.literal_is_pointer()
            }
            Self::Rich(preview) => {
                preview.old.lfs_missing
                    || preview.new.lfs_missing
                    || (preview.old.error.is_some()
                        && preview.old.metadata.format == "Git LFS pointer")
                    || (preview.new.error.is_some()
                        && preview.new.metadata.format == "Git LFS pointer")
            }
            Self::Text {
                lfs_missing,
                lfs_failed,
                ..
            } => {
                lfs_missing.contains(&true)
                    || lfs_failed
                        .iter()
                        .flatten()
                        .any(|failure| *failure != gitturtle_core::LfsObjectFailure::TooLarge)
            }
            Self::Notice(_) => false,
        }
    }

    pub fn bytes(&self) -> usize {
        match self {
            Self::Rich(preview) => preview.retained_bytes(),
            Self::Text {
                diagrams,
                patch,
                old,
                new,
                presentation,
                ..
            } => {
                diagrams
                    .as_ref()
                    .map_or(0, |preview| preview.retained_bytes())
                    + patch.capacity()
                    + old.capacity()
                    + new.capacity()
                    + presentation.retained_bytes()
            }
            Self::Images { old, new } => [old, new]
                .iter()
                .map(|side| {
                    std::mem::size_of::<ImageSide>()
                        + side
                            .image
                            .as_ref()
                            .map_or(0, |image| image.format.capacity())
                        + side.render.as_ref().map_or(0, |render| {
                            (0..render.frame_count())
                                .map(|frame| render.as_bytes(frame).map_or(0, <[u8]>::len))
                                .sum::<usize>()
                        })
                        + side
                            .animation
                            .as_ref()
                            .map_or(0, |timeline| timeline.retained_bytes())
                        + side.message.as_ref().map_or(0, String::capacity)
                        + side.lfs_pointer.as_ref().map_or(0, Vec::capacity)
                        + side.captured.as_ref().map_or(0, |bytes| bytes.len())
                        + side.literal_source.as_ref().map_or(0, |text| text.len())
                })
                .sum(),
            Self::Notice(message) => message.capacity(),
        }
    }
}

/// Pauses playback/animation resources attached to `content`, if any.
pub fn pause_review_content(content: Option<&ReviewContent>) {
    if let Some(ReviewContent::Rich(comparison)) = content {
        gitturtle_preview_ui::model_view::pause_comparison(comparison);
    }
}

/// Returns missing-object download targets for `content` and `file`.
pub fn preview_targets(
    content: &ReviewContent,
    file: &FileChange,
) -> Vec<(usize, LfsDownloadTarget)> {
    let pointers = match content {
        ReviewContent::Images { old, new } => [old.lfs_pointer.clone(), new.lfs_pointer.clone()],
        ReviewContent::Text {
            old,
            new,
            lfs_missing,
            ..
        } => [(old, lfs_missing[0]), (new, lfs_missing[1])]
            .map(|(bytes, missing)| missing.then(|| bytes.as_bytes().to_vec())),
        ReviewContent::Rich(preview) => [&preview.old, &preview.new].map(|side| {
            side.lfs_missing
                .then(|| side.captured.as_deref())
                .flatten()
                .and_then(|bytes| {
                    gitturtle_preview::detect_lfs_pointer(bytes).map(|_| bytes.to_vec())
                })
        }),
        ReviewContent::Notice(_) => [None, None],
    };
    pointers
        .into_iter()
        .enumerate()
        .filter_map(|(index, pointer)| {
            let pointer = pointer?;
            let path = if index == 0 {
                file.old_path.clone()
            } else {
                file.new_path.clone()
            }?;
            let blob_oid = if index == 0 {
                file.old_oid.clone()
            } else {
                file.new_oid.clone()
            };
            Some((
                index,
                LfsDownloadTarget {
                    path,
                    blob_oid,
                    pointer,
                },
            ))
        })
        .collect()
}

/// Background worker abstraction used by [`crate::recovery::StashBrowser`]
/// and [`crate::rewrite_review::SeriesBrowser`].
pub trait ReviewWorker: 'static {
    fn submit_changes(
        &self,
        repo: GitRepository,
        oid: String,
        parent: usize,
    ) -> oneshot::Receiver<anyhow::Result<Vec<FileChange>>>;

    fn submit_preview(
        &self,
        repo: GitRepository,
        file: FileChange,
    ) -> oneshot::Receiver<anyhow::Result<Arc<ReviewContent>>>;

    fn cancel(&self);

    #[cfg(any(test, feature = "test-support"))]
    fn wait_idle(&self) {}

    #[cfg(any(test, feature = "test-support"))]
    fn hold(&self) -> Box<dyn Any> {
        Box::new(())
    }
}

/// Snapshot of the host's LFS download & busy operation state for [`crate::rewrite_review::SeriesBrowser`].
#[derive(Clone, Debug, Default)]
pub struct LfsDownloadHostStatus {
    pub running_for_asker: bool,
    pub operation_busy: bool,
    pub operation_shown: Option<&'static str>,
    pub operation_progress: Option<String>,
    pub ended: Option<Option<SharedString>>,
    pub cancelling: bool,
}

impl LfsDownloadHostStatus {
    pub fn running_cancel(&self, object: &str) -> RunningCancel {
        let verb = if self.cancelling {
            "Cancelling"
        } else {
            "Cancel"
        };
        RunningCancel {
            name: format!("{verb} download of {object}").into(),
            cancelling: self.cancelling,
        }
    }
}

/// Host boundary connecting `gitturtle-recovery-ui` dialogs and browsers to the
/// owning application (`AppRecoveryHost` in `crates/app` or `TestRecoveryHost`
/// in tests).
pub trait RecoveryHost: 'static {
    fn is_current_repository(&self, path: Option<&Path>, cx: &App) -> bool;

    fn dialog_refusal(&self, path: Option<&Path>, cx: &App) -> (bool, bool);

    fn operation_busy(&self, cx: &App) -> Option<&'static str>;

    fn operation_shown(&self, cx: &App) -> Option<&'static str>;

    fn busy_reason(&self, cx: &App) -> &'static str;

    fn show_busy_look(&self, cx: &mut App);

    fn focus_ring(&self, cx: &App) -> Option<FocusRing>;

    fn operations(&self, cx: &App) -> Option<SerialExecutor>;

    fn preview_host(&self, cx: &App) -> Rc<dyn PreviewHost>;

    fn new_worker(&self, cx: &App) -> Box<dyn ReviewWorker>;

    fn show_error_details(&self, error: &str, window: &mut Window, cx: &mut App);

    #[expect(
        clippy::too_many_arguments,
        reason = "Git write confirmation mirrors workspace confirmation dialog fields"
    )]
    fn confirm_git_write(
        &self,
        title: String,
        explanation: String,
        action: &'static str,
        command: WriteCommand,
        reopen: Option<ReopenCallback>,
        window: &mut Window,
        cx: &mut App,
    );

    fn write_command(
        &self,
        command: WriteCommand,
        busy_label: &'static str,
        window: &mut Window,
        cx: &mut App,
    );

    fn tag_read_generation(&self, cx: &App) -> Option<u64>;

    fn start_tag_read(&self, cx: &mut App) -> Option<(u64, GitRepository)>;

    fn finish_tag_read(&self, generation: u64, window: &mut Window, cx: &mut App);

    fn store_tag_read_task(&self, _generation: u64, task: Task<()>, _cx: &mut App) {
        task.detach();
    }

    fn cancel_tag_action(&self, window: Option<&mut Window>, cx: &mut App);

    fn inspect_tag(&self, tag: Tag, window: &mut Window, cx: &mut App);

    fn open_create_tag(&self, window: &mut Window, cx: &mut App);

    fn prepare_remote_tag_delete(
        &self,
        tag: Tag,
        remote: Arc<RemoteConfig>,
        window: &mut Window,
        cx: &mut App,
    );

    fn amend_submit(
        &self,
        repository: Option<PathBuf>,
        expected: Arc<CommitRecoveryPlan>,
        message: String,
        on_failure: FailureCallback,
        window: &mut Window,
        cx: &mut App,
    ) -> bool;

    #[expect(
        clippy::too_many_arguments,
        reason = "Stash creation carries the three Git stash options plus selected paths"
    )]
    fn stash_submit(
        &self,
        repository: Option<PathBuf>,
        name: String,
        include_untracked: bool,
        keep_index: bool,
        staged_only: bool,
        selected_paths: Option<Vec<PathBuf>>,
        on_failure: FailureCallback,
        window: &mut Window,
        cx: &mut App,
    ) -> bool;

    #[expect(
        clippy::too_many_arguments,
        reason = "Stash restore preparation captures restore mode and reopen callbacks"
    )]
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
    ) -> Option<u64>;

    fn recovery_preparation_active(&self, generation: u64, cx: &App) -> bool;

    fn cancel_recovery_preparation(&self, generation: u64, cx: &mut App);

    fn clear_stash_browser(&self, cx: &mut App);

    fn create_branch_from_stash(
        &self,
        browser: Entity<crate::recovery::StashBrowser>,
        repository: GitRepository,
        stash: StashEntry,
        acted: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut App,
    );

    fn reopen_stashes(
        &self,
        browser: WeakEntity<crate::recovery::StashBrowser>,
        acted: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut App,
    );

    fn recovery_generation_next(&self, cx: &mut App) -> Option<u64>;

    fn recovery_generation_matches(&self, expected: u64, cx: &App) -> bool;

    fn report_operation_error(&self, error: &anyhow::Error, cx: &mut App);

    fn open_lfs_download(
        &self,
        target: LfsDownloadTarget,
        asker: Asker,
        window: &mut Window,
        cx: &mut App,
    ) -> bool;

    fn observe_lfs_downloads(
        &self,
        browser: WeakEntity<crate::rewrite_review::SeriesBrowser>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Subscription>;

    fn lfs_download_status(&self, asker: Asker, cx: &App) -> LfsDownloadHostStatus;

    fn lfs_download_left(&self, asker: Asker, cx: &mut App);

    fn cancel_lfs_download_operation(&self, asker: Asker, window: &mut Window, cx: &mut App);

    fn edit_commits_refusal(
        &self,
        repo_path: &Path,
        window: &Window,
        cx: &App,
    ) -> Option<(SharedString, bool)>;

    fn open_interactive_rebase(&self, window: &mut Window, cx: &mut App);

    #[expect(
        clippy::too_many_arguments,
        reason = "Publication check passes repo, review snapshot, target remote/branch, and browser handle"
    )]
    fn start_publication_check(
        &self,
        repo: GitRepository,
        review: Arc<RewriteReview>,
        remote: String,
        branch: String,
        browser: WeakEntity<crate::rewrite_review::SeriesBrowser>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<PublicationCheckStarted>;

    fn focus_workspace(&self, window: &mut Window, cx: &mut App);

    fn short_date(&self, timestamp: i64) -> String;

    fn full_date(&self, timestamp: i64) -> String;
}

pub(crate) fn short_oid(oid: &str) -> String {
    oid.chars().take(7).collect()
}

pub(crate) fn dialog_max_height(window: &Window) -> Pixels {
    appearance::dialog_max_height(window, gitturtle_ui::text_layout::status_bar_top(window))
}

pub(crate) fn tab_leaves(field: impl IntoElement) -> Div {
    use gpui_kit::component::input::{IndentInline, OutdentInline};
    div()
        .capture_action(|_: &IndentInline, window, cx| {
            window.focus_next(cx);
            cx.stop_propagation();
        })
        .capture_action(|_: &OutdentInline, window, cx| {
            window.focus_prev(cx);
            cx.stop_propagation();
        })
        .child(field)
}

/// Returned by [`RecoveryHost::start_publication_check`] when the host
/// accepts and begins a publication check, avoiding a synchronous re-entrant
/// `Entity<SeriesBrowser>::update` while the browser is already leased.
pub struct PublicationCheckStarted {
    pub control: Option<OperationControl>,
}

/// Whether `host` currently refuses dialog actions for `path`, and whether
/// controls should render dimmed while looking busy.
pub fn dialog_refusal(host: &Rc<dyn RecoveryHost>, path: Option<&Path>, cx: &App) -> (bool, bool) {
    host.dialog_refusal(path, cx)
}

type RefusingBuilder = Box<dyn FnOnce(bool, bool) -> AnyElement>;

/// Control wrapper for dialogs built in the window's render, reading
/// [`dialog_refusal`] during layout so controls keep live busy state.
#[derive(IntoElement)]
pub struct DialogRefusing {
    host: Rc<dyn RecoveryHost>,
    path: Option<PathBuf>,
    build: RefusingBuilder,
}

/// Wraps a dialog control built from `(refused, dimmed)` at layout time.
pub fn dialog_refusing(
    host: Rc<dyn RecoveryHost>,
    path: Option<PathBuf>,
    build: impl FnOnce(bool, bool) -> AnyElement + 'static,
) -> DialogRefusing {
    DialogRefusing {
        host,
        path,
        build: Box::new(build),
    }
}

impl RenderOnce for DialogRefusing {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let (refused, dimmed) = dialog_refusal(&self.host, self.path.as_deref(), cx);
        (self.build)(refused, dimmed)
    }
}

pub fn display_remote_url(url: &str) -> String {
    let cleaned = gitturtle_core::strip_bidi_controls(url);
    let without_query = cleaned.split(['?', '#']).next().unwrap_or(cleaned.as_ref());
    if let Some((scheme, remainder)) = without_query.split_once("://") {
        let (authority, path) = remainder
            .split_once('/')
            .map(|(authority, path)| (authority, format!("/{path}")))
            .unwrap_or((remainder, String::new()));
        let host = authority
            .rsplit_once('@')
            .map_or(authority, |(_, host)| host);
        format!("{scheme}://{host}{path}")
    } else {
        without_query.into()
    }
}
