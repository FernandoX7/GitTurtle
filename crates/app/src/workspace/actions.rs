use super::working_view::PressedThrough as _;
use super::*;
use gitturtle_core::{ChangeArea, ChangeStatus, WriteCommand};
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::prelude::FluentBuilder;
use std::rc::Rc;

/// [`GitTurtle::dialog_refusal`] for a dialog that holds its window's
/// `owner`, refused and dimmed once that window is gone.
pub(crate) fn dialog_refusal(
    owner: &WeakEntity<GitTurtle>,
    path: Option<&std::path::Path>,
    cx: &App,
) -> (bool, bool) {
    owner
        .upgrade()
        .map_or((true, true), |owner| owner.read(cx).dialog_refusal(path))
}

/// A control of a dialog the window builds in its own render, as the kit's
/// alert dialogs are, given `owner`'s [`dialog_refusal`] for `path` once it
/// lays out: the window cannot be read while it renders.
pub(crate) fn dialog_refusing(
    owner: WeakEntity<GitTurtle>,
    path: Option<std::path::PathBuf>,
    build: impl FnOnce(bool, bool) -> AnyElement + 'static,
) -> DialogRefusing {
    DialogRefusing {
        owner,
        path,
        build: Box::new(build),
    }
}

/// See [`dialog_refusing`].
#[derive(IntoElement)]
pub(crate) struct DialogRefusing {
    owner: WeakEntity<GitTurtle>,
    path: Option<std::path::PathBuf>,
    build: Box<dyn FnOnce(bool, bool) -> AnyElement>,
}

impl RenderOnce for DialogRefusing {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let (refused, dimmed) = dialog_refusal(&self.owner, self.path.as_deref(), cx);
        (self.build)(refused, dimmed)
    }
}

