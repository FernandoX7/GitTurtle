//! Explicit, prepared recovery actions, host bridge, and recovery menus.
use crate::*;
use futures::channel::oneshot;
use gitturtle_core::{
    CheckoutDetachedPlan, CommitRecoveryPlan, ComparisonMode, GitRepository, HistoryCancellation,
    LfsDownloadTarget, PublicationInspection, RecoveryCommand, RecoveryKind, RemoteConfig,
    ResetMode, ResetPlan, RewriteReview, StashEntry, Tag, WriteCommand,
};
use gitturtle_preview_ui::{PreviewHost, lfs_download::Asker, rich_preview, types::ImageSide};
use gitturtle_recovery_ui::{
    RecoveryHost,
    host::{
        FailureCallback, LfsDownloadHostStatus, ReopenCallback, ReviewContent, ReviewWorker,
        ReviewingCallback,
    },
    recovery::{
        AmendForm, NoteReveal, REVIEW_RESTORE, ResetDialogState, ResetForm, StashForm,
        build_amend_dialog, build_create_branch_from_stash_dialog, build_reset_dialog,
        build_stash_form_dialog, build_stashes_dialog, pause_ended_line, refusal_ended,
    },
};
use gpui_kit::component::{
    WindowExt,
    menu::{PopupMenu, PopupMenuItem},
};
use std::{cell::RefCell, rc::Rc, sync::Arc};

pub(crate) use gitturtle_recovery_ui::recovery::{
    CommitTarget, PREPARING, StashBrowser, append_paths, commit_actions_trigger, commit_target,
    working_actions_trigger,
};
#[cfg(test)]
pub(crate) use gitturtle_recovery_ui::recovery::{PAUSE_ENDED, PAUSED_REFUSAL, stash_row_id};
pub(crate) use gitturtle_ui::text_layout::first_line;

type Failure = Box<dyn FnOnce(String, &mut Window, &mut Context<GitTurtle>)>;
type Reviewing = Box<dyn FnOnce(&mut Window, &mut Context<GitTurtle>) -> bool>;

#[derive(Default)]
pub(super) struct State {
    generation: u64,
    task: Option<Task<()>>,
    dismissed: bool,
    asked_in_changes: bool,
    amend: Option<Entity<AmendForm>>,
    stash: Option<Entity<StashForm>>,
    browser: Option<WeakEntity<StashBrowser>>,
    refused_after: u64,
}

pub(crate) struct AppReviewWorker {
    pub(crate) worker: crate::worker::Worker,
    pub(crate) background: gpui::BackgroundExecutor,
}

fn clone_image_side(side: &crate::worker::ImageSide) -> ImageSide {
    ImageSide {
        animation: side.animation.clone(),
        captured: side.captured.clone(),
        system_preview: side.system_preview,
        literal_source: side.literal_source.clone(),
        image: side.image.clone(),
        render: side.render.clone(),
        message: side.message.clone(),
        bytes: side.bytes,
        lfs_pointer: side.lfs_pointer.clone(),
    }
}

fn convert_review_content(content: &crate::worker::Content) -> ReviewContent {
    match content {
        crate::worker::Content::Rich(cmp) => ReviewContent::Rich(rich_preview::Comparison {
            old: Arc::clone(&cmp.old),
            new: Arc::clone(&cmp.new),
        }),
        crate::worker::Content::Text {
            diagrams,
            patch,
            old,
            new,
            presentation,
            lfs_missing,
            lfs_failed,
            ..
        } => ReviewContent::Text {
            diagrams: diagrams.as_ref().map(|cmp| {
                Arc::new(rich_preview::Comparison {
                    old: Arc::clone(&cmp.old),
                    new: Arc::clone(&cmp.new),
                })
            }),
            patch: patch.clone(),
            old: old.clone(),
            new: new.clone(),
            presentation: Arc::clone(presentation),
            lfs_missing: *lfs_missing,
            lfs_failed: *lfs_failed,
        },
        crate::worker::Content::Images { old, new } => ReviewContent::Images {
            old: Box::new(clone_image_side(old)),
            new: Box::new(clone_image_side(new)),
        },
        crate::worker::Content::Notice(message) => ReviewContent::Notice(message.clone()),
        crate::worker::Content::Conflict(_) => {
            ReviewContent::Notice("Conflict preview is not shown in recovery inspection.".into())
        }
    }
}

impl ReviewWorker for AppReviewWorker {
    fn submit_changes(
        &self,
        repo: GitRepository,
        oid: String,
        parent: usize,
    ) -> oneshot::Receiver<anyhow::Result<Vec<gitturtle_core::FileChange>>> {
        let rx = self
            .worker
            .submit(crate::worker::Job::Changes { repo, oid, parent });
        let (tx, out) = oneshot::channel();
        self.background
            .spawn(async move {
                let res = rx
                    .await
                    .map_err(|_| anyhow::anyhow!("Worker reply dropped."))
                    .and_then(|res| match res? {
                        crate::worker::Output::Changes(files, _) => Ok(files),
                        _ => Err(anyhow::anyhow!("Unexpected worker output.")),
                    });
                let _ = tx.send(res);
            })
            .detach();
        out
    }

    fn submit_preview(
        &self,
        repo: GitRepository,
        file: gitturtle_core::FileChange,
    ) -> oneshot::Receiver<anyhow::Result<Arc<ReviewContent>>> {
        let rx = self.worker.submit(crate::worker::Job::Preview {
            repo,
            file,
            origins: Default::default(),
            prepare_split: false,
        });
        let (tx, out) = oneshot::channel();
        self.background
            .spawn(async move {
                let res = rx
                    .await
                    .map_err(|_| anyhow::anyhow!("Worker reply dropped."))
                    .and_then(|res| match res? {
                        crate::worker::Output::Preview(content, _) => {
                            Ok(Arc::new(convert_review_content(&content)))
                        }
                        _ => Err(anyhow::anyhow!("Unexpected worker output.")),
                    });
                let _ = tx.send(res);
            })
            .detach();
        out
    }

    fn cancel(&self) {
        self.worker.cancel();
    }

    #[cfg(test)]
    fn wait_idle(&self) {
        self.worker.wait_idle();
    }

    #[cfg(test)]
    fn hold(&self) -> Box<dyn std::any::Any> {
        Box::new(self.worker.hold())
    }
}

pub(crate) struct AppRecoveryHost(pub(crate) WeakEntity<GitTurtle>);

impl RecoveryHost for AppRecoveryHost {
    fn is_current_repository(&self, path: Option<&std::path::Path>, cx: &App) -> bool {
        self.0.upgrade().is_some_and(|this| {
            let this = this.read(cx);
            this.path.as_deref() == path && this.page == AppPage::Repository
        })
    }

    fn dialog_refusal(&self, path: Option<&std::path::Path>, cx: &App) -> (bool, bool) {
        self.0
            .upgrade()
            .map_or((true, true), |this| this.read(cx).dialog_refusal(path))
    }