impl GitTurtle {
    /// Submits `command`, asked for from `origin`. Once Git reports success,
    /// while its repository is still the one shown, the control `origin`
    /// marks, if any, confirms it where it was touched
    /// (`copy_feedback::confirm`), the outcome is announced once and the
    /// status line records it, and the window-wide notice stays down. A
    /// failure, an uncertain result, or a write with no `origin` or whose
    /// repository is no longer shown keeps today's error or notice; nothing
    /// is retried.
    pub(crate) fn write_from(
        &mut self,
        command: WriteCommand,
        label: &'static str,
        origin: Option<confirmations::Origin>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.operation_busy.is_some() {
            return;
        }
        let downloading_lfs = matches!(&command, WriteCommand::DownloadLfs(_));
        if !downloading_lfs {
            self.close_inspections(window, cx);
        }
        let Some(repo) = self.repository.clone() else {
            return;
        };
        // Once the write will run: begun before this return, a download
        // stayed running for whoever asked, which waited for its end for
        // good.
        let lfs_selection = match &command {
            WriteCommand::DownloadLfs(plan) => self.lfs_download_begins(Some(&plan.target)),
            _ => None,
        };
        let path = repo.path().to_owned();
        let ending_integration = matches!(
            &command,
            WriteCommand::Integration(
                gitturtle_core::IntegrationCommand::Abort { .. }
                    | gitturtle_core::IntegrationCommand::Quit { .. }
            )
        );
        let resolved_path = match &command {
            WriteCommand::Integration(gitturtle_core::IntegrationCommand::Resolve {
                expected,
                ..
            }) if !matches!(
                &command,
                WriteCommand::Integration(gitturtle_core::IntegrationCommand::Resolve {
                    resolution: gitturtle_core::ConflictResolution::Save { .. },
                    ..
                })
            ) =>
            {
                Some(expected.path.clone())
            }
            _ => None,
        };
        let was_squash_merge = matches!(
            &command,
            WriteCommand::Integration(gitturtle_core::IntegrationCommand::MergeWithOptions {
                mode: gitturtle_core::MergeMode::Squash,
                ..
            })
        );
        let submitted_message = match &command {
            WriteCommand::Commit { message } | WriteCommand::CommitWithOptions { message, .. } => {
                Some(message.clone())
            }
            _ => None,
        };
        let submitted_branch = match &command {
            WriteCommand::Checkout { branch } => Some(branch.clone()),
            WriteCommand::CreateBranch { name, .. } => Some(name.clone()),
            _ => None,
        };
        let success_notice = match &command {
            WriteCommand::Integration(gitturtle_core::IntegrationCommand::Resolve {
                expected,
                resolution: gitturtle_core::ConflictResolution::Save { .. },
            }) => Some(format!(
                "Saved {} · remains unresolved until explicitly staged",
                expected.path.display()
            )),
            WriteCommand::Integration(gitturtle_core::IntegrationCommand::Resolve {
                expected,
                ..
            }) => Some(format!("Resolved and staged {}", expected.path.display())),
            WriteCommand::Integration(gitturtle_core::IntegrationCommand::Continue {
                expected,
            }) => Some(format!(
                "Continued {} on {}",
                expected.kind.label().to_lowercase(),
                expected.branch
            )),
            WriteCommand::Integration(gitturtle_core::IntegrationCommand::Abort { expected }) => {
                Some(format!(
                    "Aborted {} on {}",
                    expected.kind.label().to_lowercase(),
                    expected.branch
                ))
            }
            WriteCommand::Integration(gitturtle_core::IntegrationCommand::Quit { expected }) => {
                Some(format!(
                    "Stopped {} and kept the current files",
                    expected.kind.label().to_lowercase()
                ))
            }
            WriteCommand::Stage { paths } => Some(match paths.as_slice() {
                [path] => format!("Staged {}", path.display()),
                _ => "Staged selected changes".into(),
            }),
            WriteCommand::Unstage { paths } => Some(match paths.as_slice() {
                [path] => format!("Unstaged {}", path.display()),
                _ => "Unstaged selected changes".into(),
            }),
            WriteCommand::StageAll => Some("Staged all working changes".into()),
            WriteCommand::UnstageAll => Some("Unstaged all changes".into()),
            WriteCommand::Checkout { branch } => Some(format!("Switched to {branch}")),
            WriteCommand::CheckoutDetached(plan) => Some(format!(
                "Checked out detached HEAD at {}",
                short_oid(&plan.target_oid)
            )),
            WriteCommand::CreateBranch { name, .. } => {
                Some(format!("Created and switched to {name}"))
            }
            WriteCommand::Fetch { remote, prune } => Some(if *prune {
                format!("Fetched {remote} (pruned deleted remote branches)")
            } else {
                format!("Fetched {remote}")
            }),
            WriteCommand::FetchAll { prune } => Some(if *prune {
                "Fetched all remotes (pruned deleted remote branches)".into()
            } else {
                "Fetched all remotes".into()
            }),
            WriteCommand::Pull { remote, branch }
            | WriteCommand::PullWithStrategy { remote, branch, .. } => {
                Some(format!("Pulled {remote}/{branch}"))
            }
            WriteCommand::ApplyPatch { .. } => Some("Applied patch to working tree".into()),
            WriteCommand::Bisect(bisect) => Some(match bisect.as_ref() {
                gitturtle_core::BisectCommand::Start { .. } => "Started git bisect".into(),
                gitturtle_core::BisectCommand::Good { .. } => "Marked bisect commit good".into(),
                gitturtle_core::BisectCommand::Bad { .. } => "Marked bisect commit bad".into(),
                gitturtle_core::BisectCommand::Skip { .. } => "Skipped bisect commit".into(),
                gitturtle_core::BisectCommand::Reset { .. } => "Ended git bisect".into(),
            }),
            WriteCommand::Submodule(submodule) => Some(match submodule.as_ref() {
                gitturtle_core::SubmoduleCommand::Init { path } => match path {
                    Some(path) => format!("Initialized submodule {}", path.display()),
                    None => "Initialized submodules".into(),
                },
                gitturtle_core::SubmoduleCommand::Update { path, .. } => match path {
                    Some(path) => format!("Updated submodule {}", path.display()),
                    None => "Updated submodules".into(),
                },
            }),
            WriteCommand::CheckoutPullRequest {
                number,
                local_branch,
                ..
            } => Some(format!("Checked out PR #{number} into {local_branch}")),
            WriteCommand::Push {
                remote,
                local_branch,
                remote_branch,
            } => Some(format!("Pushed {local_branch} to {remote}/{remote_branch}")),
            WriteCommand::Branch(branch) => match branch.as_ref() {
                gitturtle_core::BranchCommand::CreateTracking { plan } => {
                    let upstream = plan.remote_ref.trim_start_matches("refs/remotes/");
                    Some(if plan.checkout {
                        format!("Created and switched to {} · tracks {upstream}", plan.name)
                    } else {
                        format!("Created {} · tracks {upstream}", plan.name)
                    })
                }
                _ => None,
            },
            _ => None,
        };
        // A Fetch or Pull that brought nothing new (`WriteOutcome::up_to_date`)
        // says so in the status line and its announcement, naming what it
        // read: a Fetch the remote, whose every ref it compared, a Pull the
        // branch it pulled. Its control still reads Fetched or Pulled, whose
        // width is the control's own.
        let up_to_date_notice = match &command {
            WriteCommand::Fetch { remote, .. } => {
                Some(format!("Up to date with {remote} · nothing new"))
            }
            WriteCommand::FetchAll { .. } => {
                Some("Up to date with all remotes · nothing new".into())
            }
            WriteCommand::Pull { remote, branch }
            | WriteCommand::PullWithStrategy { remote, branch, .. } => {
                Some(format!("Up to date with {remote}/{branch} · nothing new"))
            }
            _ => None,
        };
        let submitted_profile = if let WriteCommand::ApplyProfile(plan) = &command {
            self.submitted_profile(plan)
        } else {
            None
        };
        let tag_command = if let WriteCommand::Tag(command) = &command {
            Some(Arc::clone(command))
        } else {
            None
        };
        let worktree_command = if let WriteCommand::Worktree(command) = &command {
            Some(Arc::clone(command))
        } else {
            None
        };
        let recovery = if let WriteCommand::Recovery(command) = &command {
            Some(Arc::clone(command))
        } else {
            None
        };
        let refresh_history = matches!(
            &command,
            WriteCommand::Commit { .. }
                | WriteCommand::CommitWithOptions { .. }
                | WriteCommand::InteractiveRebase(_)
                | WriteCommand::Worktree(_)
                | WriteCommand::RecoverReflog(_)
                | WriteCommand::Branch(_)
                | WriteCommand::Tag(_)
                | WriteCommand::Checkout { .. }
                | WriteCommand::CheckoutDetached(_)
                | WriteCommand::CreateBranch { .. }
                | WriteCommand::Fetch { .. }
                | WriteCommand::FetchAll { .. }
                | WriteCommand::Pull { .. }
                | WriteCommand::PullWithStrategy { .. }
                | WriteCommand::Push { .. }
                | WriteCommand::Bisect(_)
                | WriteCommand::Submodule(_)
                | WriteCommand::CheckoutPullRequest { .. }
        ) || matches!(&command, WriteCommand::Integration(operation) if !matches!(operation, gitturtle_core::IntegrationCommand::Resolve { .. }))
            || matches!(
                &command,
                WriteCommand::Recovery(command)
                    if matches!(
                        command.as_ref(),
                        gitturtle_core::RecoveryCommand::Amend { .. }
                            | gitturtle_core::RecoveryCommand::Undo { .. }
                            | gitturtle_core::RecoveryCommand::Revert { .. }
                            | gitturtle_core::RecoveryCommand::CherryPick { .. }
                            | gitturtle_core::RecoveryCommand::Reset { .. }
                            | gitturtle_core::RecoveryCommand::CreateStash { .. }
                            | gitturtle_core::RecoveryCommand::PopStash { .. }
                            | gitturtle_core::RecoveryCommand::BranchFromStash { .. }
                            | gitturtle_core::RecoveryCommand::DropStash { .. }
                    )
            );
        self.operation_repository = Some(path.clone());
        self.operation_busy = Some(label);
        self.operation_error = None;
        self.operation_notice = None;
        self.status_outcome = None;
        self.work_generation = self.work_generation.wrapping_add(1);
        self.status_task = None;
        // A partial Stage or Unstage keeps the diff it was made in, with its
        // text, caret, selection, scroll and focus, through the write and
        // the reads after it, which land there in place
        // ([`Self::land_partial_write`]): torn down here, the Diff view read
        // "Choose a file" for the write's whole length, focus fell to the
        // window frame and the caret, selection and scroll were lost.
        let in_place = matches!(
            &command,
            WriteCommand::ApplyPartial { .. } | WriteCommand::DiscardPartial { .. }
        ) && self.lands_partial_write(cx);
        if self.mode == WorkspaceMode::Working && !downloading_lfs {
            self.invalidate_read();
            if !in_place {
                self.clear_preview();
                self.files.clear();
                self.file_paths.reset();
                self.selected_file = None;
            }
        }
        let target = activity::target(
            &command,
            self.work_status
                .as_ref()
                .and_then(|s| s.branch.as_deref())
                .unwrap_or("Current worktree"),
        );
        let activity_id = self.activity.begin(&path, label, &target);
        self.save_activity(window, cx);
        let control = self.begin_operation_control(window, cx);
        let activity_control = control.clone();
        let rewrite_capture = self.prepare_rewrite_capture(&command);
        let response = self.operations.submit_controlled(control, move || {
            if let Some(capture) = rewrite_capture {
                futures::executor::block_on(capture).map_err(|_| {
                    anyhow::anyhow!(
                        "Original-series save ended without a result. Git was not started"
                    )
                })??;
            }
            repo.execute(&command)
        });
        self.operation_task = Some(cx.spawn_in(window, async move |this,cx| {
            let result=response.await.unwrap_or_else(|_|Err(anyhow::anyhow!("Operation ended without a result. Refresh before retrying; repository state may have changed.")));
            let _=this.update_in(cx,|this,window,cx| {
                let (success, explanation) = match &result {
                    Ok(_) => (true, "Git reported that the operation completed.".to_owned()),
                    Err(error) => (false, format!("{error:#}")),
                };
                let uncertain = explanation.contains("without a result") || explanation.contains("timed out") || explanation.contains("deadline") || explanation.contains("exceeded");
                this.activity.finish(activity_id, success, activity_control.is_cancelled(), uncertain, &explanation);
                this.save_activity(window, cx);
                this.operation_busy=None;
                this.operation_repository=None;
                this.finish_operation_control(window, cx);
                let succeeded=result.is_ok();
                // Refused by the identity check before Git started
                // (`gitturtle_core::write_refused`): the tab's handle is on a
                // repository no longer at its path, so its reads recapture
                // the one found there, as a quiet read that finds a re-clone
                // does, whatever the write would have read after it.
                let refused = result.as_ref().err().is_some_and(gitturtle_core::write_refused);
                let lfs_failure = result.as_ref().err().filter(|_| downloading_lfs).map(|error| views::OperationFailure::of(error).banner());
                match result {
                    Ok(outcome) => {
                        if let Some(oid) = &outcome.commit_oid { this.tab_commit_receipt(&path, oid.clone()); }
                        let notice = if let (Some(oid), Some(message)) = (outcome.commit_oid.as_ref(), submitted_message.as_deref()) {
                            format!("Committed {} · {}", short_oid(oid), message.lines().next().unwrap_or_default())
                        } else if let Some(notice) = up_to_date_notice.as_ref().filter(|_| outcome.up_to_date) {
                            notice.clone()
                        } else if let Some(notice) = &success_notice {
                            notice.clone()
                        } else {
                            outcome.message.lines().find(|line| !line.trim().is_empty()).unwrap_or("Git operation completed").to_owned()
                        };
                        match origin.filter(|_| this.path.as_ref() == Some(&path) && this.page == AppPage::Repository) {
                            Some(origin) => {
                                this.tab_operation_feedback(&path, None, None, cx);
                                this.record_outcome(&path, notice.clone(), cx);
                                copy_feedback::confirm(window, cx, origin.mark(), notice);
                            }
                            None => this.tab_operation_feedback(&path, Some(notice), None, cx),
                        }
                    }
                    Err(error) => {
                        let failure = views::OperationFailure::of(&error);
                        let failure = if refused { failure.followed_by(REFUSED_READ_AGAIN) } else { failure };
                        this.tab_operation_feedback(&path, None, Some(failure), cx);
                    }
                }
                if let Some(profile) = submitted_profile { this.finish_profile_write(&path, profile, succeeded, window, cx); }
                if let Some(command) = &tag_command { this.finish_tag_write(&path, command, succeeded, cx); }
                if let Some(command) = &worktree_command { this.finish_worktree_write(&path, command, succeeded, window, cx); }
                if let Some(command) = &recovery { this.finish_recovery_write(&path, command, succeeded, cx); }
                if succeeded && ending_integration { this.conflict_drafts.retain(|(repository, _), _| repository != &path); }
                if succeeded && let Some(resolved) = &resolved_path {
                    this.conflict_drafts.remove(&(path.clone(), resolved.clone()));
                }
                if succeeded && let Some(message) = &submitted_message {
                    this.clear_committed_draft(&path, message, window, cx);
                }
                let follow_up_push = if succeeded && submitted_message.is_some() {
                    this.pending_push_after_commit.take().filter(|(push_path, ..)| {
                        push_path == &path && this.path.as_ref() == Some(&path)
                    })
                } else {
                    if submitted_message.is_some() {
                        this.pending_push_after_commit = None;
                    }
                    None
                };
                if succeeded && was_squash_merge && this.path.as_ref() == Some(&path) {
                    this.prefill_squash_message(path.clone(), window, cx);
                }
                if this.path.as_ref()==Some(&path) && succeeded && submitted_branch.as_deref().is_some_and(|branch| this.branch_name.read(cx).value().trim() == branch) {
                    this.branch_name.update(cx,|input,cx|input.set_value("",window,cx));
                }
                let download = downloading_lfs.then(|| (succeeded, this.lfs_download_ends(lfs_failure, lfs_selection)));
                this.read_after_write(&path, refresh_history || refused, download, window, cx);
                if let Some((_, remote, local_branch, remote_branch)) = follow_up_push {
                    this.write(
                        WriteCommand::Push {
                            remote,
                            local_branch,
                            remote_branch,
                        },
                        "Pushing branch…",
                        window,
                        cx,
                    );
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// The reads a write in `path` asks for as it ends: a write that
    /// `refresh_history` names refreshes quietly, keeping what History and
    /// Changes show; an LFS `download` reloads only the preview it was asked
    /// from, if that preview is still shown; any other write reads the
    /// working state. Then a read asked for while the write ran, in
    /// whichever repository is shown, runs ([`Self::read_deferred_working`]).
    ///
    /// A write the identity check refused asks for the quiet refresh
    /// whatever it is, since its reopen recaptures the repository found at
    /// the path ([`REFUSED_READ_AGAIN`]). Read through the window's handle,
    /// the working state of a re-clone came back under the replaced
    /// repository's identity, and every Stage, Discard or other write that
    /// refreshes no History was refused again until Refresh.
    pub(crate) fn read_after_write(
        &mut self,
        path: &std::path::Path,
        refresh_history: bool,
        download: Option<(bool, Option<LfsView>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.path.as_deref() == Some(path) {
            if refresh_history {
                // The quiet read reads the working state too, and gives a
                // selected row the preview Changes cleared as it opened
                // (`worker::QuietPreview::Changed`).
                self.working_read_deferred = None;
                self.refresh_after_write(path.to_owned(), window, cx);
            } else if let Some((succeeded, selection)) = download {
                // Only the preview the download was asked from reloads. A
                // view that has moved on meanwhile keeps its own preview,
                // which a working read here would clear and load again,
                // losing its scroll; Changes opened meanwhile reads below.
                let same_view = selection.as_ref().is_some_and(|(file, mode, generation)| {
                    self.mode == *mode
                        && self.generation == *generation
                        && self.selected_file.and_then(|index| self.files.get(index)) == Some(file)
                });
                if succeeded && same_view {
                    if self.mode == WorkspaceMode::Working {
                        if let Some((index, area)) = self.working_selected {
                            self.select_working(index, area, window, cx);
                        }
                    } else {
                        self.read_selected_preview(window, cx);
                    }
                }
            } else {
                // Menus wait for this read as for a reload
                // (`write_unsettled`).
                self.refresh_worktree(window, cx);
                self.status_after_write = Some(self.work_generation);
            }
        }
        self.read_deferred_working(window, cx);
    }

    pub(super) fn refresh_after_write(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.path.as_ref() != Some(&path) {
            return;
        }
        // A write changes repository state, not the user's browsing intent.
        // Reopening discarded the selected scope and restarted a retained query
        // over all refs. Quiet refresh resolves that same scope again while
        // keeping pinned search results, immutable comparisons and scroll/focus.
        self.queue_automatic_refresh(
            local_refresh::LocalChange {
                git: true,
                worktree: true,
                after_write: true,
                ..Default::default()
            },
            window,
            cx,
        );
    }

    /// The Working inspector's layout as last laid out, `width` being the
    /// inspector's expected width until it is first laid out. The shown tab
    /// holds it while another tab, mode or page is drawn and a warm tab keeps
    /// it, so Changes shown again lays its list and composer out where they
    /// were drawn; taken as the window renders (`render_repository`), not as
    /// the inspector is built in its frame, it outlasts the project pane
    /// coming and going too. Kept as element state, it lasted only while
    /// drawn: a Changes tab shown again laid its list and composer out from
    /// the estimates below and drew a second frame where they measured
    /// themselves. A resize, text size or density change while it is not
    /// drawn keeps it too, unlike History's list layouts: measured at the old
    /// size it is still nearer than the estimates, so the return draws the
    /// two frames a resize draws while Changes is shown, where estimates drew
    /// three.
    pub(crate) fn working_inspector_layout(
        &self,
        width: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<WorkingInspectorLayout> {
        let previous_list = self.working_scroll.0.borrow().last_item_size;
        let viewport = window.viewport_size().height;
        // Measure the list/composer body after Targets, feedback, the Changes
        // header and wrapping path/selection controls have taken their space.
        let layout = self.working_layout.take().unwrap_or_else(|| {
            cx.new(|_| WorkingInspectorLayout {
                height: (viewport - px(400.)).max(px(160.)),
                width,
                list_size: previous_list.map(|size| size.item),
                inspector: (viewport - px(200.)).max(px(160.)),
                scrolled_stops: None,
                row_controls: RowControls::default(),
            })
        });
        self.working_layout.set(Some(layout.clone()));
        layout
    }

    /// Whether menus refuse writes: one runs, or one has ended and the quiet
    /// reload it asked for (`refresh_after_write`) has not landed, so the
    /// window still shows what the write found. Built in between, a menu
    /// offered its items for that state: a commit's Revert of a commit an
    /// Undo had just taken away, or a branch's actions on a name a delete
    /// had just removed. A reload that another page or an open inspection
    /// holds off (`quiet_reads_held`), as Blame or File history open as the
    /// write ends, refuses nothing until it can run: menus stayed refused
    /// there, with nothing to say why, until the window returned to History
    /// or Changes. One that waits for a history load or search, as a
    /// selection's read puts it back to wait, still refuses, since the read
    /// starts it as it ends. A write that changes only the working state, as
    /// a Stage, reads the status again instead (`status_after_write`), which
    /// menus wait for as well: built as the write ended, a working row's
    /// menu offered Delete untracked file… for a file the Stage had just
    /// added. A read the watcher asked for refuses nothing.
    pub(crate) fn write_unsettled(&self) -> bool {
        self.operation_busy.is_some()
            || self
                .automatic
                .reloading_after_write(!self.quiet_reads_held())
            || (self.status_task.is_some() && self.status_after_write == Some(self.work_generation))
    }

    /// `width` is the inspector's width where the window pins it, otherwise
    /// the width it is expected to take until it is laid out; `layout` is its
    /// layout as last laid out ([`Self::working_inspector_layout`]).
    pub(crate) fn render_working_inspector(
        &self,
        layout: Entity<WorkingInspectorLayout>,
        width: Pixels,
        pinned: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        bind_working_keys(cx);
        let p = palette(cx);
        let previous_list = self.working_scroll.0.borrow().last_item_size;
        #[cfg(test)]
        WORKING_LAYOUT_STATE.with(|state| state.set(Some(layout.entity_id())));
        // The short form also shapes the controls above the body, so it is
        // chosen before layout from the body's height as last laid out; the
        // list and the composer are sized from its height in this frame as
        // it is prepainted (`WorkingBody`).
        let short = short_body(layout.read(cx).height);
        let fitted_width = if pinned { width } else { layout.read(cx).width };
        // Where the list and the composer scroll together, the body keeps the
        // scroll cue's gutter at its right (`tags::ScrollCue`), which it keeps
        // where it scrolled as last laid out, the cue's own rule, also in a
        // frame that no longer scrolls (`render_working_body`): what the body
        // holds is fitted to the width that leaves in the frame that keeps it.
        // Fitted to the inspector's width, Commit's label and the file rows
        // were laid out a gutter too wide and cut at its edge, at 18 pt in a
        // 461 × 490 window. The controls above the body keep the inspector's
        // width. The track lies over the rows' trailing inset, `px_3`, rather
        // than beside it: the list and the composer keep the body's whole
        // width, the list's edge beneath the track and its focus ring painted
        // over it (`list_edge`), 3 px
        // outside the thumb the track paints 4 px in, and their rows keep the
        // gutter less that inset at their right (`WorkingForms::trailing`),
        // so each row's content and its controls' rings end where the track
        // begins. Beside the whole gutter, "README.md" was drawn 76.5 px wide
        // for its 89.7 at 18 pt in a 430 × 490 window.
        let gutter = if self.working_body.scroll().max_offset().y > Pixels::ZERO {
            crate::tags::ScrollCue::gutter()
        } else {
            Pixels::ZERO
        };
        let trailing = trailing_room(gutter, window.rem_size() * 0.75, window.scale_factor());
        let body_width = fitted_width - trailing;
        let title_length = self.title_length(window, cx);
        let forms = self.working_forms(fitted_width, body_width, short, title_length, window, cx);
        // The measured body's height must not change the header height, which
        // would oscillate at a size threshold on successive layout passes.
        let header_height = WORKING_HEADER;
        let list_layout = layout.clone();
        let list_scroll = self.working_scroll.clone();
        let selected_row = self.actionable_working_rows().iter().position(
            |row| matches!(row, WorkingRow::File(index, area) if Some((*index, *area)) == self.working_selected),
        );
        let confirming_heading = self.confirming_heading(cx);
        let (reveal_row, row_count) = (
            window.pixel_snap(px(self.settings.density.file_row_height())),
            self.working_rows.len(),
        );
        // GPUI retains this content geometry in the scroll handle even while
        // Settings hides the inspector. Density changes must not reuse a pixel
        // offset that now points at a different set of rows. Rows that change
        // in number, as when a write's rows replace the empty list of its
        // pending filter, take this path too, so a confirming heading is
        // shown as the rows' arrival showed it.
        if let Some(size) =
            previous_list.filter(|size| size.contents.height != reveal_row * row_count as f32)
        {
            if let Some(heading) = confirming_heading {
                reveal_heading(
                    &self.working_scroll,
                    size.item.height,
                    reveal_row,
                    row_count,
                    selected_row,
                    heading,
                );
            } else if let Some(selected) = selected_row {
                self.working_scroll
                    .scroll_to_item(selected, ScrollStrategy::Nearest);
            }
            // Where the list scrolls with the composer, it comes back into
            // view with its selected file, at the body's top, only while
            // focus is in the list. Anywhere else, a composer stop, the
            // filter, another control or nothing, the body keeps its
            // offset, since a redraw without a focus change scrolls nothing:
            // returned to its top, a watcher's refresh moved Commit from
            // under a pointer that had scrolled to it. The list's own scroll
            // keeps the selected file among its rows, and a composer stop
            // the change moves is revealed again (`render_working_body`).
            if selected_row.is_some() && self.file_focus.contains_focused(window, cx) {
                self.working_body.scroll().set_offset(Point::default());
            }
        }
        let staged = self.working_paths.staged_count;
        // A marked tab's rows, counts and badge are those of the last status
        // read, while the header says "Changes": it lists none and says
        // "Changes unavailable", as before any status is read.
        let marked = self.shown_tab_unavailable();
        // Of the status the shown rows index, as their counts are.
        let shown_status = (self.shown_working_status()).filter(|_| !marked);
        let counted = shown_status.is_some();
        let total = shown_status.map_or(0, |status| status.entries.len());
        let conflicted = self.working_paths.conflicted;
        let identity_ready = self
            .profile
            .as_ref()
            .is_some_and(|p| !p.name.is_empty() && !p.email.is_empty());
        let busy = self.operation_busy.is_some();
        let refreshing = self.status_task.is_some();
        // What a busy spell makes unavailable refuses at once but looks it
        // only once the spell has lasted a moment (`BusyLook`).
        let looks_busy = self.busy_shown();
        // A result is on screen: the status's own rows, or, while a newer
        // status's are prepared, the rows kept from before, which keep the
        // layout they had.
        let shown = !marked
            && self.work_status.is_some()
            && !self.working_filter_waiting()
            && self.working_paths.error.is_none();
        // The commit waits for the rows it counts to be the status's own.
        let status_ready = shown && !self.working_paths.pending;
        // With nothing to list, one line says why (`empty_state`).
        let clean = (total == 0).then(|| {
            if shown {
                EmptyState::new(
                    "working-clean",
                    empty_state::working_clean_line(self.work_status.as_deref(), false),
                )
                .pane(cx)
            } else if !marked && self.working_read_pending() {
                // Its read may wait for a running write
                // (`Self::refresh_worktree`).
                EmptyState::new("working-reading", READING_WORKING_TREE).pane(cx)
            } else {
                // Refresh, in the header just above, reads it again; on a
                // marked tab the way back is the mark's, as the branch
                // picker names it, Open Repository among it.
                EmptyState::new("working-unavailable", "Changes unavailable")
                    .tooltip(if marked {
                        crate::branch_actions::UNAVAILABLE_WAY_BACK
                    } else {
                        "Refresh to read the working tree again."
                    })
                    .pane(cx)
            }
        });
        // Where the rows would start, at their text inset, the line and
        // Clear filter below it, which empties the field and moves to the
        // list (`empty_state`). Above and below, half the gap: the list is
        // as short as its floor in a half tile at 18 pt. Where the line would
        // wrap, as there, it takes its short form, and where its label does
        // not fit the list the action is its icon, named and tooltipped by
        // its label.
        let no_match = total > 0 && self.working_no_match();
        let unmatched = no_match.then(|| {
            let room = working_no_match_room(body_width, window);
            let labelled = room >= labelled_button_width(CLEAR_FILTER, &CLEAR_FILTER_LABEL, window);
            let clear = if labelled {
                empty_state::action("working-clear-filter", CLEAR_FILTER, "close")
            } else {
                crate::views::compact_control_name(
                    empty_state::action("working-clear-filter", "", "close"),
                    "working-clear-filter",
                    CLEAR_FILTER,
                )
                .tooltip(CLEAR_FILTER)
            };
            div()
                .pl_3()
                .pr(forms.row_end(window))
                .py(appearance::ui_size(empty_state::GAP / 2.))
                .child(
                    EmptyState::new("working-no-match", working_no_match_line(room, window))
                        .named(WORKING_NO_MATCH)
                        .action(clear.on_click(
                            cx.listener(|this, _, window, cx| {
                                this.clear_working_filter(window, cx)
                            }),
                        ))
                        .block(cx),
                )
        });
        // The commit waits for a write in flight and for the rows it counts
        // (`status_ready`), which its click refuses at once, and looks
        // unavailable for them once the spell looks busy.
        let commit_unavailable = staged == 0
            || conflicted
            || !identity_ready
            || self.commit_title.read(cx).value().trim().is_empty();
        let commit_disabled =
            ((busy || !status_ready) && (looks_busy || !shown)) || commit_unavailable;
        let commit_refused = busy || !status_ready || commit_unavailable;
        // An operation in progress replaces the composer with its banner.
        let composer = self
            .work_status
            .as_ref()
            .is_none_or(|status| status.operation.is_none());
        // A path filter that matches nothing: the list says so in its own
        // bounds, with Clear filter, and draws neither group's heading, as
        // with nothing to list; it keeps the room to show both whole.
        let floor = if no_match {
            working_no_match_floor(body_width, window)
        } else {
            working_list_floor(
                working_floor_rows(&self.working_rows),
                self.settings.density,
                window,
            )
        };
        // The composer's least height with its heading, a one-line
        // description counted (`ComposerMetrics::least`), chooses the form:
        // the heading leaves before the body would scroll.
        let least = if composer {
            let metrics = ComposerMetrics::new(short, true, window);
            let (rows, _) = self.composer_rows(
                &metrics,
                body_width,
                identity_ready,
                shown,
                title_length,
                window,
            );
            let section = self.description_section(&metrics, body_width, window);
            f32::from(metrics.least(rows, section))
        } else {
            0.
        };
        let fit = self.working_fit(
            forms,
            layout.read(cx).inspector,
            fitted_width,
            floor + least,
            window,
        );
        let metrics = ComposerMetrics::new(short, fit.heading, window);
        // The fields' rows but the description's field, at the interface
        // size: the composer prefers room for them whole with that field.
        let (rows, stops) = self.composer_rows(
            &metrics,
            body_width,
            identity_ready,
            shown,
            title_length,
            window,
        );
        // The Description section's own rows.
        let section = self.description_section(&metrics, body_width, window);
        let minimum = f32::from(metrics.least(rows, section));
        // A row that its Stage or Unstage moved travels to its slot above
        // the rows and beneath the section headings, and the list keeps the
        // slot empty until it lands (`motion`).
        let flight = self.working_flight(cx);
        let landing = flight
            .as_ref()
            .map(|flight| (flight.position, flight.slot.clone()));
        let row_height = px(self.settings.density.file_row_height());
        // The rows' controls take their handles from the layout, which keeps
        // where the focused one lies for the floor's fades.
        let controls = layout.read(cx).row_controls.clone();
        controls.begin(
            |control, drawn| self.lists_row_control(control, drawn),
            &self.file_focus,
            forms.file_action,
            window,
            cx,
        );
        // A wheel can take the control holding focus out of the drawn rows,
        // and a handle no element tracks takes its keys at the window's root,
        // past this page's Tab and arrow bindings. This element keeps it in
        // the frame, ahead of the rows, so a drawn row's Button, tracking the
        // same handle later in the frame, takes it back.
        let held_control = controls
            .held_handle(window)
            .map(|focus| div().absolute().size_0().track_focus(&focus));
        let row_controls = controls.clone();
        let pane_controls = controls.clone();
        let list = uniform_list(
            "working-files",
            self.working_rows.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                range
                    .map(|i| match &landing {
                        Some((position, slot)) if *position == i => {
                            crate::motion::slot(slot.clone(), row_height)
                        }
                        landing => {
                            if let (Some((_, slot)), Some(WorkingRow::Heading(..))) =
                                (landing, this.working_rows.get(i))
                            {
                                slot.heading(i);
                            }
                            this.render_working_row(i, forms, Some(&row_controls), window, cx)
                        }
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .size_full()
        .track_scroll(&self.working_scroll)
        .on_scroll(crate::tags::chain_uniform_list_wheel(
            self.working_scroll.clone(),
            self.working_scroll_rest.clone(),
        ));
        let travelling = flight.map(|flight| {
            // Its copy is a picture of the row: it tracks no handle, is no
            // Tab stop and takes no click, and assistive technology meets the
            // row only where it lands. While it flew, its Unstage took a
            // double-click's second press and unstaged the file again, and
            // assistive technology found it as a button beside the rows.
            let row = self.render_working_row(flight.position, forms, None, window, cx);
            let picture = native_accessibility::hidden_from_assistive_technology(
                div().id("working-travelling-row").size_full().child(row),
                true,
            );
            crate::motion::TravellingRow::new(flight, picture.into_any_element())
        });
        let refresh = button("refresh-working", "", "refresh", false)
            .debug_selector(|| "refresh-working".into())
            .accessibility_label("Refresh working changes")
            .tooltip(if refreshing && looks_busy {
                "Refresh working changes · Refreshing…"
            } else {
                "Refresh working changes"
            })
            .map(|refresh| {
                let refused = busy || refreshing;
                refusing(
                    refresh,
                    || "refresh-working".into(),
                    refused,
                    refused && looks_busy,
                )
            })
            .on_click(cx.listener(|this, _, window, cx| {
                // Refused at once, whatever it looks like yet.
                if this.operation_busy.is_none() && this.status_task.is_none() {
                    this.refresh_worktree(window, cx)
                }
            }));
        // Where the inspector is too short for these controls whole beside
        // the header, the list's floor and the composer's minimum, the
        // filter, Actions and Refresh share one row and the selection
        // controls move into the Actions menu (`WorkingFit`), so no control
        // is cut.
        let controls = if fit.tight {
            vec![
                div()
                    .debug_selector(|| "working-toolbar".into())
                    .flex_shrink_0()
                    .px_3()
                    .py_1()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .debug_selector(|| "working-filter".into())
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .child(
                                Input::new(&self.working_filter)
                                    .aria_label(FILTER_NAME)
                                    .text_size(crate::appearance::ui_text(12.)),
                            )
                            // Painted after the field, it fits its placeholder.
                            .child(self.fit_filter_placeholder()),
                    )
                    .child(self.render_working_recovery_menu(
                        true,
                        Some(!forms.toolbar_refresh),
                        cx,
                    ))
                    .when(forms.toolbar_refresh, |el| el.child(refresh))
                    .into_any_element(),
            ]
        } else {
            vec![
                // The selection controls fit whole; the scroll only guards a
                // prediction that missed.
                native_accessibility::clips_children(
                    div()
                        .id("working-selection")
                        .debug_selector(|| "working-selection".into())
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(&self.working_selection_scroll.handle)
                        .on_prepaint(self.working_selection_scroll.observe())
                        .on_scroll(self.working_selection_scroll.wheel())
                        .child(self.render_working_selection(forms.compact_selection, cx)),
                )
                .into_any_element(),
                div()
                    .debug_selector(|| "working-header".into())
                    .h(px(header_height))
                    .flex_shrink_0()
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .when(forms.header_icon, |el| {
                        el.child(
                            div()
                                .debug_selector(|| "working-header-icon".into())
                                .child(icon("commit", 17., p.accent)),
                        )
                    })
                    .when(forms.header_label, |el| {
                        el.child(
                            div()
                                .debug_selector(|| "working-header-label".into())
                                .text_size(crate::appearance::ui_text(13.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("Changes"),
                        )
                    })
                    // The count leaves with its label: alone it would repeat
                    // the Changes tab or toggle's count above it. A marked
                    // tab has none, as the Changes tab has none, and neither
                    // has a tab whose status no read has given yet, where a
                    // count said 0 changes while the read ran.
                    .when(forms.header_label && counted, |el| {
                        el.child(
                            div()
                                .debug_selector(|| "working-header-count".into())
                                .px_2()
                                .py_0p5()
                                .rounded(px(5.))
                                .bg(rgb(p.hover))
                                .text_size(crate::appearance::ui_text(11.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(crate::appearance::labels(cx).count))
                                .child(total.to_string()),
                        )
                    })
                    // Actions and Refresh hold the trailing edge; the texts
                    // before them give way, so neither is pushed out.
                    .child(
                        div()
                            .ml_auto()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_2()
                            .when(forms.compact_actions, |el| el.gap_1())
                            .when(refreshing && looks_busy && !forms.compact_actions, |el| {
                                el.child(
                                    div()
                                        .debug_selector(|| "working-refreshing".into())
                                        .text_size(crate::appearance::ui_text(10.))
                                        .text_color(rgb(p.muted))
                                        .child("Refreshing…"),
                                )
                            })
                            .child(self.render_working_recovery_menu(
                                forms.compact_actions,
                                None,
                                cx,
                            ))
                            .child(refresh),
                    )
                    .into_any_element(),
            ]
        };
        // The file list, but for the height the body gives it as it is
        // prepainted (`render_working_body`).
        let listed = total > 0 && !no_match;
        let pane = div()
            .id("working-pane")
            .debug_selector(|| "working-pane".into())
            .role(Role::ListBox)
            .aria_label("Working tree files")
            .tab_stop(true)
            .key_context("GitTurtleList")
            .track_focus(&self.file_focus)
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                this.pointer_moved(event.position, cx)
            }))
            .on_action(
                cx.listener(|this, _: &gpui_kit::component::input::Copy, window, cx| {
                    this.copy_list_item(crate::views::ListCopy::WorkingPaths, window, cx)
                }),
            )
            .on_action(cx.listener(
                move |this, _: &native_accessibility::RowActions, window, cx| {
                    this.open_working_row_menu(window, cx)
                },
            ))
            // Enter on the list chooses the selected row's file, as a click
            // on it does, where the arrow keys only select it; with nothing
            // to activate, the window's Open Selected List Item takes it. On
            // a control inside the list it goes on to that control
            // (`working_control_focused`).
            .on_action(cx.listener(|this, _: &NextPane, window, cx| {
                // One the list refuses chooses nothing, its busy look saying
                // why at once (`refuse_working_press`). With no file drawn,
                // clean or matching no filter, there is nothing to choose or
                // refuse, so no busy look either, as for an arrow
                // (`working_files_drawn`): Enter there during a write once
                // showed the write's look at once.
                if this.working_control_focused(window, cx)
                    || !this.working_files_drawn()
                    || this.refuse_working_press(cx)
                    || !this.activate_working_preview(window, cx)
                {
                    cx.propagate();
                }
            }))
            .border_1()
            .border_color(rgb(p.border))
            // One pixel in from the inspector's divider, which the kit
            // paints over the inspector's first pixel: the list's own
            // left edge and focus ring stay whole beside it, as the
            // commit inspector's list does beside its own edge.
            .ml(px(1.))
            // Its floor, whatever else gives way, so its focus ring
            // surrounds a list that shows a file.
            .relative()
            .flex_1()
            .min_h(px(floor))
            .overflow_hidden()
            .children(held_control)
            .when(listed, |el| el.child(list))
            .children(travelling.filter(|_| listed))
            .children(clean)
            .children(unmatched)
            .children(
                self.file_menu.as_ref().map(|menu| {
                    menu.render("working-row-menu-overlay", Self::dismiss_file_menu, cx)
                }),
            )
            .child({
                let working_scroll_rest = self.working_scroll_rest.clone();
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        working_scroll_rest.set(list_scroll.0.borrow().base_handle.offset().y);
                        pane_controls.record_pane(bounds);
                        list_layout.update(cx, |layout, cx| {
                            if layout.list_size != Some(bounds.size) {
                                // The list's height changes with the body's
                                // and with the composer's share: a confirming
                                // heading is shown again in the height it now
                                // has.
                                if layout.list_size.is_some()
                                    && let Some(heading) = confirming_heading
                                {
                                    reveal_heading(
                                        &list_scroll,
                                        bounds.size.height,
                                        reveal_row,
                                        row_count,
                                        selected_row,
                                        heading,
                                    );
                                } else if layout.list_size.is_some()
                                    && let Some(selected) = selected_row
                                {
                                    list_scroll.scroll_to_item(selected, ScrollStrategy::Nearest);
                                }
                                layout.list_size = Some(bounds.size);
                                cx.notify();
                                window.defer(cx, |window, _| window.refresh());
                            }
                        });
                    },
                )
                .absolute()
                .inset_0()
            });
        #[cfg(test)]
        let pane = pane
            .children(self.working_probe.recorder(|frame| &mut frame.list))
            .children(self.working_probe.ring_recorder(
                self.focus_ring.clone(),
                self.file_focus.clone(),
                layout.read(cx).row_controls.clone(),
            ));
        let inspector_layout = layout.clone();
        #[cfg(test)]
        let probe = self.working_probe.frame(self.working_paths.pending);
        #[cfg(not(test))]
        let probe = false;
        div()
            .size_full()
            .min_h_0()
            .relative()
            .flex()
            .flex_col()
            .bg(rgb(p.panel))
            // The inspector's own height, which no form of its rows changes,
            // chooses the form.
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        inspector_layout.update(cx, |layout, cx| {
                            if layout.inspector != bounds.size.height {
                                layout.inspector = bounds.size.height;
                                cx.notify();
                                window.defer(cx, |window, _| window.refresh());
                            }
                        });
                    },
                )
                .absolute()
                .inset_0(),
            )
            .children(controls)
            .when(probe, |el| {
                el.child(
                    div()
                        .debug_selector(|| "working-probe-line".into())
                        .flex_shrink_0()
                        .h(px(21.)),
                )
            })
            .child(WorkingBody {
                app: cx.entity(),
                // Where the controls share one row, nothing above the body
                // gives way any further: a body shorter than the list's floor
                // and the composer's minimum scrolls them together
                // (`render_working_body`) rather than draw the commit action
                // below the window.
                min: px(floor + if composer && !fit.tight { minimum } else { 0. }),
                parts: Some(WorkingBodyParts {
                    layout,
                    pane,
                    short,
                    forms,
                    fit,
                    gutter,
                    metrics,
                    rows,
                    stops,
                    section,
                    title_length,
                    floor,
                    composer,
                    listed,
                    staged,
                    busy,
                    identity_ready,
                    shown,
                    conflicted,
                    commit_unavailable,
                    commit_disabled,
                    commit_refused,
                }),
            })
            .into_any_element()
    }

    /// The Working inspector's list and composer in a body `size` large, as
    /// the body is prepainted (`WorkingBody`): the composer's share, the
    /// list's whole rows, the description's field and what is left between
    /// them, from the body's height in this frame.
    pub(super) fn render_working_body(
        &self,
        parts: WorkingBodyParts,
        size: Size<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let WorkingBodyParts {
            layout,
            pane,
            short,
            forms,
            fit,
            gutter,
            metrics,
            rows,
            stops,
            section,
            title_length,
            floor,
            composer,
            listed,
            staged,
            busy,
            identity_ready,
            shown,
            conflicted,
            commit_unavailable,
            commit_disabled,
            commit_refused,
        } = parts;
        // What is chosen before layout from the body's size, the short form
        // and the rows' forms, is chosen again where this frame's size
        // changes it. The height alone sizes only what is built here, so a
        // body that grows or shrinks asks for no other frame.
        layout.update(cx, |layout, cx| {
            let changed =
                short_body(layout.height) != short_body(size.height) || layout.width != size.width;
            layout.height = size.height;
            layout.width = size.width;
            if changed {
                cx.notify();
                // Refresh is ignored while the window draws. Defer it so the
                // workspace renders again in the new form.
                window.defer(cx, |window, _| window.refresh());
            }
        });
        let p = palette(cx);
        let available = f32::from(size.height);
        let normal_description = if self.settings.density == appearance::Density::Compact {
            100.
        } else {
            128.
        };
        let description_active = !self.commit_message.read(cx).value().trim().is_empty()
            || self
                .commit_message
                .read(cx)
                .focus_handle(cx)
                .is_focused(window);
        let description_height = if description_active {
            ((available - 440.) * 0.5 + 64.)
                .clamp(64., normal_description)
                .max(f32::from(metrics.description_least()))
        } else {
            f32::from(metrics.description_least()).max(44.)
        };
        let composer_height = commit_composer_height(
            available,
            self.settings.density.file_row_height(),
            (description_height + if short { 180. } else { 244. })
                .max(f32::from(metrics.chrome() + rows) + description_height),
        );
        // The list keeps its floor; a share too short for the composer's
        // least height is made up below.
        let composer_height = composer_height.min(available - floor);
        // Where its rows overflow it, the list is a whole number of rows tall,
        // so no row is cut through its text at the list's edge: the composer
        // takes the remainder, or, without one, it stays below the list. At
        // its floor the list is whole rows already.
        let row = f32::from(window.pixel_snap(px(self.settings.density.file_row_height())));
        let border = f32::from(window.pixel_snap(px(1.))) * 2.;
        // What is left below the list's last whole row where it has `inner`
        // inside its border, or nothing where its rows do not overflow it.
        let leftover = |inner: f32| {
            if listed && inner > floor - border && inner < row * self.working_rows.len() as f32 {
                (inner - ((inner + 0.01) / row).floor() * row).max(0.)
            } else {
                0.
            }
        };
        let remainder = leftover(available - if composer { composer_height } else { 0. } - border);
        let composer_height = composer_height + if composer { remainder } else { 0. };
        // The Description section is drawn whole and never leaves for room.
        // Where the composer's share is too short for one line of its field,
        // the list gives up the rows that line takes, down to its floor, and
        // where even that leaves too little, the list and the composer scroll
        // together as one area (`scrolls`), the field keeping its preference,
        // and Tab and Shift+Tab reveal each of the composer's stops whole
        // (`working_body`).
        let fitted =
            |height: f32| metrics.description_field(px(height), rows, description_height, window);
        let (composer_height, description) = match composer.then(|| fitted(composer_height)) {
            Some(None) => {
                // As `WorkingFit` counts it, so a form that keeps the
                // heading never scrolls.
                let line = f32::from(metrics.least(rows, section));
                let height = line.min(available - floor);
                // What the list's whole rows leave below them, as above.
                let height = height + leftover(available - height - border);
                match fitted(height) {
                    Some(field) => (height, Some(field)),
                    None => (composer_height, None),
                }
            }
            fitted => (composer_height, fitted.flatten()),
        };
        let scrolls = composer && description.is_none();
        let list_controls = layout.read(cx).row_controls.clone();
        let description = if scrolls {
            Some(description_height)
        } else {
            description
        };
        // Its rows keep their rhythm down to the commit action, a scaled 4 px
        // in a short composer and 0.5 rem in a taller one, rather than the
        // height the composer's share leaves over gathering between the last
        // field and the action. A taller composer with its Description
        // section keeps its share and its description's field grows to take
        // what its rows leave: the field is the composer's one row that reads
        // better taller, and the action stays at the composer's foot. A short
        // composer is drawn no taller than its rows: what it does not use goes
        // back to the list in whole rows, and what is left, less than a row,
        // lies between the list's last row and the composer.
        let content = f32::from(metrics.content(rows, section, description));
        let (drawn, description) = match description {
            // Laid out at its rows' own height in the scrolling body.
            _ if scrolls => (content, description),
            Some(field) if composer && !short && description_active => (
                composer_height,
                Some(field + (composer_height - content).max(0.)),
            ),
            _ if composer => (composer_height.min(content), description),
            _ => (composer_height, description),
        };
        let below = if scrolls {
            0.
        } else if !composer {
            remainder
        } else if drawn < composer_height {
            leftover(available - drawn - border)
        } else {
            0.
        };
        // The scrolling body reveals the stop focus moves onto, whole, in
        // the frame that first draws the focus. Not scrolling, it starts at
        // its top the next time it does, revealing the control focus rests
        // on then, as when the window shrinks under the title.
        let reveal = &self.working_body;
        let title_focus = self.commit_title.read(cx).focus_handle(cx);
        let description_focus = self.commit_message.read(cx).focus_handle(cx);
        let commit_focus = reveal.focus("commit-staged", cx);
        let identity_focus = reveal.focus("configure-identity", cx);
        let retry_focus = reveal.focus("retry-commit-draft", cx);
        if scrolls {
            // A composer stop holding focus stays whole as the content
            // around it moves: the list's floor giving up a row as a file is
            // staged, the rows changing in number, or the composer's own
            // rows, as the draft-save note and its Retry come or the long
            // title's note grows. Its stops lie below the list and below
            // the composer's rows above each, which a change moves them by,
            // known before layout: moved by the floor alone, Commit was
            // drawn below the body's foot for a frame as the note and Retry
            // came above it.
            let rows = self.working_rows.len();
            let top = floor + f32::from(metrics.above_fields());
            let field = description.unwrap_or_default();
            let at = [
                top,
                top + f32::from(stops.description),
                top + f32::from(stops.retry) + field,
                top + f32::from(stops.identity) + field,
                floor + content,
            ];
            let stop_focus = [
                &title_focus,
                &description_focus,
                &retry_focus,
                &identity_focus,
                &commit_focus,
            ];
            let focused = reveal
                .holds_focus(window, cx)
                .then(|| {
                    stop_focus
                        .iter()
                        .position(|focus| focus.contains_focused(window, cx))
                })
                .flatten();
            // Each stop's foot, among the same positions: the title's rows
            // and any long-title note end where the Description section
            // begins, the section where the draft-save note and Retry begin,
            // and those where Set your commit identity begins; that and Commit
            // keep their height. Moved by its top alone, the title's stop
            // was drawn past the body's foot for the frame its long-title
            // note came in below its field.
            const FEET: [usize; 5] = [1, 2, 3, 3, 4];
            let moved = layout.update(cx, |layout, _| {
                let last = layout.scrolled_stops.replace(at);
                focused
                    .zip(last)
                    .map_or_else(Default::default, |(index, last)| {
                        crate::focus_reveal::Moved {
                            top: px(at[index] - last[index]),
                            foot: px(at[FEET[index]] - last[FEET[index]]),
                        }
                    })
            });
            let key = {
                use std::hash::{Hash as _, Hasher as _};
                let mut key = std::collections::hash_map::DefaultHasher::new();
                (floor.to_bits(), rows, content.to_bits()).hash(&mut key);
                key.finish()
            };
            reveal.content(key, moved);
            reveal.reveal(window, cx);
        } else {
            layout.update(cx, |layout, _| layout.scrolled_stops = None);
            reveal.reveal_next_focus();
            if reveal.scroll().offset() != Point::default() {
                reveal.scroll().set_offset(Point::default());
            }
        }
        let (gap, padding) = (metrics.gap, metrics.padding);
        let branch = self.composer_branch();
        let counted = self.composer_counted();
        let summary_length = title_length;
        #[cfg(test)]
        let (composer_probe, rows_probe) = (
            self.working_probe.recorder(|frame| &mut frame.composer),
            self.working_probe.recorder(|frame| &mut frame.rows),
        );
        #[cfg(not(test))]
        let (composer_probe, rows_probe) = (None::<Empty>, None::<Empty>);
        let pane = pane
            .when(below > 0., |el| {
                el.max_h(px(available - if composer { drawn } else { 0. } - below))
            })
            // Scrolling with the composer, the list keeps its floor: whole rows
            // through its first file, its own scroll keeping the selected file
            // in them, and a fade at each edge its rows continue past, since
            // the body's track beside it is the only scrollbar there.
            .when(scrolls, |el| {
                el.flex_none().h(px(floor)).child(floor_fades(
                    self.working_scroll.clone(),
                    layout.read(cx).row_controls.clone(),
                ))
            });
        // Scrolling, the body shows the app's scroll cue: its track in the
        // gutter at its right while what it holds overflows, otherwise the
        // fades, which stop short of the focused stop's ring
        // (`tags::ScrollCue::revealing`). It draws once more where this
        // frame's layout keeps the gutter otherwise than the frame assumed,
        // in either form, so a body that has stopped scrolling gives the
        // gutter back in the next frame.
        // Its track lies over the rows, under the list's ring, so it takes no
        // fill (`ScrollCue::over_rows`).
        let cue = crate::tags::ScrollCue::revealing(reveal, Pixels::ZERO).over_rows();
        let observe = reveal.observe();
        let body = div()
            .on_children_prepainted(cue.observe(move |bounds, window, cx| {
                if scrolls {
                    observe(bounds, window, cx)
                }
            }))
            .id("working-body")
            .debug_selector(|| "working-body".into())
            .w(size.width)
            .h(size.height)
            .flex()
            .flex_col()
            // Tracked in both forms, so where the list and the composer fit,
            // its reach is nothing: tracked only while it scrolled, it kept
            // the last scrolling frame's.
            .track_scroll(reveal.scroll())
            .when(scrolls, |el| el.overflow_y_scroll())
            .map(|el| {
                let pane = native_accessibility::clips_children(pane);
                if scrolls {
                    // Focus moving into the list, onto it or a row's control,
                    // shows the list whole. It reaches into the gutter the
                    // cue keeps at the body's right (`ScrollCue::list`), as
                    // the composer does, so the track lies over its rows'
                    // trailing inset, inside its edge.
                    el.child(
                        div()
                            .flex_none()
                            .flex()
                            .flex_col()
                            .when(gutter > Pixels::ZERO, |el| el.mr(-gutter))
                            .on_children_prepainted(reveal.control(self.file_focus.clone(), gap))
                            .child(pane),
                    )
                } else {
                    el.child(pane)
                }
            })
            .when(composer, |el| {
                el.child(
                    div()
                        .debug_selector(|| "commit-composer".into())
                        .relative()
                        .flex_shrink_0()
                        .min_h_0()
                        .when(!scrolls, |el| el.h(px(drawn)))
                        // Its surface spans the body beneath the cue's track,
                        // and its rows end the gutter less their inset short
                        // of it (`WorkingForms::trailing`).
                        .when(scrolls && gutter > Pixels::ZERO, |el| el.mr(-gutter))
                        .pr(forms.trailing)
                        .flex()
                        .flex_col()
                        // It ends at the body's foot, above the status bar: what
                        // the list's whole rows leave, less than a row, lies
                        // between the list's last row and the composer rather
                        // than below the commit action.
                        .mt_auto()
                        .bg(rgb(p.subtle))
                        .border_t_1()
                        .border_color(rgb(p.border))
                        .children(composer_probe)
                        // The heading leads the composer above its fields, as the
                        // commit action ends it below them; where the body is short
                        // the file list gives up the room for both, down to its
                        // floor, and before the list and the composer would scroll
                        // together the heading leaves (`WorkingFit`), so it never
                        // scrolls with them.
                        .when(fit.heading, |el| {
                            el.child(
                                div()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .px_3()
                                    .pt_3()
                                    .when(short, |el| el.pt_2())
                                    .when(forms.heading_icon, |el| {
                                        el.child(
                                            div()
                                                .debug_selector(|| "commit-composer-icon".into())
                                                .child(icon("commit", 16., p.accent)),
                                        )
                                    })
                                    // Truncating, it keeps "Commit to" and cuts the branch.
                                    .child(
                                        div()
                                            .id("commit-composer-heading")
                                            .debug_selector(|| "commit-composer-heading".into())
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(crate::appearance::ui_text(13.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .tooltip({
                                                // Without its badge the heading names the count,
                                                // which a marked tab has none of, nor one
                                                // whose status is not read yet.
                                                let heading = branch.heading();
                                                let tooltip = if forms.heading_badge || !counted {
                                                    heading
                                                } else {
                                                    format!("{heading} · {staged} staged")
                                                };
                                                #[cfg(test)]
                                                crate::views::note_control_tooltip(
                                                    &"commit-composer-heading".into(),
                                                    &tooltip,
                                                );
                                                move |window, cx| {
                                                    Tooltip::new(tooltip.clone()).build(window, cx)
                                                }
                                            })
                                            .child(if short {
                                                branch.heading()
                                            } else {
                                                "Create a commit".into()
                                            }),
                                    )
                                    .when(forms.heading_badge, |el| {
                                        el.child(
                                            div()
                                                .debug_selector(|| "commit-staged-count".into())
                                                .flex_shrink_0()
                                                .px_1p5()
                                                .py_0p5()
                                                .rounded(px(4.))
                                                .bg(rgb(if staged > 0 {
                                                    p.added_background
                                                } else {
                                                    p.hover
                                                }))
                                                .text_size(crate::appearance::ui_text(10.))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(rgb(if staged > 0 {
                                                    crate::appearance::labels(cx).added
                                                } else {
                                                    crate::appearance::labels(cx).count
                                                }))
                                                .child(format!("{staged} staged")),
                                        )
                                    }),
                            )
                        })
                        .child(composer_fields(
                            scrolls,
                            div()
                                .id("commit-composer-fields")
                                .debug_selector(|| "commit-composer-fields".into())
                                // In the scrolling body they scroll with it, at
                                // their own height.
                                .when(!scrolls, |el| el.flex_1().min_h_0().overflow_y_scroll())
                                // The gap that followed the heading leads the fields;
                                // without the heading, the composer's own padding does.
                                // The fields end a gap above the commit action, as they
                                // keep it between themselves (`ComposerMetrics::gap`).
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_2()
                                        .px_3()
                                        .pt_2()
                                        .pb_2()
                                        .when(short, |el| {
                                            el.gap(crate::appearance::ui_size(4.))
                                                .pt(crate::appearance::ui_size(4.))
                                                .pb(crate::appearance::ui_size(4.))
                                        })
                                        .when(!fit.heading, |el| {
                                            if short { el.pt_2() } else { el.pt_3() }
                                        })
                                        .when(!short, |el| {
                                            el.child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .min_w_0()
                                                    .text_size(crate::appearance::ui_text(11.))
                                                    .text_color(rgb(p.muted))
                                                    .child(icon("branch", 13., p.muted))
                                                    // In the picker's word.
                                                    .child({
                                                        let line = branch.line();
                                                        div()
                                                            .debug_selector(move || {
                                                                format!("commit-composer-branch/{line}")
                                                            })
                                                            .flex_1()
                                                            .min_w_0()
                                                            .truncate()
                                                            .child(line.to_owned())
                                                    })
                                                    .when(
                                                        self.profile
                                                            .as_ref()
                                                            .is_some_and(|profile| profile.signing),
                                                        |row| {
                                                            row.child(
                                                                div()
                                                                    .id("commit-signing-badge")
                                                                    .debug_selector(|| {
                                                                        "commit-signing-badge"
                                                                            .into()
                                                                    })
                                                                    .flex_shrink_0()
                                                                    .text_size(
                                                                        crate::appearance::ui_text(
                                                                            10.,
                                                                        ),
                                                                    )
                                                                    .font_weight(FontWeight::MEDIUM)
                                                                    .text_color(rgb(p.small_label(
                                                                        p.accent,
                                                                        &[p.panel],
                                                                    )))
                                                                    .tooltip(|window, cx| {
                                                                        Tooltip::new(
                                                                            "Commit signing is enabled in Git config",
                                                                        )
                                                                        .build(window, cx)
                                                                    })
                                                                    .child("Signed"),
                                                            )
                                                        },
                                                    ),
                                            )
                                        })
                                        // The title's label, field and any note,
                                        // revealed together when focus moves onto
                                        // the field in the scrolling body.
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap_2()
                                                .when(short, |el| {
                                                    el.gap(crate::appearance::ui_size(4.))
                                                })
                                                .when(scrolls, |el| {
                                                    el.on_children_prepainted(
                                                        reveal.control(title_focus.clone(), gap),
                                                    )
                                                })
                                                .child(
                                                    div()
                                                        .debug_selector(|| {
                                                            "commit-title-label".into()
                                                        })
                                                        .flex()
                                                        .items_center()
                                                        .gap_2()
                                                        .text_size(crate::appearance::ui_text(11.))
                                                        .child(
                                                            div()
                                                                .debug_selector(|| {
                                                                    "commit-title-name".into()
                                                                })
                                                                .flex_1()
                                                                .font_weight(FontWeight::MEDIUM)
                                                                .child("Title"),
                                                        )
                                                        .child({
                                                            let counter = div()
                                                                .id("commit-title-counter")
                                                                .debug_selector(|| {
                                                                    "commit-title-counter".into()
                                                                })
                                                                .text_color(rgb(
                                                                    if summary_length > 72 {
                                                                        p.warning
                                                                    } else {
                                                                        p.muted
                                                                    },
                                                                ));
                                                            let whole = SharedString::from(
                                                                title_counter(summary_length),
                                                            );
                                                            if forms.counter_word {
                                                                counter
                                                                    .child(whole)
                                                                    .into_any_element()
                                                            } else {
                                                                // Without "suggested" the counter is read by its whole text.
                                                                crate::views::note_compact_label(
                                                                    "commit-title-counter",
                                                                    &whole,
                                                                );
                                                                native_accessibility::static_text(
                                                                    counter,
                                                                    whole.clone(),
                                                                )
                                                                .tooltip(move |window, cx| {
                                                                    Tooltip::new(whole.clone())
                                                                        .build(window, cx)
                                                                })
                                                                .child(format!(
                                                                    "{summary_length}/72"
                                                                ))
                                                                .into_any_element()
                                                            }
                                                        }),
                                                )
                                                .child(
                                                    div()
                                                        .debug_selector(|| "commit-title".into())
                                                        .child(
                                                            Input::new(&self.commit_title)
                                                                .readonly(busy)
                                                                .aria_label("Commit title")
                                                                .text_size(
                                                                    crate::appearance::ui_text(12.),
                                                                ),
                                                        ),
                                                )
                                                .when(summary_length > 72, |el| {
                                                    el.child(
                                                        div()
                                                            .text_size(crate::appearance::ui_text(
                                                                10.,
                                                            ))
                                                            .text_color(rgb(p.muted))
                                                            .child(LONG_TITLE_NOTE),
                                                    )
                                                }),
                                        )
                                        // Its label, field and hint, always whole
                                        // (`ComposerMetrics::description_field`) and
                                        // revealed together when focus moves onto the
                                        // field in the scrolling body. With nothing
                                        // staged, the hint says why Commit, out of the
                                        // Tab order, is unavailable.
                                        .when_some(description, |el, field| {
                                            el.child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .gap_2()
                                                    .when(short, |el| {
                                                        el.gap(crate::appearance::ui_size(4.))
                                                    })
                                                    .when(scrolls, |el| {
                                                        el.on_children_prepainted(reveal.control(
                                                            description_focus.clone(),
                                                            gap,
                                                        ))
                                                    })
                                                    .child(
                                                        div()
                                                            .debug_selector(|| {
                                                                "commit-description-label".into()
                                                            })
                                                            .flex()
                                                            .items_center()
                                                            .gap_1()
                                                            .text_size(crate::appearance::ui_text(
                                                                11.,
                                                            ))
                                                            .child(
                                                                div()
                                                                    .debug_selector(|| {
                                                                        "commit-description-name"
                                                                            .into()
                                                                    })
                                                                    .font_weight(FontWeight::MEDIUM)
                                                                    .child("Description"),
                                                            )
                                                            .when(forms.description_note, |el| {
                                                                el.child(
                                                            div()
                                                                .debug_selector(|| {
                                                                    "commit-description-optional"
                                                                        .into()
                                                                })
                                                                .text_color(rgb(p.muted))
                                                                .child("· optional"),
                                                        )
                                                            }),
                                                    )
                                                    // Tab and Shift-Tab move focus on and back, as on every
                                                    // other stop, rather than indenting.
                                                    .child(
                                                        shortcuts::tab_leaves(
                                                            Textarea::new(&self.commit_message)
                                                                .readonly(busy)
                                                                .aria_label(
                                                                    "Commit description, optional",
                                                                )
                                                                .aria_description(
                                                                    self.description_hint(),
                                                                )
                                                                .h(px(field))
                                                                .text_size(
                                                                    crate::appearance::ui_text(12.),
                                                                ),
                                                        )
                                                        .debug_selector(|| {
                                                            "commit-description".into()
                                                        }),
                                                    )
                                                    // The field's accessible description reads this
                                                    // with the field, so its own line stays out of the
                                                    // tree: walking past it does not read it again.
                                                    .child(native_accessibility::hidden_from_assistive_technology(
                                                        div()
                                                            .id("commit-description-hint")
                                                            .debug_selector(|| {
                                                                "commit-description-hint".into()
                                                            })
                                                            .flex()
                                                            .items_center()
                                                            .gap_2()
                                                            .text_size(crate::appearance::ui_text(
                                                                10.,
                                                            ))
                                                            .text_color(rgb(p.muted))
                                                            // Shrinking below its one line, it wraps as `description_section`
                                                            // predicts rather than running past the column at 18 pt.
                                                            .child(div().flex_1().min_w_0().child(
                                                                self.description_hint(),
                                                            )),
                                                        true,
                                                    )),
                                            )
                                        })
                                        .when_some(self.draft_save_error.as_ref(), |el, error| {
                                            el.child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .gap_1()
                                                    .text_size(crate::appearance::ui_text(10.))
                                                    .text_color(rgb(p.warning))
                                                    .child(DRAFT_SAVE_NOTE)
                                                    .when(scrolls, |el| {
                                                        el.on_children_prepainted(
                                                            reveal
                                                                .control(retry_focus.clone(), gap),
                                                        )
                                                    })
                                                    .child(
                                                        button(
                                                            "retry-commit-draft",
                                                            "Retry saving draft",
                                                            "refresh",
                                                            false,
                                                        )
                                                        .track_focus(&retry_focus)
                                                        .tooltip(error.clone())
                                                        .on_click(cx.listener(
                                                            |this, _, window, cx| {
                                                                this.persist_commit_draft(
                                                                    window, cx,
                                                                )
                                                            },
                                                        )),
                                                    ),
                                            )
                                        })
                                        .when(!identity_ready && shown, |el| {
                                            el.child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .when(scrolls, |el| {
                                                        el.on_children_prepainted(
                                                            reveal.control(
                                                                identity_focus.clone(),
                                                                gap,
                                                            ),
                                                        )
                                                    })
                                                    .child(
                                                        button(
                                                            "configure-identity",
                                                            "Set your commit identity",
                                                            "",
                                                            false,
                                                        )
                                                        .track_focus(&identity_focus)
                                                        .on_click(cx.listener(
                                                            |this, _, window, cx| {
                                                                this.show_settings(window, cx)
                                                            },
                                                        )),
                                                    ),
                                            )
                                        })
                                        .when(conflicted, |el| {
                                            el.child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_2()
                                                    .text_size(crate::appearance::ui_text(11.))
                                                    .text_color(rgb(p.warning))
                                                    .child(icon("file-conflict", 15., p.warning))
                                                    // Shrinking below its one line, it wraps as `composer_rows`
                                                    // predicts rather than running past the column.
                                                    .child(
                                                        div()
                                                            .debug_selector(|| {
                                                                "commit-conflict-note".into()
                                                            })
                                                            .flex_1()
                                                            .min_w_0()
                                                            .child(CONFLICT_NOTE),
                                                    ),
                                            )
                                        }),
                                ),
                        ))
                        .child(
                            div()
                                .flex_shrink_0()
                                .px_3()
                                .pb_3()
                                .when(short, |el| el.pb_2())
                                .children(rows_probe)
                                // Enabled, it is the composer's last stop, revealed
                                // down to the composer's foot in the scrolling body.
                                .when(scrolls, |el| {
                                    el.on_children_prepainted(
                                        reveal.control(commit_focus.clone(), padding),
                                    )
                                })
                                .child({
                                    use crate::native_accessibility::DrawnButton as _;
                                    // Disabled, it rests on the composer's own `subtle` and
                                    // keeps its shape with the toolkit's disabled edge; it is
                                    // as wide as the composer.
                                    let commit = Button::new("commit-staged")
                                        .track_focus(&commit_focus)
                                        .debug_selector(|| "commit-staged".into())
                                        .primary()
                                        .w_full()
                                        .h(crate::appearance::ui_size(36.))
                                        .when(forms.commit_icon, |commit| {
                                            crate::views::note_control_icon(
                                                &"commit-staged".into(),
                                                "icons/commit.svg",
                                            );
                                            commit.icon(
                                                Icon::default()
                                                    .path("icons/commit.svg")
                                                    .size(px(16.)),
                                            )
                                        });
                                    let label = self.commit_action_label(cx);
                                    let detail = branch.detail();
                                    // While only the rows being prepared refuse it,
                                    // its name and tooltip say why once it dims
                                    // (`rows_wait`); a label that says why it
                                    // cannot commit is its own reason.
                                    let (named, tooltip) = self.rows_wait(
                                        "commit-staged",
                                        !shown || commit_unavailable,
                                        &label,
                                        // Said once where they say the same, as
                                        // while the status is not read yet.
                                        Some(if forms.compact_commit && detail != label {
                                            format!("{label} · {detail}")
                                        } else {
                                            detail
                                        }),
                                    );
                                    // Where its label does not fit, it reads "Commit" and
                                    // keeps the label as its name and leading its tooltip.
                                    if forms.compact_commit {
                                        crate::views::compact_control_label(
                                            commit,
                                            "commit-staged",
                                            label,
                                        )
                                        .label("Commit")
                                    } else {
                                        commit.label(label)
                                    }
                                    .when_some(tooltip, |commit, tooltip| {
                                        waiting_tooltip(commit, "commit-staged", tooltip)
                                    })
                                    .when_some(named, |commit, named| {
                                        commit.accessibility_label(named)
                                    })
                                    .map(|commit| {
                                        refusing(
                                            commit,
                                            || "commit-staged".into(),
                                            commit_refused,
                                            commit_disabled,
                                        )
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        // Refused at once, whatever it looks like
                                        // yet, its look showing why at once
                                        // (`refuse_busy_press`).
                                        if this.refuse_busy_press(cx) {
                                            return;
                                        }
                                        let message = this.current_commit_draft(cx).message();
                                        this.write(
                                            WriteCommand::Commit { message },
                                            "Creating commit…",
                                            window,
                                            cx,
                                        );
                                    }))
                                    .node_recorded()
                                }),
                        )
                        // Painted after both fields, it fits their placeholders.
                        .child(placeholder_fit(
                            self.commit_title.clone(),
                            &TITLE_FIT,
                            &[
                                TITLE_PLACEHOLDER,
                                TITLE_SHORT_PLACEHOLDER,
                                TITLE_SHORTEST_PLACEHOLDER,
                            ],
                            12.,
                        ))
                        .child(placeholder_fit(
                            self.commit_message.clone(),
                            &DESCRIPTION_FIT,
                            &[DESCRIPTION_PLACEHOLDER],
                            12.,
                        )),
                )
            });
        // Scrolling, it reports to assistive technology only what it shows
        // (`ScrollCue::list`). Not scrolling, its rows keep the trailing room
        // of a gutter the frame assumed (`WorkingForms::trailing`), so they
        // are laid out at the width they were fitted to, and the body gives
        // that room back in the next frame.
        let edge = list_edge(
            list_controls,
            self.focus_ring.clone(),
            self.file_focus.clone(),
            reveal.scroll().clone(),
        );
        if scrolls {
            cue.list(body, "working-body-scrollbar")
                .child(edge)
                .into_any_element()
        } else {
            body.child(edge).into_any_element()
        }
    }

    /// Whether the row drawn for the file at `index` in `area` tells
    /// assistive technology it is the item focused in the list
    /// (`aria_active_descendant`): the cursor's row, and never a `picture` of
    /// it (`motion::TravellingRow`). The list draws a slot where a flying row
    /// lands, so the copy of the cursor's row would be the only claimant:
    /// GPUI reports that claim as the tree's focus, and adapters read focus
    /// before they check that a node is hidden, so assistive technology
    /// would be given the row at takeoff and again at landing. The row is
    /// met only where it lands.
    pub(crate) fn working_row_claims_focus(
        &self,
        index: usize,
        area: ChangeArea,
        picture: bool,
    ) -> bool {
        !picture && self.shown_working_cursor() == Some((index, area))
    }

    pub(super) fn render_working_row(
        &self,
        position: usize,
        forms: WorkingForms,
        controls: Option<&RowControls>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let busy = self.operation_busy.is_some();
        // A write in flight, or the rows the reads after it are preparing,
        // leave these controls inert at once (`write_from`,
        // `depart_working_row`) and dimmed once the spell looks busy.
        let looks_busy = self.busy_shown();
        // Without the list's `controls` the row is drawn as a picture of
        // itself, the travelling copy of a row in flight
        // (`motion::TravellingRow`): no Tab stop, no click, hover, tooltip or
        // menu, and no `working-stage-…` selector, so a click on it reaches
        // the row the list draws beneath, whose control takes a pointer's
        // press only once the pointer has moved (`passes_over_press`). Its
        // control's click once unstaged the file a double-click's first
        // press had just staged.
        let picture = controls.is_none();
        // What the rows moved under a pointer that has not moved since it
        // pressed a row's Stage or Unstage or a heading's Stage all or
        // Unstage all shows no hover and no tooltip until it moves
        // (`motion::StillPointer`), nor does a picture. A control it does
        // not light takes no pointer's press either, which asks the same
        // question (`passes_over_press`).
        let still = picture || self.still_over_moved_rows();
        // A control takes the shared look without its hover fill, and no
        // tooltip at all, not even its confirmation's word: gamma's Stage,
        // confirmed in Staged as its flight began under the pointer, said
        // "Staged" there.
        let feedback = move |mark: copy_feedback::Mark,
                             action: copy_feedback::Action,
                             label: &'static str,
                             tooltip: String,
                             cx: &App| {
            if still {
                copy_feedback::still_feedback_button(mark, action, label, cx).with_variant(
                    if picture {
                        picture_control_variant(p, cx)
                    } else {
                        appearance::still_control_button_variant()
                    },
                )
            } else {
                copy_feedback::feedback_button(mark, action, label, tooltip, cx)
            }
        };
        // The shown rows index the shown status, an earlier one while a
        // newer status's rows are prepared.
        match self.working_rows[position] {
            WorkingRow::Directory(index, _) => {
                let parent = self
                    .shown_working_status()
                    .and_then(|s| s.entries.get(index))
                    .and_then(|entry| entry.path.parent())
                    .filter(|path| !path.as_os_str().is_empty())
                    .map_or("Repository root".into(), |path| path.display().to_string());
                div()
                    .h(px(self.settings.density.file_row_height()))
                    .pl_3()
                    .pr(forms.row_end(window))
                    .flex()
                    .items_center()
                    .text_size(crate::appearance::ui_text(11.))
                    .text_color(rgb(p.muted))
                    .child(parent)
                    .into_any_element()
            }
            WorkingRow::Heading(area, count) => {
                use crate::native_accessibility::DrawnButton as _;
                let staged = area == ChangeArea::Staged;
                let name = if staged { "Staged" } else { "Unstaged" };
                let selector = heading_control(area);
                let (action, detail) = if staged {
                    (
                        "Unstage all",
                        "Remove all staged changes from the next commit",
                    )
                } else {
                    ("Stage all", "Include all local changes in the next commit")
                };
                // Where its label does not fit, the action keeps its icon,
                // with its name and a tooltip that leads with it. Either way
                // it reads Staged or Unstaged where it was touched once Git
                // reports success, in its label's place or in its tooltip.
                let (mark, confirmation) = (
                    confirmations::all(&self.path, area),
                    if staged {
                        confirmations::UNSTAGE_ALL
                    } else {
                        confirmations::STAGE_ALL
                    },
                );
                let origin = mark.clone();
                let confirming = copy_feedback::confirmed(&mark, cx);
                let empty = self.working_heading_empty(count, cx);
                let refused = busy || self.working_paths.pending || empty;
                let unavailable = self.working_heading_unavailable(count, cx);
                // While only the rows being prepared refuse it, its name
                // and tooltip say why once it dims (`rows_wait`).
                let (named, tooltip) = self.rows_wait(
                    selector,
                    empty,
                    action,
                    Some(if forms.section_action_label {
                        detail.into()
                    } else {
                        format!("{action} · {detail}")
                    }),
                );
                let tooltip = tooltip.unwrap_or_default();
                let control = if forms.section_action_label {
                    feedback(mark, confirmation, action, tooltip, cx)
                } else {
                    crate::views::compact_control_name(
                        feedback(mark, confirmation, "", tooltip, cx),
                        selector,
                        action,
                    )
                }
                .when_some(named, |control, named| control.accessibility_label(named));
                let focus = controls.map(|controls| {
                    controls.focus(selector.into(), || RowControl::Heading(area), position, cx)
                });
                // Out of GPUI's order: Tab reaches it by the list's stops
                // (`tab_working_row_stops`), even where the rows hide it.
                let control = control
                    .when_some(focus.as_ref(), |control, focus| control.track_focus(focus))
                    .tab_stop(false);
                let part = move |part: &'static str| -> String {
                    format!(
                        "{}-heading-{part}",
                        if staged { "staged" } else { "unstaged" }
                    )
                };
                div()
                    .debug_selector(move || format!("working-row-{position}"))
                    .w_full()
                    .h(px(self.settings.density.file_row_height()))
                    .pl_3()
                    .pr(forms.row_end(window))
                    .flex()
                    .items_center()
                    .gap_2()
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .bg(rgb(p.subtle))
                    .when(forms.section_icon, |el| {
                        el.child(div().debug_selector(move || part("icon")).child(icon(
                            if staged { "check" } else { "code" },
                            15.,
                            if staged { p.added } else { p.modified },
                        )))
                    })
                    .when(forms.section_label, |el| {
                        el.child(
                            div()
                                .debug_selector(move || part("label"))
                                .text_size(crate::appearance::ui_text(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(name),
                        )
                    })
                    .child(
                        div()
                            .id(if staged {
                                "staged-heading-count"
                            } else {
                                "unstaged-heading-count"
                            })
                            .debug_selector(move || part("count"))
                            .text_size(crate::appearance::ui_text(11.))
                            .text_color(rgb(p.muted))
                            // Without its name the count says what it counts.
                            .when(!forms.section_label, |el| {
                                el.tooltip(move |window, cx| {
                                    Tooltip::new(format!("{name} · {count}")).build(window, cx)
                                })
                            })
                            .child(count.to_string()),
                    )
                    .child(
                        RowControls::control(
                            controls,
                            refusing(control, move || selector.into(), refused, unavailable)
                                .debug_selector(move || selector.into())
                                // The write it confirms leaves it unavailable, its
                                // group emptied or the reads after it pending, and
                                // the disabled colour, 3.19:1 on Midnight's heading,
                                // read the outcome as unavailable. While it confirms
                                // it stays inert in its resting label colour, which
                                // the kit replays over the disabled one; it takes
                                // the disabled look when the confirmation ends.
                                .when(unavailable && confirming, |control| {
                                    control.text_color(rgb(p.control_label()))
                                })
                                .pressed_through(
                                    !(refused || unavailable),
                                    cx.listener(move |this, event: &ClickEvent, window, cx| {
                                        // A pointer's press on the heading a
                                        // write's rows moved under it while it
                                        // has not moved does nothing, as on a
                                        // row's control and whatever the
                                        // click's count: it wrote every
                                        // remaining file, which nobody aimed at
                                        // (`passes_over_press`).
                                        if this.passes_over_press(event, cx) {
                                            return;
                                        }
                                        // Refused at once while a write runs or the
                                        // rows it counts are prepared, whatever it
                                        // looks like yet, its look showing why at
                                        // once (`refuse_busy_press`).
                                        if this.refuse_busy_press(cx) {
                                            return;
                                        }
                                        // The rows this write lands put a
                                        // file's control under the pointer,
                                        // where a double-click's second press
                                        // unstaged that file.
                                        this.hold_still_pointer(position, window);
                                        this.write_from(
                                            if staged {
                                                WriteCommand::UnstageAll
                                            } else {
                                                WriteCommand::StageAll
                                            },
                                            if staged {
                                                "Unstaging files…"
                                            } else {
                                                "Staging files…"
                                            },
                                            Some(origin.clone().into()),
                                            window,
                                            cx,
                                        )
                                    }),
                                )
                                .node_recorded(),
                            focus.as_ref(),
                            window,
                        )
                        // Its wrapper, which records the ring the floor's
                        // fades stop short of, stands at the row's end.
                        .ml_auto(),
                    )
                    .into_any_element()
            }
            WorkingRow::File(index, area) => {
                use crate::native_accessibility::DrawnButton as _;
                let Some(entry) = self
                    .shown_working_status()
                    .and_then(|status| status.entries.get(index))
                else {
                    return div().into_any_element();
                };
                let paths = entry.paths();
                let row_path = entry.path.clone();
                let ignore_entry = std::rc::Rc::new(entry.clone());
                let menu_entry = ignore_entry.clone();
                let ignore_owner = cx.entity().downgrade();
                let ignore_repository = self.path.clone();
                let name = entry
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                let parent = entry
                    .path
                    .parent()
                    .map(|p| p.to_string_lossy().into_owned())
                    .filter(|p| !p.is_empty())
                    .unwrap_or("Repository root".into());
                let active = self.working_is_selected(index, area);
                let staged = area == ChangeArea::Staged;
                let path_detail = entry.original_path.as_ref().map_or_else(
                    || entry.path.display().to_string(),
                    |original| format!("{} → {}", original.display(), entry.path.display()),
                );
                let stage_label = format!(
                    "{} {}",
                    if staged { "Unstage" } else { "Stage" },
                    entry.path.display()
                );
                let change = if staged { entry.staged } else { entry.unstaged };
                let (symbol, status_label, color, background) = if entry.conflicted {
                    ("file-conflict", "Conflict", p.warning, p.hover)
                } else if entry.is_untracked_directory() {
                    ("folder", "Folder", p.added, p.added_background)
                } else if entry.untracked || change == Some(ChangeStatus::Added) {
                    ("file-added", "New", p.added, p.added_background)
                } else {
                    match change.unwrap_or(ChangeStatus::Modified) {
                        ChangeStatus::Added => ("file-added", "New", p.added, p.added_background),
                        ChangeStatus::Modified => {
                            ("file-modified", "Modified", p.modified, p.hover)
                        }
                        ChangeStatus::Deleted => {
                            ("file-deleted", "Deleted", p.removed, p.removed_background)
                        }
                        ChangeStatus::Renamed => ("file-renamed", "Renamed", p.renamed, p.hover),
                        ChangeStatus::TypeChanged => ("file-type", "Type", p.warning, p.hover),
                    }
                };
                // Without its status word the row's tooltip names the status.
                let path_detail = if forms.file_status {
                    path_detail
                } else {
                    format!("{path_detail} · {status_label}")
                };
                // Its Stage or Unstage, where it draws one, tracks the
                // handle the list keeps for it, whose ring the floor's fades
                // stop short of while it holds focus.
                let row_id = self.working_row_key(index, area);
                let stage_focus = controls.filter(|_| forms.file_action).map(|controls| {
                    controls.focus(
                        row_id.clone(),
                        || RowControl::File(entry.path.clone(), area),
                        position,
                        cx,
                    )
                });
                let row = div()
                    .id(row_id)
                    .role(Role::ListBoxOption)
                    .aria_label(format!(
                        "{} · {} · {}",
                        entry.path.display(),
                        status_label,
                        if staged { "Staged" } else { "Unstaged" }
                    ))
                    .debug_selector(move || format!("working-row-{position}"))
                    .aria_selected(active)
                    .when(self.working_row_claims_focus(index, area, picture), |row| {
                        row.aria_active_descendant()
                    })
                    .h(px(self.settings.density.file_row_height()))
                    .w_full()
                    // Its tile or glyph in the list's column, where the headings'
                    // icons and the header's stand: the rows' leading inset, the
                    // row's 2 px marker out of it (DESIGN.md, "One left edge"). A
                    // fixed 10 px stood the tile 2.25 px past the headings' icons at
                    // 13 pt.
                    .pl(crate::appearance::ui_size(crate::appearance::PANE_INSET) - px(2.))
                    .pr(forms.row_end(window))
                    .flex()
                    .items_center()
                    .map(|row| {
                        if forms.file_glyph_close {
                            row.gap_1()
                        } else {
                            row.gap_2()
                        }
                    })
                    .bg(rgb(if active { p.selected } else { p.panel }))
                    .border_l_2()
                    .border_color(if active {
                        self.selected_row_marker(cx)
                    } else {
                        rgba(0)
                    })
                    .when(!still, |row| {
                        row.hover(move |s| s.bg(rgb(p.row_hover(active))))
                    })
                    .when(!picture, |row| {
                        row.active(move |s| s.bg(rgb(p.selected))).cursor_pointer()
                    })
                    // Where the name needs its room, the tile gives way to
                    // its bare glyph, and then the glyph leaves.
                    .when(forms.file_tile, |row| {
                        row.child(
                            div()
                                .debug_selector(move || format!("working-tile-{position}"))
                                .size(px(26.))
                                .flex_shrink_0()
                                .rounded(px(7.))
                                .bg(rgb(background))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icon(symbol, 16., color)),
                        )
                    })
                    .when(forms.file_glyph, |row| {
                        row.child(
                            div()
                                .debug_selector(move || format!("working-glyph-{position}"))
                                .flex_shrink_0()
                                .child(icon(symbol, 16., color)),
                        )
                    })
                    .child(
                        div()
                            .id(("working-path", position))
                            .debug_selector(move || format!("working-path-{position}"))
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            // GPUI's existing tooltip can outlive an occluding
                            // menu. Removing its builder clears that tooltip.
                            .when(
                                !window
                                    .context_stack()
                                    .iter()
                                    .any(|context| context.contains("PopupMenu"))
                                    && !still,
                                |path| {
                                    path.tooltip(move |window, cx| {
                                        let text = path_detail.clone();
                                        Tooltip::element(move |window, _| {
                                            div()
                                                .id("working-path-tooltip")
                                                .debug_selector(|| "working-path-tooltip".into())
                                                .max_w(
                                                    px(420.).min(
                                                        window.viewport_size().width - px(80.),
                                                    ),
                                                )
                                                .max_h(window.viewport_size().height * 0.5)
                                                .overflow_hidden()
                                                .whitespace_normal()
                                                .child(text.clone())
                                        })
                                        .build(window, cx)
                                    })
                                },
                            )
                            // Each line fits whole or ends in an ellipsis
                            // inside the row, never cut by half a pixel.
                            .child(
                                crate::views::ellipsis_end(
                                    div()
                                        .debug_selector(move || format!("working-name-{position}")),
                                )
                                .text_size(crate::appearance::ui_text(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .child(name),
                            )
                            .when(forms.file_folder, |path| {
                                path.child(
                                    crate::views::ellipsis_end(div().debug_selector(move || {
                                        format!("working-folder-{position}")
                                    }))
                                    .text_size(crate::appearance::ui_text(10.))
                                    .text_color(rgb(p.muted))
                                    .child(parent),
                                )
                            }),
                    )
                    .when(forms.file_status, |row| {
                        row.child(
                            div()
                                .debug_selector(move || format!("working-status-{position}"))
                                .flex_shrink_0()
                                .text_size(crate::appearance::ui_text(10.))
                                .text_color(rgb(p.text))
                                .child(status_label),
                        )
                    })
                    .when(forms.file_action, |row| {
                        // Icon-only, it reads its confirmation in its tooltip
                        // once the Stage or Unstage that moved its file here
                        // succeeded, and keeps its name.
                        row.child(RowControls::control(
                            controls,
                            feedback(
                                confirmations::file(&self.path, &entry.path, area),
                                if staged {
                                    confirmations::STAGED_FILE
                                } else {
                                    confirmations::UNSTAGED_FILE
                                },
                                "",
                                stage_label.clone(),
                                cx,
                            )
                            .when_some(stage_focus.as_ref(), |control, focus| {
                                control.track_focus(focus)
                            })
                            .accessibility_label(stage_label)
                            // No row's control is in GPUI's order: the list
                            // is one Tab stop and Tab from it reaches only
                            // the selected row's (`tab_working_row_stops`);
                            // the picture's own handle took focus and lost
                            // it as the row landed. A click still reaches
                            // each, and its node stays in the tree.
                            .tab_stop(false)
                            .map(|control| {
                                if picture {
                                    return control;
                                }
                                refusing(
                                    control.debug_selector(move || {
                                        format!("working-stage-{position}")
                                    }),
                                    move || format!("working-stage-{position}"),
                                    busy,
                                    busy && looks_busy,
                                )
                                .pressed_through(
                                    !busy,
                                    cx.listener(move |this, event: &ClickEvent, window, cx| {
                                        cx.stop_propagation();
                                        // A pointer's press on the row a
                                        // write's rows moved under it while
                                        // it has not moved does nothing,
                                        // whatever the click's count
                                        // (`passes_over_press`): it staged
                                        // a file nobody aimed at, which is
                                        // worse than a lost press.
                                        if this.passes_over_press(event, cx) {
                                            return;
                                        }
                                        if this.operation_busy.is_none() {
                                            this.hold_still_pointer(position, window);
                                        }
                                        this.depart_working_row(position, window, cx);
                                        this.stage_working_paths(
                                            paths.clone(),
                                            &row_path,
                                            staged,
                                            window,
                                            cx,
                                        );
                                    }),
                                )
                            })
                            .node_recorded(),
                            stage_focus.as_ref(),
                            window,
                        ))
                    });
                if picture {
                    return row.into_any_element();
                }
                let selected_paths = self.selected_working_paths_for(&entry.path, area);
                let menu_selected = selected_paths.clone();
                let built_selected = selected_paths;
                row.on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    // Command-click (Ctrl-click on Linux, as Select All
                    // is Ctrl-A there; it read Super) toggles the row in
                    // the multiselection and Shift-click extends it to
                    // the row. Both only select, as the arrows do: they
                    // once chose the file too, so a conflicted one's
                    // draft took focus from the list being selected in.
                    let modifiers = event.modifiers();
                    let (toggle, range) = (modifiers.secondary(cx), modifiers.shift);
                    // One the list refuses chooses and selects nothing,
                    // its busy look saying why at once
                    // (`refuse_working_press`).
                    this.refuse_working_press(cx);
                    this.choose_working_selection(index, area, toggle, range, window, cx);
                    // A plain click on the row chooses its file; one the
                    // list refuses chooses nothing
                    // (`activate_working_preview`).
                    if !toggle && !range && this.working_selected == Some((index, area)) {
                        this.activate_working_preview(window, cx);
                    }
                }))
                .app_context_menu(move |menu, window, cx| {
                    // Read as it is built: a write's start or end builds
                    // the open menu again. Opened on rows the filter is
                    // replacing, it refuses its items until the new rows
                    // land and build it again (`waits_while`), as a
                    // click on those rows refuses, each item saying why.
                    let (wait, waiting) =
                        ignore_owner
                            .upgrade()
                            .map_or((None, Some(REFRESHING_ROWS)), |owner| {
                                let owner = owner.read(cx);
                                (owner.menu_wait(), owner.working_rows_wait())
                            });
                    working_row_menu(
                        menu,
                        ignore_owner.clone(),
                        ignore_repository.clone(),
                        MenuRow {
                            entry: (*ignore_entry).clone(),
                            staged,
                            selected_paths: menu_selected.clone(),
                        },
                        wait,
                        waiting,
                        window,
                        cx,
                    )
                })
                // A file whose status changes under its open menu, as
                // one added outside the app, builds the menu again; a
                // write's start or end, and the reload or status read it
                // asks for landing (`write_unsettled`), build it again
                // through `follows_writes` alone, once for each. While
                // the rows of a newer status or of the filter's query
                // are prepared, the rows drawn are the previous ones,
                // and the menu waits for the new ones before it is
                // built again, but for a write that starts or ends
                // meanwhile, which builds it refused, and for the
                // reason its refused items state changing.
                .built_from((menu_entry, built_selected))
                .follows_writes(cx.entity().downgrade())
                .waits_while(GitTurtle::working_rows_wait)
                .into_any_element()
            }
        }
    }

    /// Opens the Working Changes cursor row's menu beside the row, from
    /// Shift-F10 or the Menu key: the menu a right-click on the row opens.
    pub(super) fn open_working_row_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.file_menu.is_some() || window.has_active_dialog(cx) || window.has_active_sheet(cx) {
            return;
        }
        let Some((index, area)) = self.working_selected else {
            return;
        };
        let Some(row) = self
            .actionable_working_rows()
            .iter()
            .position(|row| matches!(row, WorkingRow::File(i, a) if (*i, *a) == (index, area)))
        else {
            return;
        };
        let Some(entry) = self
            .work_status
            .as_ref()
            .and_then(|status| status.entries.get(index))
            .cloned()
        else {
            return;
        };
        // Drawn beside the row where the list lays it out, which installed
        // rows move as rows come or go before it (`follow_working_menu`).
        let anchor = native_accessibility::ListRow::new(
            &self.working_scroll,
            row,
            window.pixel_snap(px(self.settings.density.file_row_height())),
            appearance::ui_size(appearance::PANE_INSET),
        );
        // Its items are built from the row's file as the menu finds it each
        // time it builds them, as it opens, as rows land and as a write
        // starts or ends (`follow_working_menu`), never from a copy taken as
        // it opened.
        let selected_paths = self.selected_working_paths_for(&entry.path, area);
        self.file_menu_row = Some(WorkingMenu {
            target: MenuRow {
                entry,
                staged: area == ChangeArea::Staged,
                selected_paths,
            },
            wait: None,
            waiting: None,
        });
        let Some(items) = self.working_menu_items(cx) else {
            return;
        };
        self.file_menu = Some(
            native_accessibility::KeyboardMenu::open(
                anchor,
                self.file_focus.clone(),
                items,
                Self::dismiss_file_menu,
                window,
                cx,
            )
            .followed_by(
                Self::follow_working_menu,
                Self::working_rows_wait,
                self,
                window,
                cx,
            ),
        );
        cx.notify();
    }

    /// The items of the Working Changes row's keyboard menu
    /// (`file_menu_row`), from its file as the menu last found it, refusing
    /// writes as the window does now, and everything while its rows are
    /// prepared.
    pub(crate) fn working_menu_items(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<impl FnOnce(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static>
    {
        let (wait, waiting) = (self.menu_wait(), self.working_rows_wait());
        let (owner, repository) = (cx.entity().downgrade(), self.path.clone());
        let followed = self.file_menu_row.as_mut()?;
        (followed.wait, followed.waiting) = (wait, waiting);
        let target = followed.target.clone();
        Some(
            move |menu, window: &mut Window, cx: &mut Context<PopupMenu>| {
                working_row_menu(menu, owner, repository, target, wait, waiting, window, cx)
            },
        )
    }

    /// Why a Working row's menu refuses every item while the rows are
    /// prepared, which each item states, or `None` while none are: the write
    /// that runs, by the label it runs under, as Fetch, Pull and Push name it
    /// while it runs, once it looks busy ([`Self::operation_shown`]), and
    /// otherwise, as before then, what the rows are for ([`FILTERING_ROWS`],
    /// [`REFRESHING_ROWS`]). Every item once said "Refreshing…", for a
    /// filter's rows too, and through a write that started as the rows were
    /// prepared; later, a right-click on rows being prepared named a write
    /// as it started, inside the [`BUSY_LOOK_DELAY`] in which a write that
    /// lands sooner shows none of its busy look. The menus follow the reason
    /// as it changes, as the busy look shows (`PointerMenu::waits_while`,
    /// `KeyboardMenu::followed_by`).
    pub(crate) fn working_rows_wait(&self) -> Option<&'static str> {
        use crate::working_selection::Preparation;
        self.working_paths.pending.then(|| {
            self.operation_shown()
                .unwrap_or(match self.working_paths.preparation {
                    Preparation::Filter => FILTERING_ROWS,
                    Preparation::Status => REFRESHING_ROWS,
                })
        })
    }

    /// Why the Working rows being prepared refuse the controls that act on
    /// the files they list, Stage all and Unstage all, the selection's Stage
    /// and Unstage, and Commit, where nothing else refuses them: a newer
    /// status's rows ([`REFRESHING_ROWS_REASON`]) or the filter's
    /// ([`FILTERING_ROWS_REASON`]). `None` while a write runs, whose progress
    /// label and Cancel say why, or while no rows are prepared.
    pub(crate) fn rows_reason(&self) -> Option<&'static str> {
        use crate::working_selection::Preparation;
        (self.working_paths.pending && self.operation_busy.is_none()).then_some(
            match self.working_paths.preparation {
                Preparation::Filter => FILTERING_ROWS_REASON,
                Preparation::Status => REFRESHING_ROWS_REASON,
            },
        )
    }

    /// What a control the rows being prepared refuse says, `name` and
    /// `tooltip` at rest, unless it is refused for a reason of its own
    /// (`own`) that their landing would not end: while only the rows refuse
    /// it, once it dims with the busy look, an accessible name that says
    /// why ("Stage all, unavailable. Wait for the file list to refresh"),
    /// and a tooltip that adds why after what it says, or is the reason
    /// where it says nothing at rest; otherwise no name of its own and its
    /// tooltip at rest. Both change in place, moving nothing. Through a
    /// quiet refresh's preparation a refused press once showed these
    /// controls dimmed with nothing to say why: the header's "Refreshing…"
    /// follows a status read alone, and a line there would move the header
    /// on every passive refresh. The name once came at once, so every
    /// watcher-driven refresh, however short, renamed a focused Commit
    /// "Commit 2 files, unavailable. …" and back; a refresh shorter than
    /// the look's delay now changes no word, and a press the list or the
    /// control refuses shows the look, and the name with it, at once
    /// ([`Self::refuse_busy_press`]).
    /// `key` names the control for tests (`refusals::waiting`).
    pub(crate) fn rows_wait(
        &self,
        key: &'static str,
        own: bool,
        name: &str,
        tooltip: Option<String>,
    ) -> (Option<SharedString>, Option<String>) {
        let reason = self.rows_reason().filter(|_| !own && self.busy_shown());
        let named =
            reason.map(|reason| SharedString::from(format!("{name}, unavailable. {reason}")));
        let tooltip = match reason {
            Some(reason) => {
                Some(tooltip.map_or(reason.to_owned(), |tooltip| format!("{tooltip} · {reason}")))
            }
            None => tooltip,
        };
        #[cfg(test)]
        refusals::record_waiting(key, named.clone(), tooltip.clone());
        #[cfg(not(test))]
        let _ = key;
        (named, tooltip)
    }

    /// Closes the file list's keyboard menu. A press outside it leaves focus
    /// in the menu, so focus returns to the list; an item or Escape has moved
    /// it already, to the list or to the dialog the item opened.
    pub(crate) fn dismiss_file_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.file_menu_row = None;
        if let Some(menu) = self.file_menu.take() {
            if menu.has_focus(window, cx) || window.focused(cx).is_none() {
                window.focus(&self.file_focus, cx);
            }
            cx.notify();
        }
    }

    /// The Git action bar. `compact`, in a window too short for its full form
    /// (`views::Chrome`), it is one row of 28 px controls: the branch picker
    /// and sync state give up their width first, and Fetch, Pull, Push and
    /// Targets keep only their icons, their accessible names, and tooltips
    /// that lead with those names. Their actions, states and order are the
    /// full form's.
    /// `edge_form` is how the repository edge is drawn
    /// (`views::GitTurtle::edge_form`); the compact form draws its barest
    /// form, its shortest line or, where even that would be cut, its glyph,
    /// and a detached HEAD's picker names the commit, or, where its line
    /// would be cut, says "Detached" in the line's place. An action drawn as its
    /// icon keeps its label as its accessible name and tooltip, and a line
    /// without its caption, or a glyph, keeps the whole line as its name and
    /// in its tooltip.
    pub(crate) fn render_git_actions(
        &self,
        compact: bool,
        edge_form: crate::empty_state::EdgeForm,
        sync: crate::views::SyncFit,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sync_form = sync.form;
        let p = palette(cx);
        let busy = self.operation_busy.is_some();
        // A write in flight leaves the actions inert at once (`write_from`,
        // `run_edge_action`) and dimmed once its spell looks busy.
        let looks_busy = self.operation_shown().is_some();
        let detached = self.header_status().is_none_or(|s| s.branch.is_none());
        let marked = self.shown_tab_unavailable();
        // Not read, the status says nothing of a remote or a branch: the
        // actions refuse for that at once, and look it once the read has
        // lasted a moment, or at once where none runs (`unread_shown`).
        let unread = self.working_status_unread() || self.working_status_not_read();
        let unread_looks = self.unread_shown();
        // Where the compact bar has no room for the edge's line, it draws
        // the line's glyph, and a detached HEAD's picker says the line's
        // word, the line leaving, so the bar draws one commit glyph.
        let narrow = compact && edge_form.glyph;
        let branch_picker = self.render_branch_picker(compact, narrow, sync.picker, cx);
        // The bar's text, built only when what it is made of changes
        // ([`GitActionsInputs`]), and what else the frame reads of Targets'
        // fields, borrowed from their text: Fetch's, Pull's and Push's
        // confirmations for the target each acts on.
        let (text, marks, remote_set, remote_branch_set, branch_empty) = {
            let inputs = self.git_actions_inputs(cx);
            let text = GIT_ACTIONS_TEXT.with_borrow_mut(|cache| {
                cache
                    .get_where(
                        |kept| *kept == inputs,
                        || inputs.owned(),
                        |inputs| Rc::new(GitActionsText::build(inputs, self.repository_edge())),
                    )
                    .clone()
            });
            let branch = (self.header_status())
                .and_then(|status| status.branch.as_deref())
                .unwrap_or("Detached HEAD");
            let (remote, remote_branch) = (&*inputs.remote, &*inputs.remote_branch);
            let marks = [
                confirmations::sync("fetch", &self.path, &[remote]),
                confirmations::sync("pull", &self.path, &[remote, remote_branch]),
                confirmations::sync("push", &self.path, &[branch, remote, remote_branch]),
            ];
            (
                text,
                marks,
                inputs.push_url.is_some(),
                !remote_branch.is_empty(),
                field_text(self.branch_name.read(cx)).is_empty(),
            )
        };
        // A repository at an edge (detached HEAD, no remote, no commits yet
        // or no upstream) says so in the counts' place, and its next action, if any,
        // joins the actions (`empty_state`).
        let edge = text.edge.as_ref();
        let glyph = edge.and_then(|edge| edge.glyph).filter(|_| narrow);
        let line_left = narrow && glyph.is_none();
        // The edge's action joins the actions, after Push and before
        // Targets, so in a half tile it wraps with Targets rather than
        // pushing Push to a row of its own.
        let edge_action =
            edge.and_then(|edge| edge.action).map(|action| {
                let labelled = edge_form.labelled && !compact;
                let control = if labelled {
                    button(action.id, action.label, action.symbol, false).secondary()
                } else {
                    crate::views::compact_control_name(
                        button(action.id, "", action.symbol, false).secondary(),
                        action.id,
                        action.label,
                    )
                    .tooltip(action.label)
                };
                refusing(control, move || action.id.into(), busy, looks_busy)
                    .debug_selector(move || action.id.into())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.run_edge_action(action, window, cx)
                    }))
            });
        // A line that leaves for the picker is not built at all.
        let shown = self.header_status().filter(|_| !line_left);
        let sync_state = shown.and_then(|status| {
            if let Some(edge) = edge {
                let caption = edge_form.caption && !compact;
                return Some(
                    div()
                        .px_2()
                        .when(compact, |el| el.min_w_0())
                        .child(
                            EmptyState::new(
                                "branch-edge",
                                if compact {
                                    edge.compact_line.clone()
                                } else if caption {
                                    edge.line.clone()
                                } else {
                                    edge.short_line.clone()
                                },
                            )
                            .named(edge.line.clone())
                            .tooltip(edge.explanation.clone())
                            .glyph(glyph)
                            .truncating(compact)
                            .inline(cx),
                        )
                        .into_any_element(),
                );
            }
            // The counts are always whole, in the form that fits
            // (`GitTurtle::sync_fit`), and always the state's accessible
            // name; the compact bar's tooltip leads with them too.
            let sync = text.sync.as_ref()?;
            let tooltip = if compact {
                sync.compact_tooltip.clone()
            } else {
                sync.tooltip.clone()
            };
            #[cfg(test)]
            crate::views::note_control_tooltip(&"branch-sync-state".into(), &tooltip);
            let count = |symbol: &'static str, text: &Count, word: &'static str, color: u32| {
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_1()
                    .text_color(rgb(color))
                    .child(icon(symbol, 12., color))
                    .when(sync_form != crate::views::SyncForm::Icons, |el| {
                        el.child(
                            div()
                                .debug_selector(move || format!("branch-{word}-count"))
                                .child(if sync_form == crate::views::SyncForm::Words {
                                    text.words.clone()
                                } else {
                                    text.number.clone()
                                }),
                        )
                    })
            };
            let state = div()
                .id("branch-sync-state")
                .debug_selector(|| "branch-sync-state".into())
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap_2()
                .px_2()
                .text_size(crate::appearance::ui_text(11.))
                .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
                .when(status.upstream.is_some(), |el| {
                    el.child(count(
                        "push",
                        &sync.ahead,
                        "ahead",
                        if status.ahead > 0 { p.added } else { p.muted },
                    ))
                    .child(count(
                        "pull",
                        &sync.behind,
                        "behind",
                        if status.behind > 0 {
                            p.modified
                        } else {
                            p.muted
                        },
                    ))
                });
            Some(
                crate::native_accessibility::static_text(state, sync.summary.clone())
                    .into_any_element(),
            )
        });
        let operation_state = text.operation.clone().map(|operation| {
            div()
                .debug_selector(|| "git-operation-state".into())
                .px_2()
                .py_1()
                .rounded(px(5.))
                .bg(rgb(p.hover))
                .text_size(crate::appearance::ui_text(11.))
                .when(compact, |el| el.min_w_0().truncate())
                .text_color(rgb(p.warning))
                .child(operation)
        });
        let actions = [("fetch", "Fetch"), ("pull", "Pull"), ("push", "Push")]
            .into_iter()
            .zip(&text.actions)
            .zip(marks)
            .map(|(((id, label), action), mark)| {
                // A marked tab's repository is not the one Targets name.
                // One whose status no read has given waits for it, and
                // looks it only as the unread look comes, its remotes and
                // branch being none until then.
                let target_missing =
                    !remote_set || (id != "fetch" && (!remote_branch_set || detached));
                let missing = marked || unread || target_missing;
                let unavailable =
                    looks_busy || marked || if unread { unread_looks } else { target_missing };
                // Each reads its confirmation where it was touched once Git
                // reports success, for the target it acted on: labelled in its
                // label's place, as an icon in its tooltip. Its name stays.
                let confirmation = match id {
                    "fetch" => confirmations::FETCH,
                    "pull" => confirmations::PULL,
                    _ => confirmations::PUSH,
                };
                #[cfg(test)]
                crate::views::note_control_tooltip(
                    &id.into(),
                    if compact {
                        &action.compact_tooltip
                    } else {
                        &action.tooltip
                    },
                );
                // A surface fills only the action its state leads to: in
                // Working Changes that is Commit, so Push there is the
                // bordered secondary in the filled one's bounds
                // (`tags::bordered_in_place`), and fills elsewhere.
                let push = (id == "push").then_some(self.mode != WorkspaceMode::Working);
                let control = if compact {
                    crate::views::compact_control_label(
                        copy_feedback::feedback_button(
                            mark,
                            confirmation,
                            "",
                            action.compact_tooltip.clone(),
                            cx,
                        ),
                        id,
                        action.name.clone(),
                    )
                    .map(|button| match push {
                        Some(true) => button.primary(),
                        Some(false) => crate::tags::bordered_in_place(
                            button,
                            appearance::ui_size(crate::ICON_INSET),
                        ),
                        None => button.secondary(),
                    })
                } else {
                    // Its rest width decides where the bar wraps, so the
                    // past tense takes its icon's and label's room alone.
                    copy_feedback::confirming(
                        action_frame(id),
                        rems(0.5),
                        copy_feedback::Fit::Within,
                        mark,
                        confirmation,
                        label,
                        action.tooltip.clone(),
                        cx,
                    )
                    .map(|button| match push {
                        Some(true) => button.primary(),
                        Some(false) => crate::tags::bordered_in_place(button, action_inset()),
                        None => button,
                    })
                };
                // Disabled, each rests on the neutral `subtle`, 1.046:1 off
                // Midnight's toolbar, and keeps its shape with the toolkit's
                // disabled edge, laid over its bounds.
                refusing(control, move || id.into(), busy || missing, unavailable)
                    .debug_selector(move || id.into())
                    .accessibility_label(action.name.clone())
                    .when(id == "pull", |el| {
                        el.on_mouse_down(
                            MouseButton::Right,
                            cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                this.open_pull_options_dialog(window, cx);
                            }),
                        )
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if this.refuse_unread_press(cx) {
                            return;
                        }
                        let remote = this.remote_name.read(cx).value().trim().to_owned();
                        let branch = this.remote_branch.read(cx).value().trim().to_owned();
                        let local_branch = this
                            .work_status
                            .as_ref()
                            .and_then(|s| s.branch.clone())
                            .unwrap_or_default();
                        let target = match id {
                            "fetch" => vec![remote.as_str()],
                            "pull" => vec![remote.as_str(), branch.as_str()],
                            _ => vec![local_branch.as_str(), remote.as_str(), branch.as_str()],
                        };
                        let origin = confirmations::sync(id, &this.path, &target);
                        let command = match id {
                            "fetch" => WriteCommand::Fetch {
                                remote,
                                prune: false,
                            },
                            "pull" => WriteCommand::Pull { remote, branch },
                            _ => WriteCommand::Push {
                                remote,
                                local_branch,
                                remote_branch: branch,
                            },
                        };
                        this.write_from(
                            command,
                            match id {
                                "fetch" => "Fetching remote…",
                                "pull" => "Pulling fast-forward…",
                                _ => "Pushing branch…",
                            },
                            Some(origin.into()),
                            window,
                            cx,
                        );
                    }))
            });
        let open = self.git_actions_open;
        let targets = if compact {
            crate::views::compact_control_name(
                button("git-actions-toggle", "", "sliders", open),
                "git-actions-toggle",
                "Targets",
            )
            .tooltip(if open {
                "Targets · Hide branch and remote targets"
            } else {
                "Targets · Show branch and remote targets"
            })
        } else {
            button("git-actions-toggle", "Targets", "sliders", open).tooltip(if open {
                "Hide branch and remote targets"
            } else {
                "Show branch and remote targets"
            })
        }
        .debug_selector(|| "git-actions-toggle".into())
        .toggled(open)
        .on_click(cx.listener(|this, _, _, cx| {
            this.git_actions_open = !this.git_actions_open;
            cx.notify();
        }));
        let row = if compact {
            // The branch picker and sync state share a group that wraps as if
            // it had no width, so the row breaks only when the actions alone
            // overflow it; the group then gives up its room. The header's
            // compact row keeps the room a focused control's ring takes above
            // these, so this row keeps it only below them.
            div()
                .px_3()
                .pb(appearance::button_ring_room(cx))
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(branch_picker)
                        .children(sync_state)
                        .children(operation_state),
                )
                .children(actions)
                .children(edge_action)
                .child(targets)
        } else {
            div()
                .min_h(crate::appearance::ui_size(46.))
                .px_3()
                .py_1()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(branch_picker)
                .children(sync_state)
                .children(operation_state)
                .child(div().flex_1())
                .children(actions)
                .children(edge_action)
                .child(targets)
        };
        div()
            .debug_selector(|| "git-actions".into())
            .flex()
            .flex_col()
            .flex_shrink_0()
            .bg(rgb(p.panel))
            .border_b_1()
            .border_color(rgb(p.border))
            .child(row)
            .when(self.git_actions_open, |el| {
                #[cfg(test)]
                TARGETS_DESTINATION.set(Some(text.destination.clone()));
                el.child(
                    div()
                        .px_4()
                        .pb_3()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_end()
                                .gap_3()
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(action_field_label(
                                            "Find or create a branch",
                                            p.muted,
                                        ))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_1()
                                                .child(
                                                    div().w(appearance::ui_size(170.)).child(
                                                        refusing_input(
                                                            Input::new(&self.branch_name)
                                                                .aria_label(
                                                                    "Branch to switch to or create",
                                                                )
                                                                .text_size(
                                                                    crate::appearance::ui_text(12.),
                                                                ),
                                                            || "branch-name".into(),
                                                            busy,
                                                            looks_busy,
                                                        ),
                                                    ),
                                                )
                                                // Each reads Switched or Created where it was
                                                // touched once Git reports success, though the
                                                // name field it read has emptied.
                                                .child(
                                                    copy_feedback::feedback_button(
                                                        confirmations::branch_form(
                                                            "checkout-branch",
                                                            &self.path,
                                                        ),
                                                        confirmations::SWITCH,
                                                        "Switch",
                                                        branch_form_tooltip(
                                                            "checkout-branch",
                                                            "Switch to the named local branch",
                                                            marked,
                                                        ),
                                                        cx,
                                                    )
                                                    .map(|switch| {
                                                        refusing(
                                                            switch,
                                                            || "checkout-branch".into(),
                                                            busy || branch_empty || marked,
                                                            looks_busy || branch_empty || marked,
                                                        )
                                                    })
                                                    .on_click(cx.listener(|this, _, window, cx| {
                                                        let branch = this
                                                            .branch_name
                                                            .read(cx)
                                                            .value()
                                                            .trim()
                                                            .to_owned();
                                                        let origin = confirmations::branch_form(
                                                            "checkout-branch",
                                                            &this.path,
                                                        );
                                                        this.write_from(
                                                            WriteCommand::Checkout { branch },
                                                            "Switching branch…",
                                                            Some(origin.into()),
                                                            window,
                                                            cx,
                                                        );
                                                    })),
                                                )
                                                .child(
                                                    copy_feedback::feedback_button(
                                                        confirmations::branch_form(
                                                            "create-branch",
                                                            &self.path,
                                                        ),
                                                        confirmations::CREATE,
                                                        "Create",
                                                        branch_form_tooltip(
                                                            "create-branch",
                                                            "Create and switch to a branch from HEAD",
                                                            marked,
                                                        ),
                                                        cx,
                                                    )
                                                    .map(|create| {
                                                        refusing(
                                                            create,
                                                            || "create-branch".into(),
                                                            busy || branch_empty || marked,
                                                            looks_busy || branch_empty || marked,
                                                        )
                                                    })
                                                    .on_click(cx.listener(|this, _, window, cx| {
                                                        let name = this
                                                            .branch_name
                                                            .read(cx)
                                                            .value()
                                                            .trim()
                                                            .to_owned();
                                                        let origin = confirmations::branch_form(
                                                            "create-branch",
                                                            &this.path,
                                                        );
                                                        this.write_from(
                                                            WriteCommand::CreateBranch {
                                                                name,
                                                                start_point: None,
                                                            },
                                                            "Creating branch…",
                                                            Some(origin.into()),
                                                            window,
                                                            cx,
                                                        );
                                                    })),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .w(px(1.))
                                        .h(crate::appearance::ui_size(32.))
                                        .mx_1()
                                        .bg(rgb(p.border)),
                                )
                                .child(
                                    div()
                                        .w(appearance::ui_size(120.))
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(action_field_label("Remote", p.muted))
                                        .child(refusing_input(
                                            Input::new(&self.remote_name)
                                                .aria_label("Git remote target")
                                                .text_size(crate::appearance::ui_text(12.)),
                                            || "remote-name".into(),
                                            busy,
                                            looks_busy,
                                        )),
                                )
                                .child(
                                    div()
                                        .w(appearance::ui_size(200.))
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(action_field_label("Remote branch", p.muted))
                                        .child(refusing_input(
                                            Input::new(&self.remote_branch)
                                                .aria_label("Remote branch target")
                                                .text_size(crate::appearance::ui_text(12.)),
                                            || "remote-branch".into(),
                                            busy,
                                            looks_busy,
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .text_size(crate::appearance::ui_text(11.))
                                .text_color(rgb(p.muted))
                                .child(icon("remote", 12., p.muted))
                                .child(div().min_w_0().truncate().child(text.destination.clone())),
                        ),
                )
            })
            .into_any_element()
    }

    /// What the Git action bar's text is made of now, borrowed.
    pub(super) fn git_actions_inputs<'a>(&'a self, cx: &'a App) -> GitActionsInputs<'a> {
        let remote = field_text(self.remote_name.read(cx));
        let push_url = (self.remotes.iter())
            .find(|configured| configured.name == *remote)
            .map(|configured| Cow::Borrowed(configured.push_url.as_str()));
        GitActionsInputs {
            status: self.header_status().map(|status| SyncInputs {
                branch: status.branch.as_deref().map(Cow::Borrowed),
                head: status.head.is_some(),
                detached: (status.head.as_deref())
                    .filter(|_| status.branch.is_none())
                    .map(Cow::Borrowed),
                upstream: status.upstream.as_deref().map(Cow::Borrowed),
                ahead: status.ahead,
                behind: status.behind,
                operation: status.operation.as_deref().map(Cow::Borrowed),
            }),
            remotes: !self.remotes.is_empty(),
            remote_branch: field_text(self.remote_branch.read(cx)),
            remote,
            push_url,
            busy: self.operation_shown(),
            unavailable: self.shown_tab_unavailable(),
            reading: self.working_status_unread(),
            not_read: self.working_status_not_read(),
        }
    }
}