    fn operation_busy(&self, cx: &App) -> Option<&'static str> {
        self.0
            .upgrade()
            .and_then(|this| this.read(cx).operation_busy)
    }

    fn operation_shown(&self, cx: &App) -> Option<&'static str> {
        self.0
            .upgrade()
            .and_then(|this| this.read(cx).operation_shown())
    }

    fn busy_reason(&self, cx: &App) -> &'static str {
        self.0
            .upgrade()
            .map_or(crate::workspace::BUSY_REASON, |this| {
                this.read(cx).busy_reason()
            })
    }

    fn show_busy_look(&self, cx: &mut App) {
        if let Some(this) = self.0.upgrade() {
            this.update(cx, |this, cx| this.show_busy_look(cx));
        }
    }

    fn focus_ring(&self, cx: &App) -> Option<crate::focus_ring::FocusRing> {
        self.0
            .upgrade()
            .map(|this| this.read(cx).focus_ring.clone())
    }

    fn operations(&self, cx: &App) -> Option<gitturtle_ui::operations::SerialExecutor> {
        self.0
            .upgrade()
            .map(|this| this.read(cx).operations.clone())
    }

    fn preview_host(&self, _cx: &App) -> Rc<dyn PreviewHost> {
        Rc::new(crate::system_preview::AppPreviewHost(self.0.clone()))
    }

    fn new_worker(&self, cx: &App) -> Box<dyn ReviewWorker> {
        Box::new(AppReviewWorker {
            worker: crate::worker::Worker::new(),
            background: cx.background_executor().clone(),
        })
    }

    fn show_error_details(&self, error: &str, window: &mut Window, cx: &mut App) {
        crate::integration::show_error_details(error, window, cx);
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
        let Some(this) = self.0.upgrade() else {
            return;
        };
        let cancelled: Option<crate::integration::Cancelled> = reopen.map(|cb| {
            let slot = Rc::new(RefCell::new(Some(cb)));
            Rc::new(move |window: &mut Window, cx: &mut App| {
                if let Some(cb) = slot.borrow_mut().take() {
                    cb(window, cx);
                }
            }) as crate::integration::Cancelled
        });
        this.update(cx, |this, cx| {
            this.confirm_git_write_or_return(
                title,
                explanation,
                action,
                command,
                cancelled,
                window,
                cx,
            );
        });
    }

    fn write_command(
        &self,
        command: WriteCommand,
        busy_label: &'static str,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(this) = self.0.upgrade() {
            this.update(cx, |this, cx| this.write(command, busy_label, window, cx));
        }
    }

    fn tag_read_generation(&self, cx: &App) -> Option<u64> {
        self.0
            .upgrade()
            .map(|this| this.read(cx).tag_actions.generation)
    }

    fn start_tag_read(&self, cx: &mut App) -> Option<(u64, GitRepository)> {
        let this = self.0.upgrade()?;
        this.update(cx, |this, cx| {
            if this.operation_busy.is_some() || this.page != AppPage::Repository {
                return None;
            }
            let repo = this.repository.clone()?;
            this.cancel_tag_action();
            let generation = this.tag_actions.generation;
            this.operation_busy = Some(crate::tags::PREPARING);
            this.operation_error = None;
            cx.notify();
            Some((generation, repo))
        })
    }

    fn finish_tag_read(&self, generation: u64, window: &mut Window, cx: &mut App) {
        if let Some(this) = self.0.upgrade() {
            this.update(cx, |this, cx| {
                if this.tag_actions.generation == generation {
                    this.tag_actions.task = None;
                    if this.operation_busy == Some(crate::tags::PREPARING) {
                        this.operation_busy = None;
                    }
                }
                this.read_deferred_working(window, cx);
                cx.notify();
            });
        }
    }

    fn store_tag_read_task(&self, generation: u64, task: Task<()>, cx: &mut App) {
        if let Some(this) = self.0.upgrade() {
            this.update(cx, |this, _| {
                if this.tag_actions.generation == generation {
                    this.tag_actions.task = Some(task);
                }
            });
        }
    }

    fn cancel_tag_action(&self, window: Option<&mut Window>, cx: &mut App) {
        if let Some(this) = self.0.upgrade() {
            this.update(cx, |this, cx| {
                this.cancel_tag_action();
                if let Some(window) = window {
                    this.read_deferred_working(window, cx);
                }
                cx.notify();
            });
        }
    }

    fn inspect_tag(&self, tag: Tag, window: &mut Window, cx: &mut App) {
        if let Some(this) = self.0.upgrade() {
            this.update(cx, |this, cx| this.inspect_tag(tag, window, cx));
        }
    }

    fn open_create_tag(&self, window: &mut Window, cx: &mut App) {
        if let Some(this) = self.0.upgrade() {
            this.update(cx, |this, cx| this.open_create_tag(window, cx));
        }
    }

    fn prepare_remote_tag_delete(
        &self,
        tag: Tag,
        remote: Arc<RemoteConfig>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(this) = self.0.upgrade() {
            this.update(cx, |this, cx| {
                this.prepare_remote_tag_delete(tag, remote, window, cx);
            });
        }
    }

    fn amend_submit(
        &self,
        repository: Option<PathBuf>,
        expected: Arc<CommitRecoveryPlan>,
        message: String,
        on_failure: FailureCallback,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let Some(this) = self.0.upgrade() else {
            return false;
        };
        let failure: Failure = Box::new(move |error, window, cx| on_failure(error, window, cx));
        this.update(cx, |this, cx| {
            if this.path != repository {
                return false;
            }
            this.read_recovery(
                move |repo| {
                    let plan = repo.recovery_plan(
                        RecoveryKind::Amend,
                        Some(&expected.target.oid),
                        None,
                    )?;
                    anyhow::ensure!(
                        plan == *expected,
                        "The branch or staged contents changed. Close this form and choose Amend again; your message is retained."
                    );
                    let mut explanation = format!(
                        "Replace {} on {} with a new commit using the staged contents and this message. {} currently staged paths will be included in the amendment. Unstaged working files remain available.\n\n{}",
                        short_oid(&plan.target.oid),
                        plan.current.branch,
                        plan.staged_paths.len(),
                        message
                    );
                    if !plan.known_published_refs.is_empty() {
                        explanation.push_str(&format!(
                            "\n\nThis commit is reachable from locally available remote-tracking refs: {}. Amending rewrites its identity; coordinate with anyone using this history.",
                            plan.known_published_refs
                                .iter()
                                .take(12)
                                .map(|reference| reference.name.as_str())
                                .collect::<Vec<_>>()
                                .join(", ")
                        ));
                    }
                    append_paths(&mut explanation, &plan.affected_paths);
                    explanation.push_str("\n\nGit uses its configured hooks and signing. No remote is changed.");
                    Ok(Prepared::Confirmation {
                        title: "Amend last commit".into(),
                        explanation,
                        action: "Amend commit",
                        command: RecoveryCommand::Amend { plan, message }.into(),
                    })
                },
                Some(failure),
                window,
                cx,
            )
        })
    }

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
    ) -> bool {
        let Some(this) = self.0.upgrade() else {
            return false;
        };
        let failure: Failure = Box::new(move |error, window, cx| on_failure(error, window, cx));
        this.update(cx, |this, cx| {
            if this.path != repository {
                return false;
            }
            this.read_recovery(
                move |repo| {
                    let plan = repo.stash_create_plan_with_options(
                        include_untracked,
                        keep_index,
                        staged_only,
                        selected_paths.as_deref(),
                    )?;
                    let effective_name = if name.trim().is_empty() {
                        let branch_label = if plan.current.branch.trim().is_empty() {
                            "HEAD"
                        } else {
                            plan.current.branch.trim()
                        };
                        format!("WIP on {branch_label}")
                    } else {
                        name.trim().to_owned()
                    };
                    let scope_note = if staged_only {
                        "Only currently staged changes will be saved to the stash and unstaged/cleared; unstaged and untracked files remain.".to_owned()
                    } else if let Some(paths) = &plan.selected_paths {
                        format!(
                            "Only the {} chosen will be stashed and cleared from this working copy; other files stay intact.{}",
                            crate::counted(paths.len(), "selected file", "selected files"),
                            if keep_index {
                                " Staged changes stay in the index (--keep-index)."
                            } else {
                                ""
                            }
                        )
                    } else if include_untracked {
                        format!(
                            "Tracked staged/unstaged changes and untracked files are saved and removed from this working copy. Ignored files remain.{}",
                            if keep_index {
                                " Staged changes stay in the index (--keep-index)."
                            } else {
                                ""
                            }
                        )
                    } else {
                        format!(
                            "Tracked staged and unstaged changes will be saved separately, then removed from this working copy. Untracked and ignored files remain.{}",
                            if keep_index {
                                " Staged changes stay in the index (--keep-index)."
                            } else {
                                ""
                            }
                        )
                    };
                    let mut explanation = format!(
                        "Save “{effective_name}” from {}. {scope_note}",
                        plan.current.branch
                    );
                    append_paths(&mut explanation, &plan.affected_paths);
                    Ok(Prepared::Confirmation {
                        title: "Save changes to stash".into(),
                        explanation,
                        action: "Save stash",
                        command: RecoveryCommand::CreateStash { plan, name }.into(),
                    })
                },
                Some(failure),
                window,
                cx,
            )
        })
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
        let this = self.0.upgrade()?;
        let failure: Failure = Box::new(move |error, window, cx| on_failure(error, window, cx));
        let reviewing: Reviewing = Box::new(move |window, cx| on_reviewing(window, cx));
        this.update(cx, |this, cx| {
            if this.path.as_ref() != Some(&repository) {
                return None;
            }
            this.prepare_recovery(
                move |repo| {
                    let plan = repo.stash_apply_plan(&stash, restore_index)?;
                    if pop {
                        let mut explanation = format!(
                            "Apply “{}” ({}) onto {} at {} and remove it from the stash list if it applies cleanly.\n\n{}\n\nIf conflicts occur, Git keeps the stash saved so no work is lost.",
                            stash.name,
                            short_oid(&stash.oid),
                            plan.current.branch,
                            short_oid(&plan.current.head),
                            if restore_index {
                                "Restore the original staged state as well as working files."
                            } else {
                                "Restore tracked changes into the working files without recreating the stash's staged state."
                            }
                        );
                        append_paths(&mut explanation, &plan.affected_paths);
                        Ok(Prepared::Confirmation {
                            title: "Pop stash".into(),
                            explanation,
                            action: "Pop stash",
                            command: RecoveryCommand::PopStash { plan }.into(),
                        })
                    } else {
                        let mut explanation = format!(
                            "Restore “{}” ({}) onto {} at {}.\n\n{}\n\nThe stash remains saved after restoration. Conflicts leave the applied work in place for review in Changes.",
                            stash.name,
                            short_oid(&stash.oid),
                            plan.current.branch,
                            short_oid(&plan.current.head),
                            if restore_index {
                                "Restore the original staged state as well as working files. Git may refuse if that staged state cannot be recreated safely."
                            } else {
                                "Restore tracked changes into the working files without recreating the stash's staged state. Saved untracked files are restored when present."
                            }
                        );
                        append_paths(&mut explanation, &plan.affected_paths);
                        Ok(Prepared::Confirmation {
                            title: "Restore stash".into(),
                            explanation,
                            action: "Restore stash",
                            command: RecoveryCommand::ApplyStash { plan }.into(),
                        })
                    }
                },
                Some(failure),
                Some(reviewing),
                window,
                cx,
            )
            .then_some(this.recovery.generation)
        })
    }

    fn recovery_preparation_active(&self, generation: u64, cx: &App) -> bool {
        self.0.upgrade().is_some_and(|this| {
            let this = this.read(cx);
            this.recovery.generation == generation && this.recovery.task.is_some()
        })
    }

    fn cancel_recovery_preparation(&self, generation: u64, cx: &mut App) {
        if let Some(this) = self.0.upgrade() {
            this.update(cx, |this, cx| {
                this.cancel_recovery_preparation(generation, cx);
            });
        }
    }

    fn clear_stash_browser(&self, cx: &mut App) {
        if let Some(this) = self.0.upgrade() {
            this.update(cx, |this, _| {
                this.recovery.browser = None;
            });
        }
    }

    fn create_branch_from_stash(
        &self,
        browser: Entity<StashBrowser>,
        repository: GitRepository,
        stash: StashEntry,
        acted: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(this) = self.0.upgrade() {
            this.update(cx, |this, cx| {
                this.create_branch_from_stash_entry(browser, repository, stash, acted, window, cx);
            });
        }
    }

    fn reopen_stashes(
        &self,
        browser: WeakEntity<StashBrowser>,
        acted: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(this) = self.0.upgrade()
            && let Some(browser) = browser.upgrade()
        {
            this.update(cx, |this, cx| {
                this.reopen_stashes(browser, acted, window, cx);
            });
        }
    }

    fn recovery_generation_next(&self, cx: &mut App) -> Option<u64> {
        let this = self.0.upgrade()?;
        Some(this.update(cx, |this, _| {
            this.recovery.generation = this.recovery.generation.wrapping_add(1);
            this.recovery.generation
        }))
    }

    fn recovery_generation_matches(&self, expected: u64, cx: &App) -> bool {
        self.0
            .upgrade()
            .is_some_and(|this| this.read(cx).recovery.generation == expected)
    }

    fn report_operation_error(&self, error: &anyhow::Error, cx: &mut App) {
        if let Some(this) = self.0.upgrade() {
            this.update(cx, |this, cx| {
                this.operation_error = Some(crate::views::OperationFailure::of(error));
                cx.notify();
            });
        }
    }

    fn open_lfs_download(
        &self,
        target: LfsDownloadTarget,
        asker: Asker,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        self.0.upgrade().is_some_and(|this| {
            this.update(cx, |this, cx| {
                this.open_lfs_download(target, asker, window, cx)
            })
        })
    }

    fn observe_lfs_downloads(
        &self,
        browser: WeakEntity<crate::rewrite_review::SeriesBrowser>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Subscription> {
        let this = self.0.upgrade()?;
        Some(window.observe(&this, cx, move |_, window, cx| {
            let _ = browser.update(cx, |browser, cx| browser.follow_download(window, cx));
        }))
    }

    fn lfs_download_status(&self, asker: Asker, cx: &App) -> LfsDownloadHostStatus {
        let Some(this) = self.0.upgrade() else {
            return LfsDownloadHostStatus::default();
        };
        let this = this.read(cx);
        LfsDownloadHostStatus {
            running_for_asker: this.lfs_downloads.running() == Some(asker),
            operation_busy: this.operation_busy.is_some(),
            operation_shown: this.operation_shown(),
            operation_progress: this.operation_progress(),
            ended: this.lfs_downloads.ended(asker),
            cancelling: this.operation_cancelling(),
        }
    }

    fn lfs_download_left(&self, asker: Asker, cx: &mut App) {
        if let Some(this) = self.0.upgrade() {
            this.update(cx, |this, _| this.lfs_downloads.left(asker));
        }
    }

    fn cancel_lfs_download_operation(&self, asker: Asker, window: &mut Window, cx: &mut App) {
        if let Some(this) = self.0.upgrade() {
            this.update(cx, |this, cx| {
                if this.lfs_downloads.running() == Some(asker) {
                    this.cancel_operation(window, cx);
                }
            });
        }
    }

    fn edit_commits_refusal(
        &self,
        repo_path: &std::path::Path,
        window: &Window,
        cx: &App,
    ) -> Option<(SharedString, bool)> {
        let Some(owner) = self.0.upgrade() else {
            return Some((
                gitturtle_recovery_ui::rewrite_review::NOT_SHOWN.into(),
                true,
            ));
        };
        let owner = owner.read(cx);
        if owner.path.as_deref() != Some(repo_path) || owner.page != AppPage::Repository {
            return Some((
                gitturtle_recovery_ui::rewrite_review::NOT_SHOWN.into(),
                true,
            ));
        }
        let reason =
            owner.menu_command_reason(crate::command_palette::CommandId::Rebase, window, cx)?;
        let dimmed = owner.operation_busy.is_none() || owner.operation_shown().is_some();
        Some((reason.into(), dimmed))
    }

    fn open_interactive_rebase(&self, window: &mut Window, cx: &mut App) {
        if let Some(this) = self.0.upgrade() {
            this.update(cx, |this, cx| {
                this.open_interactive_rebase(None, window, cx);
            });
        }
    }

    fn start_publication_check(
        &self,
        repo: GitRepository,
        review: Arc<RewriteReview>,
        remote: String,
        branch: String,
        browser: WeakEntity<crate::rewrite_review::SeriesBrowser>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<gitturtle_recovery_ui::PublicationCheckStarted> {
        let owner = self.0.upgrade()?;
        owner.update(cx, |owner, cx| {
            if owner.operation_busy.is_some() {
                return None;
            }
            owner.operation_busy = Some("Checking rewrite publication destination…");
            let control = owner.begin_operation_control(window, cx);
            let control_clone = control.clone();
            let response = owner.operations.submit_controlled(control_clone, move || {
                repo.inspect_rewrite_publication(&review, &remote, &branch)
            });
            owner.operation_task = Some(cx.spawn_in(window, async move |owner, cx| {
                let result = response.await.unwrap_or_else(|_| {
                    Err(anyhow::anyhow!(
                        "Remote inspection ended without a result. Check it again explicitly before publishing"
                    ))
                });
                let _ = owner.update_in(cx, |owner, window, cx| {
                    owner.operation_busy = None;
                    owner.finish_operation_control(window, cx);
                    owner.read_deferred_working(window, cx);
                    let path = owner.path.clone();
                    let page = owner.page;
                    if let Some(form) = browser.upgrade() {
                        form.update(cx, |form, cx| {
                            form.network_pending = false;
                            form.network_control = None;
                            if form.closed
                                || page != AppPage::Repository
                                || path.as_deref() != Some(form.repo.path())
                            {
                                return;
                            }
                            match result {
                                Ok(PublicationInspection::Ready(plan)) => {
                                    form.publication = Some(plan);
                                    form.notice = None;
                                }
                                Ok(PublicationInspection::RemoteChanged(review)) => {
                                    form.list(review, window, cx);
                                    form.publication = None;
                                    form.notice = Some(
                                        "The remote changed. Original now shows its newly inspected series. Review these commits and files, then check the destination again to prepare a fresh lease.".into(),
                                    );
                                }
                                Ok(PublicationInspection::AlreadyPublished {
                                    remote,
                                    remote_ref,
                                    oid,
                                }) => {
                                    form.publication = None;
                                    form.notice = Some(format!(
                                        "{remote} · {remote_ref} already points to {oid}. No publication is needed."
                                    ));
                                }
                                Err(error) => form.error = Some(format!("{error:#}")),
                            }
                            cx.notify();
                        });
                    }
                    cx.notify();
                });
            }));
            cx.notify();
            Some(gitturtle_recovery_ui::PublicationCheckStarted {
                control: Some(control),
            })
        })
    }

    fn focus_workspace(&self, window: &mut Window, cx: &mut App) {
        if let Some(this) = self.0.upgrade() {
            this.update(cx, |this, cx| this.focus.focus(window, cx));
        }
    }

    fn short_date(&self, timestamp: i64) -> String {
        crate::short_date(timestamp)
    }

    fn full_date(&self, timestamp: i64) -> String {
        crate::full_date(timestamp)
    }
}

enum Prepared {
    Amend(Arc<CommitRecoveryPlan>),
    Reset(Arc<ResetPlan>),
    CheckoutDetached(Arc<CheckoutDetachedPlan>),
    Confirmation {
        title: String,
        explanation: String,
        action: &'static str,
        command: Arc<RecoveryCommand>,
    },
}

impl GitTurtle {
    pub(super) fn cancel_recovery_read(&mut self) {
        self.recovery.generation = self.recovery.generation.wrapping_add(1);
        self.recovery.task = None;
        self.recovery.dismissed = false;
        if self.operation_busy == Some(PREPARING) {
            self.operation_busy = None;
        }
    }

    fn cancel_recovery_preparation(&mut self, read: u64, cx: &mut Context<Self>) {
        if self.recovery.generation == read && self.recovery.task.is_some() {
            self.cancel_recovery_read();
            let owner = cx.entity().downgrade();
            let window = self.window_handle;
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, cx| {
                    let _ = owner.update(cx, |this, cx| this.read_deferred_working(window, cx));
                });
            });
            cx.notify();
        }
    }

    pub(super) fn dismiss_recovery_read(&mut self, dismissed: bool) {
        self.recovery.dismissed = dismissed && self.recovery.task.is_some();
    }

    pub(super) fn recovery_asked_in_changes(&self) -> bool {
        self.recovery.task.is_some() && self.recovery.asked_in_changes
    }

    fn refuse_while_paused(
        &mut self,
        failure: Option<Failure>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let message = gitturtle_core::paused_recovery_refusal(
            self.integration_state
                .as_ref()
                .map(|operation| operation.kind),
        )
        .to_owned();
        cx.defer_in(window, move |this, window, cx| {
            match failure {
                Some(failure) => failure(message, window, cx),
                None => {
                    this.operation_error = Some(message.into());
                    this.error_refusals = this.error_refusals.wrapping_add(1);
                }
            }
            cx.notify();
        });
        self.read_pause_again(window, cx);
    }

    fn read_pause_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.queue_automatic_refresh(
            local_refresh::LocalChange {
                worktree: true,
                ..Default::default()
            },
            window,
            cx,
        );
    }

    pub(super) fn integration_ended(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.recovery_refusals_ended(false, window, cx);
        if self
            .operation_error
            .as_deref()
            .and_then(gitturtle_core::paused_recovery_operation)
            .flatten()
            .is_some()
        {
            self.operation_error = None;
        }
    }

    pub(super) fn conflicts_ended(
        &mut self,
        requested: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if requested <= self.recovery.refused_after {
            return;
        }
        self.recovery_refusals_ended(true, window, cx);
        if self.operation_error.as_deref() == Some(gitturtle_core::paused_recovery_refusal(None)) {
            self.operation_error = None;
        }
    }

    fn recovery_refusals_ended(
        &mut self,
        conflicts: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = self.path.clone();
        if let Some(browser) = self.recovery.browser.as_ref().and_then(WeakEntity::upgrade)
            && path.as_deref() == Some(browser.read(cx).repository.path())
        {
            browser.update(cx, |browser, cx| {
                if let Some(cause) = refusal_ended(
                    &mut browser.restore_line,
                    &mut browser.pause_ended,
                    conflicts,
                ) {
                    browser.reveal_note_for(NoteReveal::PauseEnded);
                    crate::copy_feedback::announce(
                        window,
                        cx,
                        pause_ended_line(cause, REVIEW_RESTORE),
                    );
                    cx.notify();
                }
            });
        }
        if let Some(form) = &self.recovery.amend
            && form.read(cx).repository == path
        {
            form.update(cx, |form, cx| {
                if refusal_ended(&mut form.error, &mut form.pause_ended, conflicts).is_some() {
                    cx.notify();
                }
            });
        }
        if let Some(form) = &self.recovery.stash
            && form.read(cx).repository == path
        {
            form.update(cx, |form, cx| {
                if refusal_ended(&mut form.error, &mut form.pause_ended, conflicts).is_some() {
                    cx.notify();
                }
            });
        }
    }

    fn read_recovery(
        &mut self,
        prepare: impl FnOnce(GitRepository) -> anyhow::Result<Prepared> + Send + 'static,
        failure: Option<Failure>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.recovery_repository().is_none() {
            return false;
        }
        if self.integration_state.is_some() {
            self.refuse_while_paused(failure, window, cx);
            return true;
        }
        self.prepare_recovery(prepare, failure, None, window, cx)
    }

    fn recovery_repository(&self) -> Option<GitRepository> {
        if self.operation_busy.is_some() || self.page != AppPage::Repository {
            return None;
        }
        self.repository.clone()
    }

    fn prepare_recovery(
        &mut self,
        prepare: impl FnOnce(GitRepository) -> anyhow::Result<Prepared> + Send + 'static,
        failure: Option<Failure>,
        reviewing: Option<Reviewing>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(repo) = self.recovery_repository() else {
            return false;
        };
        let path = repo.path().to_owned();
        self.cancel_recovery_read();
        let generation = self.recovery.generation;
        self.recovery.asked_in_changes = self.mode == WorkspaceMode::Working;
        self.operation_busy = Some(PREPARING);
        self.operation_error = None;
        let response = self.operations.submit_read(move || prepare(repo));
        self.recovery.task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = response.await.unwrap_or_else(|_| {
                Err(anyhow::anyhow!(
                    "Recovery preparation stopped. Open the action again."
                ))
            });
            let _ = this.update_in(cx, |this, window, cx| {
                if this.recovery.generation != generation {
                    return;
                }
                let asked = this.status_requests;
                this.recovery.task = None;
                if this.operation_busy == Some(PREPARING) {
                    this.operation_busy = None;
                }
                this.read_deferred_working(window, cx);
                if this.path.as_ref() != Some(&path)
                    || this.page != AppPage::Repository
                    || this.recovery.dismissed
                {
                    cx.notify();
                    return;
                }
                let refused_for_pause = matches!(&result, Err(error) if gitturtle_core::is_paused_recovery_refusal(&format!("{error:#}")));
                if refused_for_pause != this.integration_state.is_some() {
                    this.read_pause_again(window, cx);
                }
                match result {
                    Ok(Prepared::Amend(plan)) => this.show_amend_form(plan, window, cx),
                    Ok(Prepared::Reset(plan)) => this.show_reset_dialog(plan, window, cx),
                    Ok(Prepared::CheckoutDetached(plan)) => {
                        let explanation = format!(
                            "Check out {} ({}) in detached HEAD mode.\n\nCurrent HEAD: {}{}\n\nNo branch will be moved; existing commits remain reachable by their branches and reflog.",
                            short_oid(&plan.target_oid),
                            plan.target_subject,
                            plan.current_branch.as_deref().unwrap_or("detached HEAD"),
                            plan.current_head
                                .as_deref()
                                .map(|oid| format!(" at {}", short_oid(oid)))
                                .unwrap_or_default(),
                        );
                        this.confirm_git_write(
                            "Checkout commit (detached HEAD)".into(),
                            explanation,
                            "Checkout detached",
                            WriteCommand::CheckoutDetached(plan),
                            window,
                            cx,
                        );
                    }
                    Ok(Prepared::Confirmation {
                        title,
                        explanation,
                        action,
                        command,
                    }) => {
                        if reviewing.is_none_or(|reviewing| reviewing(window, cx)) {
                            this.confirm_git_write(
                                title,
                                explanation,
                                action,
                                WriteCommand::Recovery(command),
                                window,
                                cx,
                            );
                        }
                    }
                    Err(error) => {
                        this.recovery.refused_after = asked;
                        if let Some(failure) = failure {
                            failure(format!("{error:#}"), window, cx);
                        } else {
                            this.operation_error = Some(crate::views::OperationFailure::of(&error));
                        }
                    }
                }
                this.try_automatic_refresh(window, cx);
                cx.notify();
            });
        }));
        cx.notify();
        true
    }

    pub(super) fn render_working_recovery_menu(
        &self,
        compact: bool,
        tight: Option<bool>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (staged, unstaged) = self.selection_counts();
        let grouped = self.working_selection.grouped;
        let selection_unavailable =
            self.working_paths.pending || self.working_paths.error.is_some();
        let refreshing = self.status_task.is_some();
        let owner = cx.entity().downgrade();
        let repository = self.path.clone();
        let has_changes = self
            .work_status
            .as_ref()
            .is_some_and(|status| !status.entries.is_empty());
        let ignore_entry = self
            .working_selected
            .and_then(|(index, area)| {
                (area == gitturtle_core::ChangeArea::Unstaged).then_some(index)
            })
            .and_then(|index| self.work_status.as_ref()?.entries.get(index))
            .filter(|entry| entry.untracked)
            .cloned();
        working_actions_trigger(compact, tight.is_some())
            .disabled(self.operation_shown().is_some())
            .app_menu(move |mut menu, _, cx| {
                let (gone, wait, paused, head, has_profile, has_template) =
                    owner
                        .upgrade()
                        .map_or((true, None, true, None, false, false), |owner| {
                            let owner = owner.read(cx);
                            (
                                false,
                                owner.menu_wait(),
                                owner.integration_state.is_some(),
                                owner
                                    .work_status
                                    .as_ref()
                                    .and_then(|status| status.head.clone()),
                                owner.profile.as_ref().is_some_and(|p| {
                                    !p.name.trim().is_empty() && !p.email.trim().is_empty()
                                }),
                                owner
                                    .profile
                                    .as_ref()
                                    .and_then(|p| p.commit_template.as_deref())
                                    .is_some(),
                            )
                        });
                if let Some(refresh) = tight {
                    menu = menu
                        .item(
                            working_item(
                                "Directories",
                                gone,
                                wait,
                                &owner,
                                &repository,
                                |this, window, cx| {
                                    this.working_selection.grouped =
                                        !this.working_selection.grouped;
                                    this.filter_working_paths(window, cx);
                                },
                            )
                            .checked(grouped),
                        )
                        .item(working_item(
                            format!("Stage {unstaged} selected"),
                            gone || unstaged == 0 || selection_unavailable,
                            wait,
                            &owner,
                            &repository,
                            |this, window, cx| this.apply_selected_files(false, window, cx),
                        ))
                        .item(working_item(
                            format!("Unstage {staged} selected"),
                            gone || staged == 0 || selection_unavailable,
                            wait,
                            &owner,
                            &repository,
                            |this, window, cx| this.apply_selected_files(true, window, cx),
                        ));
                    if refresh {
                        menu = menu.item(working_item(
                            "Refresh working changes",
                            gone || refreshing,
                            wait,
                            &owner,
                            &repository,
                            |this, window, cx| this.refresh_worktree(window, cx),
                        ));
                    }
                    menu = menu.separator();
                }
                let ignore_entry = ignore_entry.clone();
                let menu = working_menu_item(
                    menu,
                    "Ignore selected untracked file…",
                    gone || ignore_entry.is_none(),
                    wait,
                    &owner,
                    &repository,
                    move |this, window, cx| {
                        if let Some(entry) = &ignore_entry {
                            this.open_ignore(entry.clone(), window, cx);
                        }
                    },
                );
                let menu = working_menu_item(
                    menu,
                    "Save changes to stash…",
                    gone || !has_changes || paused,
                    wait,
                    &owner,
                    &repository,
                    |this, window, cx| this.open_stash_form(window, cx),
                );
                let menu = working_menu_item(
                    menu,
                    "Browse stashes…",
                    gone,
                    wait,
                    &owner,
                    &repository,
                    |this, window, cx| this.open_stashes(window, cx),
                );
                let menu = menu.separator();
                let menu = working_menu_item(
                    menu,
                    "Commit & Push",
                    gone || paused,
                    wait,
                    &owner,
                    &repository,
                    |this, window, cx| this.commit_and_push(window, cx),
                );
                let menu = working_menu_item(
                    menu,
                    "Insert Signed-off-by",
                    gone || !has_profile,
                    wait,
                    &owner,
                    &repository,
                    |this, window, cx| this.insert_signoff(window, cx),
                );
                let menu = working_menu_item(
                    menu,
                    "Apply commit.template",
                    gone || !has_template,
                    wait,
                    &owner,
                    &repository,
                    |this, window, cx| this.apply_commit_template(window, cx),
                );
                let menu = working_menu_item(
                    menu,
                    "Recent commit messages…",
                    gone,
                    wait,
                    &owner,
                    &repository,
                    |this, window, cx| this.open_recent_commit_messages(window, cx),
                );
                let Some(head) = &head else {
                    return menu;
                };
                let amend = head.clone();
                let undo = head.clone();
                let menu = working_menu_item(
                    menu.separator(),
                    "Amend last commit…",
                    gone || paused,
                    wait,
                    &owner,
                    &repository,
                    move |this, window, cx| {
                        this.prepare_commit_recovery(
                            RecoveryKind::Amend,
                            amend.clone(),
                            None,
                            window,
                            cx,
                        )
                    },
                );
                working_menu_item(
                    menu,
                    "Undo last local commit…",
                    gone || paused,
                    wait,
                    &owner,
                    &repository,
                    move |this, window, cx| {
                        this.prepare_commit_recovery(
                            RecoveryKind::Undo,
                            undo.clone(),
                            None,
                            window,
                            cx,
                        )
                    },
                )
            })
            .follows_writes(cx.entity().downgrade())
            .follows_head()
            .into_any_element()
    }

    pub(super) fn render_commit_recovery_menu(
        &self,
        commit: &Commit,
        labelled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let owner = cx.entity().downgrade();
        let repository = self.path.clone();
        let commit = commit_target(commit);
        let head_of = commit.clone();
        commit_actions_trigger(labelled)
            .ml_auto()
            .disabled(self.operation_shown().is_some())
            .app_menu(move |menu, window, cx| {
                Self::recovery_context_menu(menu, &owner, &repository, &commit, window, cx)
            })
            .follows_writes(cx.entity().downgrade())
            .follows_head_of(head_of)
            .into_any_element()
    }

    pub(super) fn recovery_context_menu(
        menu: PopupMenu,
        owner: &WeakEntity<Self>,
        repository: &Option<PathBuf>,
        commit: &Arc<CommitTarget>,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        let Some(this) = owner.upgrade() else {
            return menu;
        };
        let (paused, wait, current, compare_with, custom_commit_commands) = {
            let this = this.read(cx);
            let (paused, wait, current) = this.commit_menu_state(commit);
            let compare_with = this.compare_partner_for(&commit.oid);
            let custom = this.matching_custom_commands(preferences::CustomCommandScope::Commit);
            (paused, wait, current, compare_with, custom)
        };
        commit_menu(
            menu,
            owner,
            repository,
            commit,
            (paused, wait),
            current,
            compare_with,
            custom_commit_commands,
            window,
            cx,
        )
    }

    fn compare_partner_for(&self, commit_oid: &str) -> Option<String> {
        let marked = self.selected_compare_commit.as_deref()?;
        if marked != commit_oid {
            Some(marked.to_owned())
        } else {
            self.selected_commit
                .and_then(|i| self.commits.get(i))
                .map(|c| c.oid.as_str())
                .filter(|selected| *selected != commit_oid)
                .map(str::to_owned)
        }
    }

    pub(super) fn keyboard_commit_menu(
        owner: WeakEntity<Self>,
        repository: Option<PathBuf>,
        commit: Arc<CommitTarget>,
    ) -> impl Fn(PopupMenu, &GitTurtle, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static
    {
        move |menu, app, window, cx| {
            let (paused, wait, current) = app.commit_menu_state(&commit);
            let compare_with = app.compare_partner_for(&commit.oid);
            let custom_commit_commands =
                app.matching_custom_commands(preferences::CustomCommandScope::Commit);
            commit_menu(
                menu,
                &owner,
                &repository,
                &commit,
                (paused, wait),
                current,
                compare_with,
                custom_commit_commands,
                window,
                cx,
            )
        }
    }

    pub(super) fn refuse_commit_menu_while_paused(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.refuse_while_paused(None, window, cx);
    }

    fn commit_menu_state(
        &self,
        commit: &CommitTarget,
    ) -> (bool, Option<native_accessibility::MenuWait>, bool) {
        let paused = self.integration_state.is_some();
        let current = self
            .work_status
            .as_ref()
            .and_then(|status| status.head.as_ref())
            == Some(&commit.oid);
        (paused, self.menu_wait(), current)
    }

    pub(super) fn choose_commit_recovery(
        &mut self,
        kind: RecoveryKind,
        commit: Arc<CommitTarget>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.integration_state.is_some() {
            self.refuse_while_paused(None, window, cx);
            return;
        }
        if matches!(kind, RecoveryKind::Revert | RecoveryKind::CherryPick)
            && commit.parents.len() > 1
        {
            let owner = cx.entity().downgrade();
            let repository = self.path.clone();
            window.open_alert_dialog(cx, move |dialog, window, _| {
                dialog
                    .title("Choose the mainline parent")
                    .width(appearance::dialog_width(px(560.), window))
                    .max_h(appearance::dialog_max_height(window))
                    .child(
                        div()
                            .text_size(crate::appearance::ui_text(12.))
                            .child(format!(
                                "{} is a merge commit. Choose the parent against which its change should be calculated.",
                                short_oid(&commit.oid)
                            )),
                    )
                    .child(crate::native_accessibility::clips_children(
                        div()
                            .id("recovery-mainline-parents")
                            .max_h(px(320.))
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .children(commit.parents.iter().enumerate().take(128).map(
                                |(index, parent)| {
                                    let owner = owner.clone();
                                    let repository = repository.clone();
                                    let oid = commit.oid.clone();
                                    button(
                                        ("recovery-mainline", index),
                                        format!("Parent {} · {}", index + 1, short_oid(parent)),
                                        "",
                                        false,
                                    )
                                    .debug_selector(move || format!("recovery-mainline-{index}"))
                                    .w_full()
                                    .on_click(move |_, window, cx| {
                                        let _ = owner.update(cx, |this, cx| {
                                            if this.path == repository
                                                && this.page == AppPage::Repository
                                            {
                                                window.close_dialog(cx);
                                                this.prepare_commit_recovery(
                                                    kind,
                                                    oid.clone(),
                                                    Some(index + 1),
                                                    window,
                                                    cx,
                                                );
                                            }
                                        });
                                    })
                                },
                            )),
                    ))
                    .footer(crate::tags::dialog_dismiss_footer("Cancel"))
            });
        } else {
            self.prepare_commit_recovery(kind, commit.oid.clone(), None, window, cx);
        }
    }

    pub(super) fn prepare_commit_recovery(
        &mut self,
        kind: RecoveryKind,
        oid: String,
        mainline: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.read_recovery(
            move |repo| {
                let plan = repo.recovery_plan(kind, Some(&oid), mainline)?;
                anyhow::ensure!(
                    plan.target.oid == oid,
                    "The selected commit changed. Open its actions again."
                );
                if kind == RecoveryKind::Amend {
                    return Ok(Prepared::Amend(Arc::new(plan)));
                }
                let (title, action, command, consequence) = match kind {
                    RecoveryKind::Undo => (
                        "Undo last local commit",
                        "Undo local commit",
                        RecoveryCommand::Undo { plan: plan.clone() },
                        "Move the current branch back one commit while preserving the exact index and working files. The undone commit remains staged relative to the previous commit; your existing unstaged edits remain available.",
                    ),
                    RecoveryKind::Revert => (
                        "Revert commit",
                        "Create revert commit",
                        RecoveryCommand::Revert { plan: plan.clone() },
                        "Create a new commit that reverses this commit's change. Existing commits remain in history. Conflicts pause the operation for review in Changes.",
                    ),
                    RecoveryKind::CherryPick => (
                        "Cherry-pick commit",
                        "Cherry-pick commit",
                        RecoveryCommand::CherryPick { plan: plan.clone() },
                        "Apply this commit's change to the current branch as a new commit. Conflicts pause the operation for review in Changes.",
                    ),
                    RecoveryKind::Amend => unreachable!(),
                };
                let mut explanation = format!(
                    "{} · {}\n\nTarget branch: {} at {}\n\n{consequence}",
                    short_oid(&plan.target.oid),
                    plan.target.subject,
                    plan.current.branch,
                    short_oid(&plan.current.head)
                );
                if let Some(parent) = plan.mainline {
                    explanation.push_str(&format!(
                        "\n\nMainline: parent {parent} · {}",
                        short_oid(&plan.target.parents[parent - 1])
                    ));
                }
                append_paths(&mut explanation, &plan.affected_paths);
                if kind != RecoveryKind::Undo {
                    explanation.push_str(
                        "\n\nGit uses its configured hooks and signing. This action does not contact a remote.",
                    );
                }
                Ok(Prepared::Confirmation {
                    title: title.into(),
                    explanation,
                    action,
                    command: command.into(),
                })
            },
            None,
            window,
            cx,
        );
    }

    fn show_amend_form(
        &mut self,
        plan: Arc<CommitRecoveryPlan>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = self.path.clone();
        let reuse = self
            .recovery
            .amend
            .as_ref()
            .filter(|form| {
                let form = form.read(cx);
                form.repository == path && form.plan.target.oid == plan.target.oid
            })
            .cloned();
        let form = if let Some(form) = reuse {
            form.update(cx, |form, _| form.plan = Arc::clone(&plan));
            form
        } else {
            let host: Rc<dyn RecoveryHost> = Rc::new(AppRecoveryHost(cx.entity().downgrade()));
            cx.new(|cx| AmendForm::new(host, path, plan, window, cx))
        };
        self.recovery.amend = Some(form.clone());
        show_amend(form, window, cx);
    }

    pub(super) fn open_reset_commit(
        &mut self,
        oid: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.read_recovery(
            move |repo| Ok(Prepared::Reset(Arc::new(repo.reset_plan(&oid)?))),
            None,
            window,
            cx,
        );
    }

    pub(super) fn open_checkout_detached(
        &mut self,
        oid: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.read_recovery(
            move |repo| {
                Ok(Prepared::CheckoutDetached(Arc::new(
                    repo.checkout_detached_plan(&oid)?,
                )))
            },
            None,
            window,
            cx,
        );
    }

    pub(super) fn copy_commit_patch(
        &mut self,
        oid: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = self.repository.clone() else {
            return;
        };
        let repository = repo.path().to_owned();
        let short = short_oid(&oid);
        let response = self
            .operations
            .submit_read(move || repo.commit_patch(&oid, &HistoryCancellation::default()));
        cx.spawn_in(window, async move |this, cx| {
            let result = response
                .await
                .unwrap_or_else(|_| Err(anyhow::anyhow!("Patch export was interrupted.")));
            let _ = this.update_in(cx, |this, window, cx| {
                if this.path.as_ref() != Some(&repository) {
                    return;
                }
                match result {
                    Ok(patch) => {
                        copy_feedback::copy(window, cx, None, "commit patch", patch);
                        this.status = format!("Copied patch for {short}");
                    }
                    Err(error) => {
                        this.operation_error = Some(crate::views::OperationFailure::of(&error));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn show_reset_dialog(
        &mut self,
        plan: Arc<ResetPlan>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let host: Rc<dyn RecoveryHost> = Rc::new(AppRecoveryHost(cx.entity().downgrade()));
        let repository = self.path.clone();
        let form = cx.new(|_| ResetForm {
            plan: Arc::clone(&plan),
            mode: ResetMode::Mixed,
        });
        let state = ResetDialogState::new();
        window.open_alert_dialog(cx, move |dialog, window, cx| {
            build_reset_dialog(
                dialog,
                Rc::clone(&host),
                repository.clone(),
                Arc::clone(&plan),
                form.clone(),
                state.clone(),
                window,
                cx,
            )
        });
    }

    pub(super) fn open_stash_selected(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.operation_busy.is_some() || paths.is_empty() {
            return;
        }
        let path = self.path.clone();
        let host: Rc<dyn RecoveryHost> = Rc::new(AppRecoveryHost(cx.entity().downgrade()));
        let form = cx.new(|cx| StashForm::new_with_paths(host, path, Some(paths), window, cx));
        self.recovery.stash = Some(form.clone());
        show_stash_form(form, window, cx);
    }

    fn open_stash_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.operation_busy.is_some() {
            return;
        }
        let path = self.path.clone();
        let form = self
            .recovery
            .stash
            .as_ref()
            .filter(|form| {
                let form = form.read(cx);
                form.repository == path && form.selected_paths.is_none()
            })
            .cloned()
            .unwrap_or_else(|| {
                let host: Rc<dyn RecoveryHost> = Rc::new(AppRecoveryHost(cx.entity().downgrade()));
                cx.new(|cx| StashForm::new(host, path, window, cx))
            });
        self.recovery.stash = Some(form.clone());
        show_stash_form(form, window, cx);
    }

    pub(super) fn open_stashes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_stash_browser(window, cx);
    }

    pub(super) fn open_stash_browser(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<StashBrowser>> {
        if self.operation_busy.is_some() {
            return None;
        }
        let repo = self.repository.clone()?;
        let host: Rc<dyn RecoveryHost> = Rc::new(AppRecoveryHost(cx.entity().downgrade()));
        let browser = cx.new(|cx| StashBrowser::new(host, repo, window, cx));
        let list = browser.read(cx).stash_focus.clone();
        self.show_stashes(browser.clone(), &list, false, window, cx);
        Some(browser)
    }

    fn show_stashes(
        &mut self,
        browser: Entity<StashBrowser>,
        focus: &FocusHandle,
        returning: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let opened = browser.clone();
        self.recovery.browser = Some(browser.downgrade());
        window.open_alert_dialog(cx, move |dialog, window, _| {
            build_stashes_dialog(dialog, browser.clone(), returning, window)
        });
        let dialog_focus = window.focused(cx);
        opened.update(cx, |browser, _| browser.dialog_focus = dialog_focus);
        focus.focus(window, cx);
        self.focus_ring.mark(window);
        window.refresh();
    }

    fn reopen_stashes(
        &mut self,
        browser: Entity<StashBrowser>,
        acted: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let repository = browser.read(cx).repository.path().to_owned();
        if self.operation_busy.is_some()
            || self.page != AppPage::Repository
            || self.path.as_ref() != Some(&repository)
            || window.has_active_dialog(cx)
            || window.has_active_sheet(cx)
        {
            return;
        }
        let focus = acted.unwrap_or_else(|| browser.read(cx).stash_focus.clone());
        self.show_stashes(browser.clone(), &focus, true, window, cx);
        browser.update(cx, |browser, cx| browser.read_again(window, cx));
    }

    fn create_branch_from_stash_entry(
        &mut self,
        browser: Entity<StashBrowser>,
        repository: GitRepository,
        stash: StashEntry,
        acted: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let host: Rc<dyn RecoveryHost> = Rc::new(AppRecoveryHost(cx.entity().downgrade()));
        let reopen_owner = cx.entity().downgrade();
        let reopen: gitturtle_recovery_ui::recovery::ReopenStashFn = Rc::new(move |window, cx| {
            let (browser, acted) = (browser.clone(), acted.clone());
            let _ = reopen_owner.update(cx, |this, cx| {
                this.reopen_stashes(browser, acted, window, cx);
            });
        });
        let branch_input = cx.new(|cx| InputState::new(window, cx).placeholder("new-branch-name"));
        branch_input.focus_handle(cx).focus(window, cx);
        let error_slot: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        window.open_alert_dialog(cx, move |dialog, window, cx| {
            build_create_branch_from_stash_dialog(
                dialog,
                Rc::clone(&host),
                repository.clone(),
                stash.clone(),
                branch_input.clone(),
                Rc::clone(&error_slot),
                Rc::clone(&reopen),
                window,
                cx,
            )
        });
    }

    pub(super) fn refresh_open_stashes(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if window.has_active_sheet(cx) || !window.has_active_dialog(cx) {
            return false;
        }
        let Some(browser) = self.recovery.browser.as_ref().and_then(WeakEntity::upgrade) else {
            return false;
        };
        let dialog = browser.read(cx).dialog_focus.clone();
        if !dialog.is_some_and(|focus| focus.contains_focused(window, cx)) {
            return false;
        }
        browser.update(cx, |browser, cx| browser.refresh_saved_stashes(window, cx));
        true
    }

    pub(super) fn finish_recovery_write(
        &mut self,
        repository: &PathBuf,
        command: &RecoveryCommand,
        succeeded: bool,
        cx: &mut Context<Self>,
    ) {
        match command {
            RecoveryCommand::Amend { message, .. } => {
                if let Some(form) = &self.recovery.amend
                    && form.read(cx).repository.as_ref() == Some(repository)
                {
                    if succeeded && form.read(cx).message(cx).as_ref() == Some(message) {
                        self.recovery.amend = None;
                    } else if !succeeded {
                        form.update(cx, |form, cx| {
                            form.error = self.tab_operation_error(repository);
                            cx.notify();
                        });
                    }
                }
            }
            RecoveryCommand::CreateStash { name, .. } => {
                if let Some(form) = &self.recovery.stash
                    && form.read(cx).repository.as_ref() == Some(repository)
                {
                    if succeeded && form.read(cx).name.read(cx).value().as_ref() == name {
                        self.recovery.stash = None;
                    } else if !succeeded {
                        form.update(cx, |form, cx| {
                            form.error = self.tab_operation_error(repository);
                            cx.notify();
                        });
                    }
                }
            }
            _ => {}
        }
    }
}

fn show_amend(form: Entity<AmendForm>, window: &mut Window, cx: &mut App) {
    form.update(cx, |form, _| form.opened += 1);
    window.open_alert_dialog(cx, move |dialog, window, cx| {
        build_amend_dialog(dialog, form.clone(), window, cx)
    });
}

fn show_stash_form(form: Entity<StashForm>, window: &mut Window, cx: &mut App) {
    form.update(cx, |form, _| form.opened += 1);
    window.open_alert_dialog(cx, move |dialog, window, _| {
        build_stash_form_dialog(dialog, form.clone(), window)
    });
}

fn working_menu_item(
    menu: PopupMenu,
    label: &'static str,
    refused: bool,
    wait: Option<native_accessibility::MenuWait>,
    owner: &WeakEntity<GitTurtle>,
    repository: &Option<PathBuf>,
    action: impl Fn(&mut GitTurtle, &mut Window, &mut Context<GitTurtle>) + 'static,
) -> PopupMenu {
    menu.item(working_item(
        label, refused, wait, owner, repository, action,
    ))
}

fn working_item(
    label: impl Into<SharedString>,
    refused: bool,
    wait: Option<native_accessibility::MenuWait>,
    owner: &WeakEntity<GitTurtle>,
    repository: &Option<PathBuf>,
    action: impl Fn(&mut GitTurtle, &mut Window, &mut Context<GitTurtle>) + 'static,
) -> PopupMenuItem {
    let owner = owner.clone();
    let repository = repository.clone();
    native_accessibility::waiting_item(label, refused, wait).on_click(move |_, window, cx| {
        let _ = owner.update(cx, |this, cx| {
            if this.path == repository
                && this.page == AppPage::Repository
                && this.operation_busy.is_none()
            {
                action(this, window, cx);
            }
        });
    })
}

#[expect(clippy::too_many_arguments)]
fn commit_menu(
    mut menu: PopupMenu,
    owner: &WeakEntity<GitTurtle>,
    repository: &Option<PathBuf>,
    commit: &Arc<CommitTarget>,
    (paused, wait): (bool, Option<native_accessibility::MenuWait>),
    current: bool,
    compare_with: Option<String>,
    custom_commit_commands: Vec<preferences::CustomCommand>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    for (label, kind) in [
        ("Revert this commit…", RecoveryKind::Revert),
        ("Cherry-pick this commit…", RecoveryKind::CherryPick),
    ] {
        let commit = Arc::clone(commit);
        menu = working_menu_item(
            menu,
            label,
            paused,
            wait,
            owner,
            repository,
            move |this, window, cx| {
                this.choose_commit_recovery(kind, Arc::clone(&commit), window, cx)
            },
        );
    }
    if current {
        menu = menu.separator();
        for (label, kind) in [
            ("Amend last commit…", RecoveryKind::Amend),
            ("Undo last local commit…", RecoveryKind::Undo),
        ] {
            let commit = Arc::clone(commit);
            menu = working_menu_item(
                menu,
                label,
                paused,
                wait,
                owner,
                repository,
                move |this, window, cx| {
                    this.choose_commit_recovery(kind, Arc::clone(&commit), window, cx)
                },
            );
        }
    }
    let owner_more = owner.clone();
    let repo_more = repository.clone();
    let commit_more = Arc::clone(commit);
    menu.separator()
        .submenu("More actions", window, cx, move |mut sub, _, _| {
            {
                let oid = commit_more.oid.clone();
                sub = working_menu_item(
                    sub,
                    "Reset branch here…",
                    paused,
                    wait,
                    &owner_more,
                    &repo_more,
                    move |this, window, cx| this.open_reset_commit(oid.clone(), window, cx),
                );
            }
            {
                let oid = commit_more.oid.clone();
                sub = working_menu_item(
                    sub,
                    "Create branch here…",
                    paused,
                    wait,
                    &owner_more,
                    &repo_more,
                    move |this, window, cx| this.open_create_branch_at(oid.clone(), window, cx),
                );
            }
            {
                let oid = commit_more.oid.clone();
                sub = working_menu_item(
                    sub,
                    "Create tag here…",
                    paused,
                    wait,
                    &owner_more,
                    &repo_more,
                    move |this, window, cx| this.open_create_tag_at(Some(oid.clone()), window, cx),
                );
            }
            {
                let oid = commit_more.oid.clone();
                sub = working_menu_item(
                    sub,
                    "Checkout detached…",
                    paused,
                    wait,
                    &owner_more,
                    &repo_more,
                    move |this, window, cx| this.open_checkout_detached(oid.clone(), window, cx),
                );
            }
            {
                let oid = commit_more.oid.clone();
                sub = working_menu_item(
                    sub,
                    "Start git bisect from here…",
                    paused,
                    wait,
                    &owner_more,
                    &repo_more,
                    move |this, window, cx| {
                        this.open_start_bisect_dialog(Some(oid.clone()), window, cx)
                    },
                );
            }
            if !custom_commit_commands.is_empty() {
                sub = sub.separator();
                for cmd in &custom_commit_commands {
                    let cmd = cmd.clone();
                    let oid = commit_more.oid.clone();
                    let label = cmd.name.clone();
                    let owner = owner_more.clone();
                    let repo = repo_more.clone();
                    sub = sub.item(PopupMenuItem::new(label).disabled(wait.is_some()).on_click(
                        move |_, window, cx| {
                            let _ = owner.update(cx, |this, cx| {
                                if this.path == repo && this.page == AppPage::Repository {
                                    let branch =
                                        this.work_status.as_ref().and_then(|s| s.branch.clone());
                                    this.run_custom_command(
                                        cmd.clone(),
                                        branch,
                                        Some(oid.clone()),
                                        None,
                                        window,
                                        cx,
                                    );
                                }
                            });
                        },
                    ));
                }
            }
            {
                let oid = commit_more.oid.clone();
                sub = working_menu_item(
                    sub,
                    "Interactive rebase…",
                    paused,
                    wait,
                    &owner_more,
                    &repo_more,
                    move |this, window, cx| {
                        this.open_interactive_rebase(Some(oid.clone()), window, cx)
                    },
                );
            }
            sub = sub.separator();
            if !current {
                let oid = commit_more.oid.clone();
                sub = working_menu_item(
                    sub,
                    "Compare with HEAD",
                    false,
                    wait,
                    &owner_more,
                    &repo_more,
                    move |this, window, cx| {
                        this.compare_revisions_direct(
                            oid.clone(),
                            "HEAD".into(),
                            ComparisonMode::Endpoints,
                            window,
                            cx,
                        )
                    },
                );
            }
            {
                let oid = commit_more.oid.clone();
                sub = working_menu_item(
                    sub,
                    "Compare with working tree",
                    false,
                    wait,
                    &owner_more,
                    &repo_more,
                    move |this, window, cx| {
                        this.compare_revision_with_working(oid.clone(), window, cx)
                    },
                );
            }
            if let Some(other) = &compare_with {
                let oid = commit_more.oid.clone();
                let other = other.clone();
                sub = working_menu_item(
                    sub,
                    "Compare selected",
                    false,
                    wait,
                    &owner_more,
                    &repo_more,
                    move |this, window, cx| {
                        this.compare_revisions_direct(
                            other.clone(),
                            oid.clone(),
                            ComparisonMode::Endpoints,
                            window,
                            cx,
                        )
                    },
                );
            }
            sub = sub.separator();
            {
                let oid = commit_more.oid.clone();
                sub = sub.item(
                    PopupMenuItem::new("Copy hash").on_click(move |_, window, cx| {
                        copy_feedback::copy(window, cx, None, "commit hash", oid.clone());
                    }),
                );
            }
            {
                let subject = commit_more.subject.clone();
                sub = sub.item(PopupMenuItem::new("Copy subject").on_click(
                    move |_, window, cx| {
                        copy_feedback::copy(window, cx, None, "commit subject", subject.clone());
                    },
                ));
            }
            {
                let owner = owner_more.clone();
                let repository = repo_more.clone();
                let oid = commit_more.oid.clone();
                sub = sub.item(
                    PopupMenuItem::new("Copy patch").on_click(move |_, window, cx| {
                        let _ = owner.update(cx, |this, cx| {
                            if this.path == repository && this.page == AppPage::Repository {
                                this.copy_commit_patch(oid.clone(), window, cx);
                            }
                        });
                    }),
                );
            }
            sub
        })
}

#[cfg(test)]
pub(crate) async fn open_selected_stash(app: &Entity<GitTurtle>, cx: &mut gpui::VisualTestContext) {
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_stashes(window, cx)));
    let browser = app
        .read_with(cx, |app, _| app.recovery.browser.clone())
        .and_then(|browser| browser.upgrade())
        .expect("the Stashes dialog opens");
    let read = browser.update(cx, |this, _| this.list_task.take());
    read.expect("the list is read").await;
    cx.update(|window, cx| browser.update(cx, |this, cx| this.select_stash(0, window, cx)));
    let read = browser.update(cx, |this, _| this.metadata_task.take());
    read.expect("the stash is read").await;
    cx.executor().run_until_parked();
    assert!(
        browser.read_with(cx, |this, _| this.snapshot.is_some()),
        "the stash was inspected"
    );
}

#[cfg(test)]
pub(crate) fn stash_restore_line(app: &GitTurtle, cx: &App) -> Option<String> {
    let browser = app.recovery.browser.as_ref()?.upgrade()?;
    browser.read(cx).restore_line.clone()
}

#[cfg(test)]
pub(crate) fn open_stash_list(
    app: &GitTurtle,
    cx: &App,
) -> Option<(Entity<StashBrowser>, FocusHandle)> {
    let browser = app.recovery.browser.as_ref()?.upgrade()?;
    let list = browser.read(cx).stash_focus.clone();
    Some((browser, list))
}

#[cfg(test)]
impl crate::focus_ring::sweep::Opened for Option<Entity<StashBrowser>> {
    fn finish(self, cx: &mut VisualTestContext) {
        if let Some(browser) = self {
            StashBrowser::lands(&browser, cx);
        }
    }
}

#[cfg(test)]
pub(crate) fn prepare_amend(
    app: &mut GitTurtle,
    head: String,
    window: &mut Window,
    cx: &mut Context<GitTurtle>,
) {
    app.prepare_commit_recovery(RecoveryKind::Amend, head, None, window, cx);
}

#[cfg(test)]
pub(crate) fn amend_description(app: &GitTurtle, cx: &App) -> Option<Entity<TextareaState>> {
    let form = app.recovery.amend.as_ref()?;
    Some(form.read(cx).fields.as_ref()?.description.clone())
}

#[cfg(test)]
#[path = "recovery_tests/mod.rs"]
mod tests;
