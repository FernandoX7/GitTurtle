//! Host wiring for the command palette extracted into `gitturtle_settings_ui::command_palette`.

use crate::*;
#[cfg(any(test, target_os = "linux"))]
pub(super) use gitturtle_settings_ui::command_palette::COMMANDS;
pub(super) use gitturtle_settings_ui::command_palette::CommandId;
#[cfg(target_os = "linux")]
pub(super) use gitturtle_settings_ui::command_palette::CommandSpec;
use gitturtle_settings_ui::command_palette::{
    Availability, CommandPaletteHost, FileScope, Palette as PaletteView, PaletteContext,
    PaletteObserver,
};
#[cfg(test)]
pub(super) use gitturtle_settings_ui::command_palette::{
    OPENED_PALETTE, ROW_CARRIES_CONTEXT, first_available, help_keys, matches, row_description,
    row_name,
};

#[derive(Clone)]
struct AppCommandPaletteHost(WeakEntity<GitTurtle>);

impl CommandPaletteHost for AppCommandPaletteHost {
    fn path(&self, cx: &App) -> Option<PathBuf> {
        self.0
            .upgrade()
            .and_then(|owner| owner.read(cx).path.clone())
    }

    fn file_scope(&self, cx: &App) -> FileScope {
        self.0
            .upgrade()
            .map(|owner| owner.read(cx).palette_file_scope())
            .unwrap_or_default()
    }

    fn availability(&self, window: &Window, cx: &App) -> Availability {
        self.0
            .upgrade()
            .map(|owner| owner.read(cx).palette_availability(window, cx))
            .unwrap_or_default()
    }

    fn context(&self, window: &Window, cx: &App) -> PaletteContext {
        self.0
            .upgrade()
            .map(|owner| owner.read(cx).palette_context(window, cx))
            .unwrap_or_else(|| PaletteContext {
                availability: Availability::default(),
                path: None,
                label: "Application · no repository open".into(),
            })
    }

    fn observe_changes(
        &self,
        window: &mut Window,
        cx: &mut Context<PaletteView>,
        on_change: PaletteObserver,
    ) -> Option<Subscription> {
        self.0.upgrade().map(|owner| {
            cx.observe_in(&owner, window, move |this, _, window, cx| {
                on_change(this, window, cx);
            })
        })
    }

    fn run_command(&self, id: CommandId, window: &mut Window, cx: &mut App) {
        let _ = self
            .0
            .update(cx, |owner, cx| owner.run_palette_command(id, window, cx));
    }
}

impl GitTurtle {
    pub(super) fn menu_command_reason(
        &self,
        id: CommandId,
        window: &Window,
        cx: &App,
    ) -> Option<&'static str> {
        id.reason(&self.palette_availability(window, cx))
    }

    pub(super) fn run_menu_command(
        &mut self,
        id: CommandId,
        path: &Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if &self.path != path
            || id.reason(&self.palette_availability(window, cx)).is_some()
            || window.has_active_dialog(cx)
            || window.has_active_sheet(cx)
        {
            return;
        }
        self.run_palette_command(id, window, cx);
    }

    fn palette_context(&self, window: &Window, cx: &App) -> PaletteContext {
        PaletteContext {
            availability: self.palette_availability(window, cx),
            path: self.path.clone(),
            label: self
                .repository
                .as_ref()
                .map(|repo| {
                    format!(
                        "{} · {}",
                        self.project_name(repo.path()),
                        if self.page == AppPage::Repository {
                            "current workspace"
                        } else {
                            "retained repository"
                        }
                    )
                })
                .unwrap_or_else(|| "Application · no repository open".into()),
        }
    }
    /// The branch Branch opens: the one the status read found checked
    /// out, none on a marked tab, whose branch is the one from before,
    /// and until the status is read, the one the accepted snapshot found
    /// (`unread_branch`), as the picker names it and its "Current branch
    /// settings…" opens it.
    fn palette_branch(&self) -> Option<&str> {
        (self.header_status())
            .and_then(|status| status.branch.as_deref())
            .or_else(|| self.unread_branch())
    }
    fn palette_file_scope(&self) -> FileScope {
        if self.mode == WorkspaceMode::Working {
            // A marked tab's selection indexes the status from before, which
            // Changes lists none of (`header_status`).
            return FileScope {
                working: self.working_selected.and_then(|(index, area)| {
                    self.header_status()?
                        .entries
                        .get(index)
                        .cloned()
                        .map(|entry| (entry, area))
                }),
                ..FileScope::default()
            };
        }
        FileScope {
            commit: self
                .selected_commit
                .and_then(|index| self.commits.get(index))
                .map(|commit| commit.oid.clone()),
            file: self
                .selected_file
                .and_then(|index| self.files.get(index))
                .cloned(),
            working: None,
        }
    }
    fn palette_availability(&self, window: &Window, cx: &App) -> Availability {
        let file_scope = self.palette_file_scope();
        Availability {
            repository: self.repository.is_some(),
            workspace: self.page == AppPage::Repository,
            busy: self.operation_busy.map(|_| self.busy_reason()),
            projects_ends_busy: self.projects_ends_busy(),
            unsettled: self.write_unsettled(),
            unavailable: self.shown_tab_unavailable(),
            reading: self.working_status_unread(),
            not_read: self.working_status_not_read(),
            branch: self.palette_branch().is_some(),
            file: file_scope.file.is_some(),
            working_file: file_scope.working.is_some(),
            working: self.mode == WorkspaceMode::Working,
            file_history: self.file_history.is_active(),
            blame: self.blame.is_visible(),
            // A marked tab's operation is the one read before the mark, as
            // the banner hides it (`integration`).
            integration: self.integration_state.is_some() && !self.shown_tab_unavailable(),
            profile_saving: self.profile_save_pending(),
            narrow_history: self.mode == WorkspaceMode::History
                && !self.navigation_fits(window, cx),
            project_pane_held_back: self.settings.project_pane
                && self.page != AppPage::Projects
                && !self.project_pane_fits(window),
            github_opens: self.github_open_refusal().is_none(),
            updater_draining: crate::updater::AppUpdater::snapshot(cx).draining_for_restart,
        }
    }
    pub(super) fn open_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let host = std::rc::Rc::new(AppCommandPaletteHost(cx.entity().downgrade()));
        let path = self.path.clone();
        let file_scope = self.palette_file_scope();
        let context = self.palette_context(window, cx);
        gitturtle_settings_ui::command_palette::open_command_palette(
            host,
            path,
            file_scope,
            context,
            &mut self.dialog_hints,
            window,
            cx,
        );
    }
    pub(super) fn run_palette_command(
        &mut self,
        id: CommandId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match id {
            CommandId::NextRepositoryTab => self.cycle_repository_tab(1, window, cx),
            CommandId::PreviousRepositoryTab => self.cycle_repository_tab(-1, window, cx),
            CommandId::CloseRepositoryTab => {
                if let Some(index) = self.repository_tabs.active {
                    self.close_repository_tab(index, window, cx);
                }
            }
            CommandId::MoveRepositoryTabLeft => self.move_repository_tab(-1, window, cx),
            CommandId::MoveRepositoryTabRight => self.move_repository_tab(1, window, cx),
            CommandId::LocalWorkspaces => self.open_repository_library(window, cx),
            CommandId::PinRepository => self.toggle_repository_pin(window, cx),
            CommandId::Projects => self.show_projects(window, cx),
            CommandId::Open => self.choose_repository(&OpenRepository, window, cx),
            CommandId::History => self.show_history(window, cx),
            CommandId::Changes => self.show_working(window, cx),
            CommandId::QuickOpen => self.open_quick_file(window, cx),
            CommandId::Compare => self.open_revision_comparison(window, cx),
            CommandId::JumpToHead => self.jump_to_head(window, cx),
            CommandId::JumpToRevision => self.open_jump_to_revision(window, cx),
            CommandId::FetchPrune => self.fetch_remote_with_prune(true, window, cx),
            CommandId::FetchAll => self.fetch_all_remotes(false, window, cx),
            CommandId::FetchAllPrune => self.fetch_all_remotes(true, window, cx),
            CommandId::PullWithOptions => self.open_pull_options_dialog(window, cx),
            CommandId::CommitAndPush => self.commit_and_push(window, cx),
            CommandId::ApplyPatch => self.apply_patch_dialog(window, cx),
            CommandId::ExportRangePatch => {
                if let Some((before, after)) = self.revision_inspection.comparison_range() {
                    self.export_range_as_patch_dialog(before, after, window, cx);
                } else if let Some(commit) = self.selected_commit.and_then(|i| self.commits.get(i))
                {
                    if let Some(before) = commit.parents.first().cloned() {
                        self.export_range_as_patch_dialog(before, commit.oid.clone(), window, cx);
                    } else {
                        self.operation_error = Some(
                            "Root commits have no parent range to export. Use Copy commit patch from the commit menu."
                                .into(),
                        );
                        cx.notify();
                    }
                }
            }
            CommandId::StartBisect => {
                let bad = self
                    .selected_commit
                    .and_then(|i| self.commits.get(i))
                    .map(|c| c.oid.clone());
                self.open_start_bisect_dialog(bad, window, cx);
            }
            CommandId::SearchPdfDocument => {
                if let Some(Content::Rich(comparison)) = self.content.as_deref() {
                    if let Some(pdf) = comparison.new.pdf.clone() {
                        pdf_view::search_document_dialog(
                            pdf,
                            comparison.old.pdf.clone(),
                            "After",
                            window,
                            cx,
                        );
                    } else if let Some(pdf) = comparison.old.pdf.clone() {
                        pdf_view::search_document_dialog(pdf, None, "Before", window, cx);
                    }
                }
            }
            CommandId::ToggleDiffWordWrap => {
                self.set_diff_word_wrap(!self.settings.diff_word_wrap, window, cx);
            }
            CommandId::DiffAlgorithmPatience => {
                self.set_diff_algorithm_pref(preferences::DiffAlgorithmPref::Patience, window, cx);
            }
            CommandId::DiffAlgorithmMyers => {
                self.set_diff_algorithm_pref(preferences::DiffAlgorithmPref::Myers, window, cx);
            }
            CommandId::DiffAlgorithmHistogram => {
                self.set_diff_algorithm_pref(preferences::DiffAlgorithmPref::Histogram, window, cx);
            }
            CommandId::TabWidth2 => self.set_tab_width_pref(2, window, cx),
            CommandId::TabWidth4 => self.set_tab_width_pref(4, window, cx),
            CommandId::TabWidth8 => self.set_tab_width_pref(8, window, cx),
            CommandId::RunCustomCommand => self.open_run_custom_command_dialog(window, cx),
            CommandId::Branch => {
                if let Some(branch) = self.palette_branch().map(str::to_owned) {
                    self.open_contextual_branch(branch, false, window, cx);
                }
            }
            CommandId::Worktrees => self.open_worktree_manager(window, cx),
            CommandId::Tags => self.open_tags(window, cx),
            CommandId::Stashes => self.open_stashes(window, cx),
            CommandId::GitHub => self.open_github(window, cx),
            CommandId::Reflog => {
                self.open_reflog_browser(window, cx);
            }
            CommandId::Rebase => self.open_interactive_rebase(None, window, cx),
            CommandId::RewriteReview => self.open_rewrite_review(window, cx),
            CommandId::FileHistory => {
                if let Some(index) = self.selected_file {
                    self.open_file_history(index, window, cx);
                }
            }
            CommandId::Blame => {
                if let Some(index) = if self.mode == WorkspaceMode::Working {
                    self.working_selected.map(|(index, _)| index)
                } else {
                    self.selected_file
                } {
                    self.open_blame(index, window, cx);
                }
            }
            CommandId::Profiles => self.open_profiles(window, cx),
            CommandId::Appearance | CommandId::Settings => self.show_settings(window, cx),
            CommandId::RecoveryDrafts => self.open_recovery_drafts(window, cx),
            CommandId::Activity => self.open_activity(window, cx),
            CommandId::Refresh => self.refresh(&Refresh, window, cx),
            CommandId::Search => {
                self.show_history(window, cx);
                self.search(&Search, window, cx);
            }
            CommandId::Sidebar => self.toggle_sidebar(window, cx),
            CommandId::ProjectPane => self.toggle_project_pane(window, cx),
            CommandId::EarlierGraphLanes | CommandId::LaterGraphLanes => {
                self.shift_graph_lanes(id == CommandId::LaterGraphLanes);
                cx.notify();
            }
            CommandId::Editor => self.open_external_editor(window, cx),
            CommandId::Terminal => self.open_terminal(window, cx),
            CommandId::Reveal => {
                if let Some(repo) = &self.repository {
                    cx.reveal_path(repo.path());
                }
            }
            CommandId::Help => self.shortcut_help(window, cx),
            CommandId::Palette => self.open_command_palette(window, cx),
            CommandId::About => self.about(window, cx),
            CommandId::CheckForUpdates => self.check_for_updates(window, cx),
        }
        window.refresh();
    }
}

/// The palette as a window draws it.
#[cfg(test)]
mod render_tests {
    use super::*;
    use gpui_kit::component::Theme;

    /// The GitHub command runs over a read of the panel's that closing cancelled and that
    /// still drains, as the header's Pull requests does, and says why it waits for a write.
    #[gpui::test]
    async fn the_github_command_opens_over_a_draining_read_and_waits_for_a_write(
        cx: &mut TestAppContext,
    ) {
        use crate::github_view::RequestKind;
        let (_fixture, app, cx) = crate::views::tests::history_window(cx).await;
        let reason = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                CommandId::GitHub.reason(&app.read(cx).palette_availability(window, cx))
            })
        };
        app.update(cx, |app, _| {
            app.operation_busy = Some(RequestKind::Load.label())
        });
        assert_eq!(reason(cx), None, "a draining read does not stop it");
        app.update(cx, |app, _| app.operation_busy = Some("Committing…"));
        assert_eq!(
            reason(cx),
            Some(crate::workspace::BUSY_REASON),
            "a write does, and it says why"
        );
    }

    /// A marked tab's palette refuses what reads or writes its repository
    /// in the mark's words, as Branch does: Tags, Stashes, Worktrees,
    /// Reflog, Rewrite review, Profiles and Recovery drafts opened dialogs
    /// that read the repository from before the mark and whose every write
    /// Git core refused (security probe Q3, FU39-A). The Linux Main Menu,
    /// which shares the palette's reasons, opens none of them; History,
    /// Changes and Refresh stay offered.
    #[gpui::test]
    async fn a_marked_tab_s_palette_refuses_what_it_cannot_act_on(cx: &mut TestAppContext) {
        let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
        let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
        let third = crate::views::tests::fixture_repository(fixture.path().join("third"));
        crate::views::tests::hold_quiet_reads_for_test(&app, cx);
        std::fs::rename(root.join(".git"), fixture.path().join("narrow-git-away")).unwrap();
        std::fs::write(
            root.join(".git"),
            format!("gitdir: {}\n", third.git_dir().display()),
        )
        .unwrap();
        cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&crate::Refresh, window, cx)));
        crate::views::tests::settle(&app, cx).await;
        assert!(
            app.read_with(cx, |app, _| app.shown_tab_unavailable()),
            "marked"
        );
        let reason = |cx: &mut VisualTestContext, id: CommandId| {
            cx.update(|window, cx| app.read(cx).menu_command_reason(id, window, cx))
        };
        let refused = [
            CommandId::Tags,
            CommandId::Stashes,
            CommandId::Worktrees,
            CommandId::Reflog,
            CommandId::RewriteReview,
            CommandId::Profiles,
        ];
        for id in refused {
            assert_eq!(
                reason(cx, id),
                Some(crate::branch_actions::UNAVAILABLE_REASON),
                "{id:?}"
            );
        }
        // The recovery drafts are the app's own data, which the mark says
        // nothing of.
        for id in [
            CommandId::History,
            CommandId::Changes,
            CommandId::Refresh,
            CommandId::RecoveryDrafts,
        ] {
            assert_eq!(reason(cx, id), None, "{id:?} stays offered");
        }
        let path = app.read_with(cx, |app, _| app.path.clone());
        for id in refused {
            cx.update(|window, cx| {
                app.update(cx, |app, cx| app.run_menu_command(id, &path, window, cx))
            });
            crate::views::tests::settle(&app, cx).await;
            assert!(
                !cx.update(|window, cx| window.has_active_dialog(cx)),
                "{id:?} opens nothing"
            );
        }
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.run_menu_command(CommandId::RecoveryDrafts, &path, window, cx)
            })
        });
        crate::views::tests::settle(&app, cx).await;
        assert!(
            cx.update(|window, cx| window.has_active_dialog(cx)),
            "the recovery drafts open"
        );
    }

    /// Where the tab is marked, Changes shows "Changes unavailable", as
    /// before any status is read, and the composer names no branch: the
    /// list kept the last status's rows, the inspector's count and the
    /// composer's badge while the header said "Changes", and the composer
    /// said "Commit to main", or "detached HEAD" where no status had been
    /// read. The palette's Branch command opens nothing from before and
    /// says why, as the picker does, and its file commands take no working
    /// file from before: Blame was offered for the row selected before the
    /// mark. "Changes unavailable" names the mark's way back, Open
    /// Repository among it, where it said Refresh alone. Changes is shown
    /// on the tab once it is marked, with nothing read and with a status
    /// read landing behind the mark: a failed Refresh in Changes goes back
    /// to History.
    #[gpui::test]
    async fn a_marked_tab_s_changes_show_nothing_from_before(cx: &mut TestAppContext) {
        let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
        let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
        crate::views::tests::hold_quiet_reads_for_test(&app, cx);
        std::fs::write(root.join("untracked.txt"), "new\n").unwrap();
        std::fs::write(root.join("staged.txt"), "new\n").unwrap();
        crate::views::tests::fixture_git(&root, &["add", "staged.txt"]);
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.refresh(&crate::Refresh, window, cx);
                app.show_working(window, cx);
            })
        });
        crate::views::tests::settle(&app, cx).await;
        crate::views::tests::draw(cx);
        let heading = || {
            crate::views::CONTROL_TOOLTIPS
                .with(|tooltips| tooltips.borrow().get("commit-composer-heading").cloned())
        };
        assert!(cx.debug_bounds("working-header-count").is_some(), "a count");
        assert!(cx.debug_bounds("commit-staged-count").is_some(), "a badge");
        assert!(cx.debug_bounds("working-unavailable").is_none());
        assert_eq!(heading().as_deref(), Some("Commit to main"));
        let branch_reason = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                let availability = app.read(cx).palette_availability(window, cx);
                CommandId::Branch.reason(&availability)
            })
        };
        assert_eq!(branch_reason(cx), None, "Branch opens the one checked out");
        let blame_reason = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                let availability = app.read(cx).palette_availability(window, cx);
                CommandId::Blame.reason(&availability)
            })
        };
        let select_a_row = |cx: &mut VisualTestContext| {
            app.update(cx, |app, _| {
                app.working_selected = Some((0, gitturtle_core::ChangeArea::Unstaged))
            })
        };
        select_a_row(cx);
        assert_eq!(blame_reason(cx), None, "Blame for the row selected");
        let kept = app.read_with(cx, |app, _| {
            (
                app.work_status.clone(),
                app.working_rows.clone(),
                app.working_paths.staged_count,
            )
        });

        std::fs::rename(root.join(".git"), fixture.path().join("git-away")).unwrap();
        std::fs::write(
            root.join(".git"),
            format!("gitdir: {}\n", fixture.path().join("nowhere").display()),
        )
        .unwrap();
        // Refresh fails in History: its failed Open in Changes goes back to
        // History with nothing read. Changes is then shown on the marked tab.
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.show_history(window, cx);
                app.refresh(&crate::Refresh, window, cx);
            })
        });
        crate::views::tests::settle(&app, cx).await;
        assert!(app.read_with(cx, |app, _| app.shown_tab_unavailable()));
        cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
        crate::views::tests::settle(&app, cx).await;
        crate::views::tests::draw(cx);
        assert!(
            app.read_with(cx, |app, _| app.mode == crate::WorkspaceMode::Working),
            "Changes is shown"
        );
        let says_the_mark = |cx: &mut VisualTestContext, at: &str| {
            assert!(
                cx.debug_bounds("working-unavailable").is_some(),
                "{at}: Changes unavailable"
            );
            assert!(
                app.read_with(cx, |app, _| !app.working_files_drawn()),
                "{at}"
            );
            assert!(
                app.read_with(cx, |app, _| app.actionable_working_rows().is_empty()),
                "{at}: no row to act on"
            );
            assert!(cx.debug_bounds("working-header-count").is_none(), "{at}");
            assert!(cx.debug_bounds("commit-staged-count").is_none(), "{at}");
            assert_eq!(
                heading().as_deref(),
                Some(crate::branch_actions::UNAVAILABLE_REASON),
                "{at}: no branch from before"
            );
            assert_eq!(
                app.read_with(cx, |app, cx| app.commit_action_label(cx)),
                "Changes unavailable",
                "{at}"
            );
            assert_eq!(
                branch_reason(cx),
                Some(crate::branch_actions::UNAVAILABLE_REASON),
                "{at}: the palette's Branch says why"
            );
            let explanation = crate::native_accessibility::written::get("working-unavailable-line")
                .and_then(|line| line.node.description().map(str::to_owned));
            assert_eq!(
                explanation.as_deref(),
                Some(crate::branch_actions::UNAVAILABLE_WAY_BACK),
                "{at}: the mark's way back"
            );
        };
        says_the_mark(cx, "no status read");
        // A status read landing behind the mark, its rows and staged count
        // those of the status from before.
        app.update(cx, |app, cx| {
            (
                app.work_status,
                app.working_rows,
                app.working_paths.staged_count,
            ) = kept;
            cx.notify();
        });
        crate::views::tests::draw(cx);
        assert!(
            app.read_with(cx, |app, _| !app.working_rows.is_empty()),
            "rows kept"
        );
        says_the_mark(cx, "a status kept beside the mark");
        select_a_row(cx);
        assert!(
            blame_reason(cx).is_some(),
            "no Blame for a row selected before the mark"
        );
        // With no error in the window, the preview beside the list says the
        // mark and its way back, whatever the status from before listed: it
        // said "Choose a file", or "Working tree clean" for a clean one.
        let preview_says_the_mark = |cx: &mut VisualTestContext, at: &str| {
            assert!(cx.debug_bounds("empty-state").is_some(), "{at}");
            let said = crate::native_accessibility::written::get(&format!(
                "empty-state:{}",
                crate::branch_actions::UNAVAILABLE_REASON
            ))
            .and_then(|written| written.node.value().map(str::to_owned));
            assert!(
                said.as_deref()
                    .is_some_and(|said| said.contains(crate::branch_actions::UNAVAILABLE_WAY_BACK)),
                "{at}: the mark and its way back: {said:?}"
            );
            assert!(
                cx.debug_bounds("working-preview-clean-line").is_none(),
                "{at}: no clean tree from before"
            );
        };
        app.update(cx, |app, cx| {
            app.error = None;
            cx.notify();
        });
        crate::views::tests::draw(cx);
        preview_says_the_mark(cx, "rows from before");
        app.update(cx, |app, cx| {
            app.work_status = Some(Default::default());
            app.working_rows = Default::default();
            cx.notify();
        });
        crate::views::tests::draw(cx);
        preview_says_the_mark(cx, "a clean tree from before");
    }

    use crate::{activity, recovery_drafts, repository_tabs};
    use core::prelude::v1::test;
    use gpui_kit::{Background, Bounds, ScaledPixels, component::Root, point};
    use std::{cell::RefCell, rc::Rc};

    /// The project list's command says "Hidden: widen the window" in its
    /// description's place where the window holds the pane back, as Toggle
    /// Sidebar's says why it waits in narrow History, and its row's name
    /// says so too, without "Unavailable": the command stays available, and
    /// still turns the setting on and off there. Off, or where the window
    /// draws the pane, its row describes an application action and its name
    /// is the command's.
    #[gpui::test]
    async fn the_project_list_command_says_where_the_pane_is_held_back(cx: &mut TestAppContext) {
        let (_fixture, app, cx) = crate::views::tests::history_window(cx).await;
        let spec = COMMANDS
            .iter()
            .find(|spec| spec.id == CommandId::ProjectPane)
            .expect("the command");
        let row = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                let availability = app.read(cx).palette_availability(window, cx);
                (
                    spec.id.reason(&availability),
                    row_description(spec, &availability),
                    row_name(spec, &availability),
                )
            })
        };
        let plain = spec.label.to_owned();
        let noted = format!("{}. Hidden: widen the window", spec.label);
        for (width, on, described, named) in [
            (461., true, "Hidden: widen the window", &noted),
            (461., false, "Application action", &plain),
            (1480., true, "Application action", &plain),
        ] {
            app.update(cx, |app, cx| {
                app.settings.project_pane = on;
                cx.notify();
            });
            cx.simulate_resize(size(px(width), px(973.)));
            crate::views::tests::draw(cx);
            assert_eq!(
                row(cx),
                (None, described, named.clone()),
                "{width} px with the pane {}",
                if on { "on" } else { "off" }
            );
        }
    }

    /// A selected project list row takes the held-back note in its name once
    /// the context has rested, as a reason's coming is heard: where the
    /// row's name carries a change of context ([`ROW_CARRIES_CONTEXT`],
    /// Linux) it keeps the name it had until the rest, is renamed once then,
    /// and the status announces none of it; elsewhere the row takes the note
    /// as the context changes and the status announces it at the rest. Going
    /// again as the window gives the pane room is heard the same way.
    #[gpui::test]
    fn the_selected_project_list_row_is_renamed_as_the_pane_is_held_back(cx: &mut TestAppContext) {
        let (app, cx) = hub(cx);
        app.update(cx, |app, cx| {
            app.page = AppPage::Settings;
            app.settings.project_pane = true;
            cx.notify();
        });
        let mut heard = Heard::new(cx);
        let availability = cx.update(|window, cx| app.read(cx).palette_availability(window, cx));
        let results = matches("");
        let at = results
            .iter()
            .position(|&command| COMMANDS[command].id == CommandId::ProjectPane)
            .expect("the command");
        let start = first_available(&results, &availability);
        assert!(start <= at, "Down reaches the command");
        for _ in start..at {
            heard.step(cx, "down");
        }
        let spec = COMMANDS[results[at]];
        let plain = spec.label.to_owned();
        let noted = format!("{}. Hidden: widen the window", spec.label);
        let place = place_of("", at);
        assert_eq!(heard.row_name(), Some(plain.as_str()), "beside the pane");
        heard.take();
        heard.take_renamed();
        // One height, so the selected row stays in the list's view.
        let (narrow, wide) = (size(px(461.), px(800.)), size(px(1200.), px(800.)));
        for (window, had, ends, reading) in [
            (
                narrow,
                &plain,
                &noted,
                format!("{} · {place}. Hidden: widen the window", spec.label),
            ),
            (wide, &noted, &plain, format!("{} · {place}", spec.label)),
        ] {
            cx.simulate_resize(window);
            heard.frame(cx);
            heard.wait(cx, 499);
            assert_eq!(
                heard.take(),
                Vec::<String>::new(),
                "{reading:?}: nothing is announced before the rest"
            );
            let before_rest = if ROW_CARRIES_CONTEXT { had } else { ends };
            assert_eq!(
                heard.row_name(),
                Some(before_rest.as_str()),
                "{reading:?}: before the rest"
            );
            heard.wait(cx, 1);
            assert_eq!(
                heard.row_name(),
                Some(ends.as_str()),
                "{reading:?}: its name"
            );
            assert_eq!(
                heard.named.as_deref(),
                Some(reading.as_str()),
                "the status reads it"
            );
            assert_eq!(
                heard.take_renamed(),
                std::slice::from_ref(ends),
                "{reading:?}: renamed once"
            );
            let announced = if ROW_CARRIES_CONTEXT {
                Vec::new()
            } else {
                vec![reading.clone()]
            };
            assert_eq!(heard.take(), announced, "{reading:?}: the status");
        }
    }

    /// The palette's inline help, laid out by phrase in a box swept from 461 px down to its
    /// widest run at 13 and 18 pt, never breaks Enter or Escape across two lines nor starts
    /// a line with its separator, and its accessible text is the whole help. Drawn as one
    /// wrapping text, it started a line with "/" or "·" where it wrapped (FU30-D6 design
    /// review).
    #[gpui::test]
    fn the_palettes_help_keeps_its_key_names_and_separators_whole(cx: &mut TestAppContext) {
        let help = help_keys();
        let keys = [shortcuts::ENTER.to_owned(), "Escape".to_owned()];
        let runs: Vec<SharedString> = crate::phrase_runs(&help)
            .into_iter()
            .flat_map(|phrase| phrase.runs)
            .collect();
        crate::phrase_tests::sweep(
            cx,
            ("command-palette-help", "command-palette-help"),
            &help,
            &keys,
            move |window| {
                crate::phrase_tests::widest(&runs, crate::appearance::ui_text(11.), window)
            },
            || {
                shortcuts::dialog_help("command-palette-help", help_keys())
                    .text_size(crate::appearance::ui_text(11.))
                    .into_any_element()
            },
        );
    }

    /// The application on its Projects hub, with no repository open, so the
    /// repository's commands are unavailable, and dialogs opening at rest.
    fn hub(cx: &mut TestAppContext) -> (Entity<GitTurtle>, &mut VisualTestContext) {
        cx.executor().allow_parking();
        crate::views::tests::init_app(cx);
        cx.update(|cx| {
            // A dialog otherwise fades in on a wall-clock animation.
            cx.set_reduce_motion(true);
        });
        let captured: Rc<RefCell<Option<Entity<GitTurtle>>>> = Default::default();
        let observed = captured.clone();
        let (_, cx) = cx.add_window_view(move |window, cx| {
            let app = cx.new(|cx| {
                GitTurtle::new(
                    None,
                    Preferences::default(),
                    repository_tabs::Session::default(),
                    activity::State::default(),
                    recovery_drafts::State::default(),
                    window,
                    cx,
                )
            });
            *captured.borrow_mut() = Some(app.clone());
            Root::new(app, window, cx)
        });
        let app = observed.borrow_mut().take().unwrap();
        cx.simulate_resize(size(px(1200.), px(800.)));
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.apply_appearance(window, cx);
                app.open_command_palette(window, cx)
            })
        });
        crate::tags::tests::draw(cx);
        (app, cx)
    }

    fn logical(bounds: Bounds<ScaledPixels>, scale: f32) -> Bounds<Pixels> {
        let logical = |value: ScaledPixels| px(value.as_f32() / scale);
        Bounds::from_corners(
            point(logical(bounds.left()), logical(bounds.top())),
            point(logical(bounds.right()), logical(bounds.bottom())),
        )
    }

    /// What the last frame painted for the palette: the dialog panel around
    /// it (the smallest quad with a 1 px border on every side that holds the
    /// palette's form) and the result list, each as the fills and the 1 px
    /// edge colors painted at its bounds, and every fill painted inside the
    /// list, the rows'.
    struct Painted {
        panel_fills: Vec<Background>,
        panel_edges: Vec<Hsla>,
        list_edges: Vec<Hsla>,
        row_fills: Vec<Background>,
        /// What the list paints in its scrollbar's track at its trailing
        /// edge, no wider than the track: the track and the thumb.
        scroll_fills: Vec<Background>,
    }

    /// [`painted`] for any dialog: its panel around `form`, and `list`.
    fn painted_popup(
        cx: &mut VisualTestContext,
        form: &'static str,
        list: &'static str,
    ) -> Painted {
        let form = crate::tags::tests::rendered(cx, form);
        let list = crate::tags::tests::rendered(cx, list);
        cx.update(|window, _| {
            let scale = window.scale_factor();
            let quads = window.painted_quads();
            let bordered = |quad: &gpui_kit::Quad| {
                let widths = quad.border_widths;
                [widths.top, widths.right, widths.bottom, widths.left]
                    .iter()
                    .all(|width| px(width.as_f32() / scale) == px(1.))
            };
            let panel = quads
                .iter()
                .filter(|quad| bordered(quad))
                .map(|quad| logical(quad.bounds, scale))
                .filter(|panel| {
                    panel.left() < form.left()
                        && panel.top() < form.top()
                        && panel.right() > form.right()
                        && panel.bottom() > form.bottom()
                })
                .min_by(|a, b| {
                    f32::from(a.size.width * f32::from(a.size.height))
                        .total_cmp(&f32::from(b.size.width * f32::from(b.size.height)))
                })
                .expect("the dialog paints a bordered panel around the palette");
            let at = |bounds: Bounds<Pixels>| {
                quads
                    .iter()
                    .filter(move |quad| logical(quad.bounds, scale) == bounds)
            };
            // GPUI paints a border once per side; each color counts once.
            let edges = |bounds| {
                let mut edges = Vec::new();
                for quad in at(bounds).filter(|quad| bordered(quad)) {
                    if !edges.contains(&quad.border_color) {
                        edges.push(quad.border_color);
                    }
                }
                edges
            };
            let inside = |drawn: Bounds<Pixels>| {
                drawn != list
                    && drawn.left() >= list.left()
                    && drawn.top() >= list.top()
                    && drawn.right() <= list.right()
                    && drawn.bottom() <= list.bottom()
            };
            // Inside the list's 1 px edge.
            let track = list.right() - px(1.) - gpui_kit::base::Scrollbar::width();
            let in_track = |drawn: Bounds<Pixels>| {
                drawn.left() >= track && drawn.size.width <= gpui_kit::base::Scrollbar::width()
            };
            // Quads are listed in paint order; the page beneath the dialog
            // comes before the panel.
            let above = quads
                .iter()
                .position(|quad| logical(quad.bounds, scale) == panel)
                .expect("the panel was painted");
            Painted {
                panel_fills: at(panel)
                    .filter(|quad| !quad.background.is_transparent())
                    .map(|quad| quad.background)
                    .collect(),
                panel_edges: edges(panel),
                list_edges: edges(list),
                row_fills: quads[above..]
                    .iter()
                    .filter(|quad| {
                        let drawn = logical(quad.bounds, scale);
                        inside(drawn) && !in_track(drawn) && !quad.background.is_transparent()
                    })
                    .map(|quad| quad.background)
                    .collect(),
                scroll_fills: quads[above..]
                    .iter()
                    .filter(|quad| {
                        let drawn = logical(quad.bounds, scale);
                        inside(drawn) && in_track(drawn) && !quad.background.is_transparent()
                    })
                    .map(|quad| quad.background)
                    .collect(),
            }
        })
    }

    /// Quick Open and Keyboard Shortcuts are pickers, as the command palette
    /// is, so they float as it does: on `Palette::raised` with
    /// `Palette::raised_edge` in every palette, their result lists edged the
    /// same way, and only the highlighted row painting a fill of its own.
    /// They were dialogs on the page background with rows on the panel color,
    /// and Keyboard Shortcuts' key chips on it too.
    #[gpui::test]
    async fn quick_open_and_keyboard_shortcuts_float_on_the_menus_raised_surface(
        cx: &mut TestAppContext,
    ) {
        use crate::tags::tests::{draw, git, tagged_repository, window};
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        for name in ["notes.txt", "readme.txt"] {
            std::fs::write(repo.path().join(name), "text\n").unwrap();
        }
        git(repo.path(), &["add", "--all"]);
        git(repo.path(), &["commit", "--quiet", "-m", "Add files"]);
        let (app, cx) = window(cx, &repo);
        cx.simulate_resize(size(px(1200.), px(800.)));
        type Open = fn(&mut GitTurtle, &mut Window, &mut Context<GitTurtle>);
        let dialogs: [(&str, Open, &'static str, &'static str); 2] = [
            (
                "Quick Open",
                GitTurtle::open_quick_file,
                "quick-file-form",
                "quick-open-results",
            ),
            (
                "Keyboard Shortcuts",
                GitTurtle::shortcut_help,
                "keyboard-shortcuts-view",
                "shortcut-help-results",
            ),
        ];
        for (dialog, open, form, list) in dialogs {
            cx.update(|window, cx| app.update(cx, |app, cx| open(app, window, cx)));
            for (name, palette) in appearance::test_palettes() {
                cx.update(|window, cx| palette.apply(palette.is_light(), Some(window), cx));
                // Quick Open reads its paths on the worker after a 120 ms
                // pause for typing.
                for _ in 0..20 {
                    cx.executor()
                        .advance_clock(std::time::Duration::from_millis(150));
                    std::thread::sleep(std::time::Duration::from_millis(5));
                    draw(cx);
                    if !painted_popup(cx, form, list).row_fills.is_empty() {
                        break;
                    }
                }
                let (surface, edge) = cx.update(|_, cx| {
                    (
                        Theme::global(cx).popover,
                        gpui_kit::component::popover_ring(cx),
                    )
                });
                let painted = painted_popup(cx, form, list);
                assert_eq!(
                    painted.panel_fills,
                    vec![Background::from(surface)],
                    "{dialog} {name} surface"
                );
                assert_eq!(painted.panel_edges, vec![edge], "{dialog} {name} edge");
                assert_eq!(painted.list_edges, vec![edge], "{dialog} {name} list edge");
                assert_eq!(
                    painted.row_fills,
                    vec![Background::from(Hsla::from(rgb(palette.selected)))],
                    "{dialog} {name} rows"
                );
                // Keyboard Shortcuts' list overflows at 1200 × 800, and its
                // scrollbar's track rests on the raised surface, as the
                // dialogs' list tracks rest on theirs, beneath the thumb.
                if list == "shortcut-help-results" {
                    let thumb = cx.update(|_, cx| Theme::global(cx).tokens.scrollbar_thumb);
                    assert!(
                        painted.scroll_fills.contains(&Background::from(surface)),
                        "{dialog} {name}: the track {:?}",
                        painted.scroll_fills
                    );
                    assert!(
                        painted
                            .scroll_fills
                            .iter()
                            .all(|fill| *fill == Background::from(surface)
                                || *fill == Background::from(thumb)),
                        "{dialog} {name}: the track and thumb {:?}",
                        painted.scroll_fills
                    );
                }
            }
            cx.simulate_keystrokes("escape");
            draw(cx);
            assert!(
                !cx.update(|window, cx| window.has_active_dialog(cx)),
                "{dialog}"
            );
        }
    }

    /// Quick Open counts its matches with the noun that agrees: two tracked
    /// paths read "2 matches", and a query that leaves one reads "1 match",
    /// where it read "1 matches".
    #[gpui::test]
    async fn quick_open_counts_one_match_and_many(cx: &mut TestAppContext) {
        use crate::tags::tests::{draw, git, tagged_repository, window};
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        for name in ["notes.txt", "readme.txt"] {
            std::fs::write(repo.path().join(name), "text\n").unwrap();
        }
        git(repo.path(), &["add", "--all"]);
        git(repo.path(), &["commit", "--quiet", "-m", "Add files"]);
        let (app, cx) = window(cx, &repo);
        cx.simulate_resize(size(px(1200.), px(800.)));
        cx.update(|window, cx| app.update(cx, |app, cx| app.open_quick_file(window, cx)));
        // Whether the help line reads `count` once Quick Open has read its
        // paths, on the worker after a 120 ms pause for typing.
        let reads = |cx: &mut VisualTestContext, count: &str| {
            let help = format!(
                "quick-open-help: {count} · ↑/↓ select · {} opens · {}",
                crate::shortcuts::ENTER,
                crate::shortcuts::DialogKeys::QuickOpen.escape_help()
            );
            (0..20).any(|_| {
                cx.executor()
                    .advance_clock(std::time::Duration::from_millis(150));
                std::thread::sleep(std::time::Duration::from_millis(5));
                draw(cx);
                cx.debug_bounds(help.clone().leak()).is_some()
            })
        };
        assert!(reads(cx, "2 matches"), "two tracked paths");
        cx.simulate_input("notes");
        assert!(reads(cx, "1 match"), "one tracked path matches \"notes\"");
        cx.simulate_keystrokes("escape");
        draw(cx);
    }

    /// At 18 pt in a 461 × 490 half tile Quick Open's hint wraps between its
    /// phrases, each whole on one line: it left "cancels" alone on its last
    /// line.
    #[gpui::test]
    async fn quick_open_wraps_its_hint_between_phrases(cx: &mut TestAppContext) {
        use crate::tags::tests::{draw, git, tagged_repository, window};
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        for name in ["notes.txt", "readme.txt"] {
            std::fs::write(repo.path().join(name), "text\n").unwrap();
        }
        git(repo.path(), &["add", "--all"]);
        git(repo.path(), &["commit", "--quiet", "-m", "Add files"]);
        let (app, cx) = window(cx, &repo);
        cx.simulate_resize(size(px(461.), px(490.)));
        cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
        cx.update(|window, cx| app.update(cx, |app, cx| app.open_quick_file(window, cx)));
        // The hint counts its matches once Quick Open has read its paths, on
        // the worker after a 120 ms pause for typing.
        let landed = (0..20).any(|_| {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(150));
            std::thread::sleep(std::time::Duration::from_millis(5));
            draw(cx);
            cx.debug_bounds("dialog-help-phrase-3").is_some()
        });
        assert!(landed, "the hint's four phrases are drawn");
        let phrases: Vec<_> = (0..4)
            .map(|index| {
                cx.debug_bounds(format!("dialog-help-phrase-{index}").leak())
                    .expect("a phrase")
            })
            .collect();
        let line = phrases[0].size.height;
        for (index, phrase) in phrases.iter().enumerate() {
            assert!(
                (phrase.size.height - line).abs() < px(0.5),
                "phrase {index} {phrase:?} is one line of {line:?}: {phrases:?}"
            );
        }
        assert!(
            phrases[3].top() > phrases[0].top(),
            "at 18 pt in a half tile the hint wraps: {phrases:?}"
        );
        cx.simulate_keystrokes("escape");
        draw(cx);
        cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    }

    /// A picker's highlighted row is the keyboard's cursor, so each picker
    /// marks it as the menus do: the `selected` fill and a 2 px leading
    /// marker of `accent`, at 3:1 or more against that fill and against the
    /// raised surface, in every palette. The fill alone stood 1.40:1 off the
    /// raised surface in Midnight and 1.28:1 in Braden.
    #[gpui::test]
    async fn every_picker_marks_its_keyboard_cursor_at_three_to_one(cx: &mut TestAppContext) {
        use crate::tags::tests::{draw, git, tagged_repository, window};
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        for name in ["notes.txt", "readme.txt"] {
            std::fs::write(repo.path().join(name), "text\n").unwrap();
        }
        git(repo.path(), &["add", "--all"]);
        git(repo.path(), &["commit", "--quiet", "-m", "Add files"]);
        let (app, cx) = window(cx, &repo);
        cx.simulate_resize(size(px(1200.), px(800.)));
        type Open = fn(&mut GitTurtle, &mut Window, &mut Context<GitTurtle>);
        let pickers: [(&str, Open, &str); 3] = [
            (
                "Command palette",
                GitTurtle::open_command_palette,
                "palette-command-",
            ),
            ("Quick Open", GitTurtle::open_quick_file, "quick-file-"),
            (
                "Keyboard Shortcuts",
                GitTurtle::shortcut_help,
                "shortcut-help-row-",
            ),
        ];
        let mut failures = Vec::new();
        for (picker, open, rows) in pickers {
            cx.update(|window, cx| app.update(cx, |app, cx| open(app, window, cx)));
            // The highlighted row: the one painting the `selected` fill.
            let mut cursor = None;
            // Quick Open reads its paths on the worker after a 120 ms pause
            // for typing.
            for _ in 0..20 {
                cx.executor()
                    .advance_clock(std::time::Duration::from_millis(150));
                std::thread::sleep(std::time::Duration::from_millis(5));
                draw(cx);
                let selected = cx.update(|_, cx| palette(cx).selected);
                let selected = Background::from(Hsla::from(rgb(selected)));
                let shown: Vec<_> = (0..8)
                    .filter_map(|row| cx.debug_bounds(format!("{rows}{row}").leak()))
                    .collect();
                cursor = shown
                    .into_iter()
                    .find(|&bounds| appearance::painted_row(cx, bounds).0.contains(&selected));
                if cursor.is_some() {
                    break;
                }
            }
            let cursor = cursor.unwrap_or_else(|| panic!("{picker} highlights a row"));
            for (name, palette) in appearance::test_palettes() {
                cx.update(|window, cx| palette.apply(palette.is_light(), Some(window), cx));
                draw(cx);
                failures.extend(appearance::cursor_issues(
                    cx,
                    cursor,
                    palette,
                    &format!("{picker} {name}"),
                ));
            }
            cx.simulate_keystrokes("escape");
            draw(cx);
            assert!(
                !cx.update(|window, cx| window.has_active_dialog(cx)),
                "{picker}"
            );
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    /// Keyboard Shortcuts outlines its key chips in the raised surface's edge,
    /// which the selected row's fill nearly equals in some palettes: #2c384a
    /// on #223b3b (1.01:1) in Midnight and #c4ced9 on #d6e7e2 (1.24:1) in
    /// Braden. On the selected row a chip's edge holds 1.4:1 against that
    /// fill, as a resting row's chip holds it against the raised surface, in
    /// every palette.
    /// In a repository with a stash, at 13 and 18 pt in a 461 × 490 window,
    /// the palette finds Browse stashes… by "stash", and Return opens
    /// Stashes, as the Working Changes Actions menu's Browse stashes… does,
    /// with the palette closed and focus in Stashes: the palette offered no
    /// stash command, so the search matched nothing and Return did nothing.
    /// While a write runs, and through the reload after it, as the menu item
    /// waits, the entry says why and Return says so again and opens nothing:
    /// through the reload it once opened Stashes while the item still waited.
    #[gpui::test]
    async fn browse_stashes_opens_stashes_with_focus_in_it(cx: &mut TestAppContext) {
        use crate::native_accessibility::written;
        use crate::tags::tests::{draw, git, tagged_repository, window};
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        std::fs::write(repo.path().join("notes.txt"), "edited\n").unwrap();
        git(
            repo.path(),
            &[
                "stash",
                "push",
                "--include-untracked",
                "-m",
                "kept for later",
            ],
        );
        let (app, cx) = window(cx, &repo);
        cx.simulate_resize(size(px(461.), px(490.)));
        for text in [13, 18] {
            let at = format!("{text} pt in 461 × 490");
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            cx.update(|window, cx| app.update(cx, |app, cx| app.open_command_palette(window, cx)));
            draw(cx);
            cx.simulate_input("stash");
            draw(cx);
            for query in ["stash", "Browse stashes"] {
                assert_eq!(
                    matches(query).first().map(|&index| COMMANDS[index].id),
                    Some(CommandId::Stashes),
                    "{at}: the first match for {query:?} is Browse stashes…"
                );
            }
            // Each press comes up, as a person's does: `simulate_keystrokes`
            // sends no key-up, and a dialog opened while Enter is down takes
            // no Enter until it comes up, the palette opened next included.
            cx.simulate_keystrokes("enter");
            enter_up(cx);
            draw(cx);
            let (browser, list) = app
                .read_with(cx, crate::recovery::open_stash_list)
                .unwrap_or_else(|| panic!("{at}: Return opens Stashes"));
            crate::recovery::StashBrowser::lands(&browser, cx);
            assert!(
                cx.debug_bounds("saved-stash-row-0").is_some(),
                "{at}: Stashes shows the saved stash"
            );
            assert!(
                cx.debug_bounds("palette-command-0").is_none(),
                "{at}: the palette closed"
            );
            assert!(
                cx.update(|window, cx| window
                    .focused(cx)
                    .is_some_and(|focused| focused == list || focused.contains(&list, window))),
                "{at}: focus is in Stashes"
            );
            cx.simulate_keystrokes("escape");
            draw(cx);
            assert!(
                !cx.update(|window, cx| window.has_active_dialog(cx)),
                "{at}: Escape closes Stashes"
            );

            // While a write runs, and through the reload after it, the
            // entry says why, as the menu item waits ("Fetching…", then
            // "Refreshing…"), and Return says so again and opens nothing.
            let value =
                |id: &str| written::get(id).and_then(|line| line.node.value().map(str::to_owned));
            for (state, reason) in [
                ("during a write", crate::workspace::BUSY_REASON),
                (
                    "through the reload after a write",
                    crate::workspace::REFRESHING_ROWS_REASON,
                ),
            ] {
                app.update(cx, |app, _| {
                    if reason == crate::workspace::BUSY_REASON {
                        app.operation_busy = Some("Fetching…");
                    } else {
                        app.status_task = Some(Task::ready(()));
                        app.status_after_write = Some(app.work_generation);
                    }
                });
                assert!(
                    app.read_with(cx, |app, _| app.menu_wait().is_some()),
                    "{at}: {state}, the Actions menu's item waits"
                );
                cx.update(|window, cx| {
                    app.update(cx, |app, cx| app.open_command_palette(window, cx))
                });
                draw(cx);
                cx.simulate_input("stash");
                draw(cx);
                assert_eq!(
                    value("command-palette-help").as_deref(),
                    Some(reason),
                    "{at}: {state}, the highlighted Browse stashes… says why it waits"
                );
                cx.simulate_keystrokes("enter");
                enter_up(cx);
                draw(cx);
                assert!(
                    cx.debug_bounds("palette-command-0").is_some()
                        && cx.debug_bounds("saved-stash-row-0").is_none(),
                    "{at}: {state}, Return leaves the palette open and opens no Stashes"
                );
                assert_eq!(
                    value("command-palette-error").as_deref(),
                    Some(reason),
                    "{at}: {state}, and says why"
                );
                cx.simulate_keystrokes("escape");
                draw(cx);
                app.update(cx, |app, _| {
                    app.operation_busy = None;
                    app.status_task = None;
                    app.status_after_write = None;
                });
            }
        }
        cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    }

    /// A dialog's list as the window's tree holds its rows frame by frame
    /// and, on Linux, the window's AT-SPI adapter fed those frames, as
    /// GPUI's Linux backend feeds `accesskit_unix`.
    struct ListRows {
        list: &'static str,
        #[cfg(target_os = "linux")]
        bus: crate::native_accessibility::atspi_state_tests::Bus,
    }

    impl ListRows {
        /// Starts on the window's next frame.
        fn new(cx: &mut VisualTestContext, list: &'static str) -> Self {
            #[cfg(target_os = "linux")]
            let bus = crate::native_accessibility::atspi_state_tests::Bus::new(
                crate::native_accessibility::atspi_state_tests::next_frame(cx),
            );
            #[cfg(not(target_os = "linux"))]
            crate::tags::tests::draw(cx);
            Self {
                list,
                #[cfg(target_os = "linux")]
                bus,
            }
        }

        /// Draws a frame and returns the list's rows the window's tree then
        /// holds, by node, with their names.
        fn frame(
            &mut self,
            cx: &mut VisualTestContext,
        ) -> std::collections::HashMap<String, Option<String>> {
            use crate::native_accessibility::written;
            #[cfg(target_os = "linux")]
            self.bus
                .update(crate::native_accessibility::atspi_state_tests::next_frame(
                    cx,
                ));
            #[cfg(not(target_os = "linux"))]
            {
                written::forget();
                crate::tags::tests::draw(cx);
            }
            written::inside(self.list)
                .into_iter()
                .filter_map(|id| {
                    let row = written::get(&id)?;
                    (row.node.role() == Role::ListBoxOption)
                        .then(|| (id, row.node.label().map(str::to_owned)))
                })
                .collect()
        }

        /// The list items the adapter reported renamed since the last call,
        /// by the name each reads now; none off Linux, which has no adapter
        /// here.
        fn renamed(&mut self) -> Vec<String> {
            #[cfg(target_os = "linux")]
            {
                self.bus
                    .renamed()
                    .into_iter()
                    .filter(|(role, _)| *role == accesskit_atspi_common::Role::ListItem)
                    .map(|(_, name)| name)
                    .collect()
            }
            #[cfg(not(target_os = "linux"))]
            {
                Vec::new()
            }
        }
    }

    /// Asserts that each row node `after` holds that `before` held too reads
    /// the name it read, and that some do.
    fn renames_none(
        before: &std::collections::HashMap<String, Option<String>>,
        after: &std::collections::HashMap<String, Option<String>>,
    ) {
        let kept: Vec<_> = after
            .iter()
            .filter(|(id, _)| before.contains_key(*id))
            .collect();
        assert!(
            !kept.is_empty(),
            "rows stay in the tree across the search's change: {before:?} → {after:?}"
        );
        let renamed: Vec<_> = kept
            .iter()
            .filter(|(id, name)| before[*id] != **name)
            .map(|(id, name)| format!("{id}: {:?} → {name:?}", before[*id]))
            .collect();
        assert_eq!(
            renamed,
            Vec::<String>::new(),
            "a row node keeps its name across the search's change"
        );
    }

    /// A query changed after a move takes the palette's rows away and adds
    /// others, renaming none: after "go" and Down, Backspace ("g") puts
    /// GitHub pull requests… ahead of Go to Projects, and each row node the
    /// window's tree holds before and after it keeps its name. On Linux the
    /// AT-SPI adapter reports no list item renamed. Each row was its place
    /// among the results, so Backspace renamed the node at each place, and
    /// Orca would speak the command now in it, "not selected", as it did in
    /// Keyboard Shortcuts' list (QA-92).
    #[gpui::test]
    fn a_query_changed_after_a_move_renames_no_command(cx: &mut TestAppContext) {
        let (_, cx) = hub(cx);
        let mut rows = ListRows::new(cx, "command-palette-results");
        // Backspace moves a command the list shows to another place.
        let (go, g) = (matches("go"), matches("g"));
        assert!(
            (0..go.len().min(g.len()).min(7)).any(|place| go[place] != g[place]),
            "\"g\" lists another command where \"go\" listed one"
        );
        cx.simulate_input("go");
        rows.frame(cx);
        cx.simulate_keystrokes("down");
        let before = rows.frame(cx);
        rows.renamed();
        cx.simulate_keystrokes("backspace");
        let after = rows.frame(cx);
        let github = |rows: &std::collections::HashMap<String, Option<String>>| {
            rows.values()
                .flatten()
                .any(|name| name.starts_with("GitHub pull requests"))
        };
        assert!(
            !github(&before) && github(&after),
            "Backspace leaves \"g\": {before:?} → {after:?}"
        );
        renames_none(&before, &after);
        assert_eq!(
            rows.renamed(),
            Vec::<String>::new(),
            "the adapter reports no command renamed"
        );
    }

    /// Quick Open's query changed after a move takes rows away and adds
    /// others, renaming none: after Down in the whole list (a.txt,
    /// b-notes.txt, c-notes.txt), "notes" drops a.txt, so b-notes.txt and
    /// c-notes.txt each move up a place, and each row node the window's tree
    /// holds before and after it keeps its name. On Linux the AT-SPI adapter
    /// reports no list item renamed. Each row was its place in the results,
    /// so the search renamed the node at each place, and Orca would speak
    /// the path now in it, "not selected", as it did in Keyboard Shortcuts'
    /// list (QA-92).
    #[gpui::test]
    async fn quick_opens_query_changed_after_a_move_renames_no_path(cx: &mut TestAppContext) {
        use crate::tags::tests::{git, tagged_repository, window};
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        for name in ["a.txt", "b-notes.txt", "c-notes.txt"] {
            std::fs::write(repo.path().join(name), "text\n").unwrap();
        }
        git(repo.path(), &["add", "--all"]);
        git(repo.path(), &["commit", "--quiet", "-m", "Add files"]);
        let (app, cx) = window(cx, &repo);
        cx.simulate_resize(size(px(1200.), px(800.)));
        cx.update(|window, cx| app.update(cx, |app, cx| app.open_quick_file(window, cx)));
        crate::tags::tests::draw(cx);
        crate::revision_inspection::settle_quick_open(cx).await;
        let mut rows = ListRows::new(cx, "quick-open-results");
        let names = |rows: &std::collections::HashMap<String, Option<String>>| {
            let mut names: Vec<_> = rows.values().flatten().cloned().collect();
            names.sort();
            names
        };
        assert_eq!(
            names(&rows.frame(cx)),
            ["a.txt", "b-notes.txt", "c-notes.txt"],
            "the whole list"
        );
        cx.simulate_keystrokes("down");
        let before = rows.frame(cx);
        rows.renamed();
        cx.simulate_input("notes");
        crate::revision_inspection::settle_quick_open(cx).await;
        let after = rows.frame(cx);
        assert_eq!(
            names(&after),
            ["b-notes.txt", "c-notes.txt"],
            "\"notes\" drops a.txt"
        );
        renames_none(&before, &after);
        assert_eq!(
            rows.renamed(),
            Vec::<String>::new(),
            "the adapter reports no path renamed"
        );
        cx.simulate_keystrokes("escape");
        crate::tags::tests::draw(cx);
    }

    /// What a screen reader hears from the command palette, frame by frame:
    /// its status's name each time it changes while it is polite, as AT-SPI
    /// announces a live node whose name changes, and none it takes quietly;
    /// on Linux every announcement the window's AT-SPI adapter itself made,
    /// fed each frame's tree, so a second live node announcing beside the
    /// status is heard too, and the command the list holds selected each
    /// time the adapter reported a change of its selection, which Orca
    /// speaks; and of both, what Orca 51.1's spam filter lets it speak
    /// (`atspi_state_tests::Bus::heard_by_orca`).
    struct Heard {
        named: Option<String>,
        /// The status's node, by element ID: a fresh one announces its name
        /// as it is added, the name before included.
        status: Option<String>,
        heard: Vec<String>,
        /// The list's selected row as the window's tree last held it, by
        /// element ID, with its name.
        row: Option<(String, Option<String>)>,
        /// Each name the selected row's node took while it stayed selected.
        renamed: Vec<String>,
        #[cfg(target_os = "linux")]
        bus: crate::native_accessibility::atspi_state_tests::Bus,
        #[cfg(target_os = "linux")]
        adapter: Vec<String>,
        #[cfg(target_os = "linux")]
        listed: Vec<String>,
        #[cfg(target_os = "linux")]
        orca: Vec<String>,
        /// Orca's locus of focus, where a test follows it
        /// (`atspi_state_tests::Bus::heard_by_orca_from`).
        #[cfg(target_os = "linux")]
        locus: Option<Option<accesskit_atspi_common::NodeId>>,
        /// The name of each list item the AT-SPI adapter reported renamed,
        /// as it read then.
        #[cfg(target_os = "linux")]
        items_renamed: Vec<String>,
    }

    impl Heard {
        /// The palette's status, by element ID.
        const STATUS: &str = "command-palette-current-result";

        /// Starts listening to the open palette, as it opened already heard.
        fn new(cx: &mut VisualTestContext) -> Self {
            #[cfg(target_os = "linux")]
            let bus = crate::native_accessibility::atspi_state_tests::Bus::new(
                crate::native_accessibility::atspi_state_tests::next_frame(cx),
            );
            let mut heard = Self {
                named: None,
                status: None,
                heard: Vec::new(),
                row: None,
                renamed: Vec::new(),
                #[cfg(target_os = "linux")]
                bus,
                #[cfg(target_os = "linux")]
                adapter: Vec::new(),
                #[cfg(target_os = "linux")]
                listed: Vec::new(),
                #[cfg(target_os = "linux")]
                orca: Vec::new(),
                #[cfg(target_os = "linux")]
                locus: None,
                #[cfg(target_os = "linux")]
                items_renamed: Vec::new(),
            };
            heard.frame(cx);
            heard.heard.clear();
            heard.renamed.clear();
            #[cfg(target_os = "linux")]
            {
                heard.adapter.clear();
                heard.listed.clear();
                heard.orca.clear();
                heard.items_renamed.clear();
            }
            heard
        }

        /// Draws a frame and records what it announces.
        fn frame(&mut self, cx: &mut VisualTestContext) {
            use crate::native_accessibility::written;
            #[cfg(target_os = "linux")]
            let tree = crate::native_accessibility::atspi_state_tests::next_frame(cx);
            #[cfg(not(target_os = "linux"))]
            {
                written::forget();
                crate::tags::tests::draw(cx);
            }
            // The status is polite, or off for a change it takes quietly,
            // and carries its reading as its name, which AT-SPI announces,
            // and its value, which macOS's adapter announces.
            let mut polite = true;
            let status = written::announced_from(Self::STATUS);
            assert!(status.len() <= 1, "the palette has one status: {status:?}");
            let status = status.into_iter().next().map(|(id, live)| {
                polite = live.live == gpui::accesskit::Live::Polite;
                assert!(
                    polite || live.live == gpui::accesskit::Live::Off,
                    "the palette's status is polite, or quiet: {:?}",
                    live.live
                );
                let name = written::get(&id).and_then(|status| {
                    assert_eq!(
                        status.node.value(),
                        status.node.label(),
                        "the status's value is its name"
                    );
                    status.node.label().map(str::to_owned)
                });
                (id, name)
            });
            let (id, name) = status.unzip();
            let name = name.flatten();
            let fresh = id.is_some() && id != self.status;
            if name != self.named || fresh {
                if polite {
                    self.heard.extend(name.clone());
                }
                self.named = name;
            }
            self.status = id;
            let row = written::inside("command-palette-results")
                .into_iter()
                .find_map(|id| {
                    let row = written::get(&id)?;
                    (row.node.role() == Role::ListBoxOption && row.node.is_selected() == Some(true))
                        .then(|| (id, row.node.label().map(str::to_owned)))
                });
            if let (Some((id, name)), Some((was, named))) = (&row, &self.row)
                && id == was
                && name != named
            {
                self.renamed.extend(name.clone());
            }
            self.row = row;
            #[cfg(target_os = "linux")]
            {
                self.bus.update(tree);
                self.adapter.extend(self.bus.announced());
                self.listed.extend(self.bus.selection_changed());
                let now = cx.executor().now();
                let orca = match &mut self.locus {
                    Some(locus) => self.bus.heard_by_orca_from(now, locus),
                    None => self.bus.heard_by_orca(now),
                };
                self.orca.extend(orca);
                self.items_renamed.extend(
                    self.bus
                        .renamed()
                        .into_iter()
                        .filter(|(role, _)| *role == accesskit_atspi_common::Role::ListItem)
                        .map(|(_, name)| name),
                );
            }
        }

        /// The selected row's name as the window's tree holds it.
        fn row_name(&self) -> Option<&str> {
            self.row.as_ref().and_then(|(_, name)| name.as_deref())
        }

        /// The names the selected row's node took while it stayed selected,
        /// since the last call. Where that name does not carry a change of
        /// context (macOS), it follows the live context at once, and the
        /// tests assert those renames behind `cfg(not(target_os = "linux"))`
        /// rather than behind [`ROW_CARRIES_CONTEXT`], so that a hold there
        /// fails them.
        fn take_renamed(&mut self) -> Vec<String> {
            std::mem::take(&mut self.renamed)
        }

        /// The names the AT-SPI adapter reported the list item showing
        /// `command` renamed to since the last call, each of which Orca
        /// speaks while that item is the list's selected one (QA-96); the
        /// other items' renames since then are dropped.
        #[cfg(target_os = "linux")]
        fn take_items_renamed(&mut self, command: &str) -> Vec<String> {
            std::mem::take(&mut self.items_renamed)
                .into_iter()
                .filter(|name| shows(name, command))
                .collect()
        }
    }

    /// Whether a row named `name` shows the command labelled `command`.
    #[cfg(target_os = "linux")]
    fn shows(name: &str, command: &str) -> bool {
        name == command
            || name
                .strip_prefix(command)
                .is_some_and(|rest| rest.starts_with(". Unavailable: "))
    }

    impl Heard {
        /// Lets the test clock run `millis` and draws, recording what the
        /// frame announces.
        fn wait(&mut self, cx: &mut VisualTestContext, millis: u64) {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(millis));
            cx.run_until_parked();
            self.frame(cx);
        }

        /// Moves the selection by `key` 200 ms after the frame before, so
        /// that Orca surely spoke the list's change ([`Listed::spoken()`]),
        /// and draws.
        fn step(&mut self, cx: &mut VisualTestContext, key: &str) {
            self.wait(cx, 200);
            cx.simulate_keystrokes(key);
            self.frame(cx);
        }

        /// What was announced since the last call, which on Linux is all the
        /// AT-SPI adapter announced, nothing besides it.
        fn take(&mut self) -> Vec<String> {
            let heard = std::mem::take(&mut self.heard);
            #[cfg(target_os = "linux")]
            assert_eq!(
                std::mem::take(&mut self.adapter),
                heard,
                "the AT-SPI adapter announces what the status's name says, and nothing else"
            );
            heard
        }

        /// The commands the list held selected each time the AT-SPI adapter
        /// reported a change of its selection since the last call, each of
        /// which Orca speaks.
        #[cfg(target_os = "linux")]
        fn take_listed(&mut self) -> Vec<String> {
            std::mem::take(&mut self.listed)
        }

        /// What Orca spoke of those since the last call, in order.
        #[cfg(target_os = "linux")]
        fn take_orca(&mut self) -> Vec<String> {
            std::mem::take(&mut self.orca)
        }
    }

    /// The place of `query`'s result `at` among its results ("2 of 3"): all
    /// the status says of a change of selection the list spoke
    /// ([`shortcuts::LIST_SPEAKS_SELECTION`], Linux), whose row names the
    /// command and any reason it waits.
    fn place_of(query: &str, at: usize) -> String {
        format!("{} of {}", at + 1, matches(query).len())
    }

    /// The status's whole reading and the row's name for place `at` among
    /// `query`'s results in `availability`.
    fn reading_and_row(query: &str, at: usize, availability: &Availability) -> (String, String) {
        let results = matches(query);
        let spec = COMMANDS[results[at]];
        let reason = spec.id.reason(availability);
        let status = format!(
            "{} · {}{}",
            spec.label,
            place_of(query, at),
            reason
                .map(|reason| format!(" · Unavailable: {reason}"))
                .unwrap_or_default()
        );
        let row = format!(
            "{}{}",
            spec.label,
            reason
                .map(|reason| format!(". Unavailable: {reason}"))
                .unwrap_or_default()
        );
        (status, row)
    }

    /// Each Up and Down in the palette is spoken once, in the whole list
    /// and in a search's, and a Down to a row the list had not drawn too.
    /// Where the list speaks a moved selection itself
    /// ([`shortcuts::LIST_SPEAKS_SELECTION`], Linux), the status announces
    /// no move and the AT-SPI adapter reports the list's change of
    /// selection, whose command Orca speaks; elsewhere the status announces
    /// the command each move reaches with its place, at once. The status
    /// announced every move on Linux too, and Orca 51.1 spoke a Down twice,
    /// 41 ms apart, "Go to History · 2 of 3" and then "Go to History"
    /// (QA-94).
    #[gpui::test]
    fn a_move_is_left_to_the_list_where_it_speaks_it(cx: &mut TestAppContext) {
        let (app, cx) = hub(cx);
        let mut heard = Heard::new(cx);
        let availability = cx.update(|window, cx| app.read(cx).palette_availability(window, cx));
        let moved = |cx: &mut VisualTestContext, heard: &mut Heard, keys: &str, query: &str, at| {
            cx.simulate_keystrokes(keys);
            heard.frame(cx);
            let (status, row) = reading_and_row(query, at, &availability);
            assert_eq!(
                heard.named.as_deref(),
                Some(status.as_str()),
                "{keys} in {query:?}'s list reaches place {at}"
            );
            let own = if shortcuts::LIST_SPEAKS_SELECTION {
                Vec::new()
            } else {
                vec![status]
            };
            assert_eq!(
                heard.take(),
                own,
                "{keys} in {query:?}'s list: the app announces the command only where the list does not"
            );
            #[cfg(target_os = "linux")]
            assert_eq!(
                heard.take_listed(),
                [row],
                "{keys} in {query:?}'s list: the list reports its selection changed, and Orca speaks the command"
            );
            #[cfg(not(target_os = "linux"))]
            let _ = row;
        };
        let start = first_available(&matches(""), &availability);
        assert_eq!(start, 0, "the whole list starts on its first command");
        moved(cx, &mut heard, "down", "", 1);
        moved(cx, &mut heard, "down", "", 2);
        moved(cx, &mut heard, "up", "", 1);
        // Down to the row past the list's foot, which it had not drawn.
        let drawn = (0..matches("").len())
            .filter(|&row| {
                cx.debug_bounds(format!("palette-command-{row}").leak())
                    .is_some()
            })
            .max()
            .expect("the list draws rows");
        for at in 2..=drawn + 1 {
            if at == drawn + 1 {
                assert!(
                    cx.debug_bounds(format!("palette-command-{at}").leak())
                        .is_none(),
                    "row {at} is not drawn before Down reaches it"
                );
            }
            moved(cx, &mut heard, "down", "", at);
        }

        // A search's list: its first available command, then Down and Up.
        cx.simulate_input("go");
        heard.wait(cx, 2000);
        let first = first_available(&matches("go"), &availability);
        assert_eq!(
            heard.take(),
            [reading_and_row("go", first, &availability).0],
            "after the moves the search announces the command it selects, with its place, once"
        );
        #[cfg(target_os = "linux")]
        heard.take_listed();
        assert!(
            matches("go").len() > first + 1,
            "\"go\" finds more than one command"
        );
        assert_eq!(
            heard.named,
            Some(reading_and_row("go", first, &availability).0),
            "the search selects its first available command"
        );
        moved(cx, &mut heard, "down", "go", first + 1);
        moved(cx, &mut heard, "up", "go", first);
        heard.wait(cx, 2000);
        // Down and Up in one instant, where Orca drops Up's change as one of
        // a burst: where the list speaks the moves, the rest says the command
        // Up reached, whole.
        let again = if shortcuts::LIST_SPEAKS_SELECTION {
            vec![reading_and_row("go", first, &availability).0]
        } else {
            Vec::new()
        };
        assert_eq!(
            heard.take(),
            again,
            "and after them only the command Up reached, where Orca may have missed it"
        );
    }

    /// QA-105: a change of selection is heard once, made by Down or by a
    /// query typed 150 ms a key. The selected row's accessible name is its
    /// command and any reason it waits, which the list speaks where it
    /// speaks a change of its selection itself
    /// ([`shortcuts::LIST_SPEAKS_SELECTION`], Linux): there a move announces
    /// nothing of the status's own, and the rest of a query whose change of
    /// selection Orca spoke announces only what the row does not say, the
    /// command's place ("1 of 4"), never the command or the reason again,
    /// here "Open a repository first". Elsewhere (macOS) the status
    /// announces the whole reading each time. A reading no change of
    /// selection led to stays
    /// whole on both: a query that leaves the selected command at another
    /// place, and "No matching commands". The status announced "Go to
    /// History · 1 of 1" after Orca 51.1 had spoken the row's "Go to
    /// History" (QA-105). A query whose last change of selection Orca
    /// dropped keeps the command in the status's reading
    /// ([`a_burst_of_keys_announces_once_the_command_it_rests_on`]).
    #[gpui::test]
    fn a_change_of_selection_is_heard_once(cx: &mut TestAppContext) {
        let (app, cx) = hub(cx);
        let mut heard = Heard::new(cx);
        let availability = cx.update(|window, cx| app.read(cx).palette_availability(window, cx));
        // Past the list's change of selection as the palette opened.
        heard.wait(cx, 1000);
        heard.take();
        #[cfg(target_os = "linux")]
        {
            heard.take_listed();
            heard.take_orca();
        }

        // Down twice, a second apart.
        for at in [1, 2] {
            cx.simulate_keystrokes("down");
            heard.frame(cx);
            let (status, row) = reading_and_row("", at, &availability);
            assert_eq!(
                heard.row_name(),
                Some(row.as_str()),
                "Down selects row {at}, named by its command"
            );
            let own = if shortcuts::LIST_SPEAKS_SELECTION {
                Vec::new()
            } else {
                vec![status]
            };
            assert_eq!(
                heard.take(),
                own,
                "Down to row {at}: the status announces the command only where the list does not \
                 speak it"
            );
            #[cfg(target_os = "linux")]
            assert_eq!(
                heard.take_orca(),
                [row],
                "Orca speaks the row Down reaches, once"
            );
            heard.wait(cx, 1000);
            assert_eq!(heard.take(), Vec::<String>::new(), "and nothing after it");
        }
        #[cfg(target_os = "linux")]
        heard.take_listed();

        // Keys typed 150 ms apart, each a frame of its own, and then the
        // query's rest.
        let typed = |cx: &mut VisualTestContext, heard: &mut Heard, keys: &str| {
            for key in keys.split_inclusive(|_| true) {
                cx.simulate_input(key);
                heard.frame(cx);
                heard.wait(cx, 150);
            }
            heard.wait(cx, 2000);
        };
        // What the rest of `query` is heard as: where its keys `changed` the
        // selection and the list speaks that (Linux), the row it selects and
        // then the status's place; otherwise the status's whole reading.
        let rests = |heard: &mut Heard, query: &str, changed: bool| {
            let at = first_available(&matches(query), &availability);
            let (whole, row) = reading_and_row(query, at, &availability);
            assert_eq!(
                heard.row_name(),
                Some(row.as_str()),
                "{query:?} selects its command's row"
            );
            let said = if changed && shortcuts::LIST_SPEAKS_SELECTION {
                place_of(query, at)
            } else {
                whole
            };
            assert_eq!(
                heard.take(),
                std::slice::from_ref(&said),
                "{query:?}'s rest announces {said:?}, once"
            );
            assert_eq!(heard.named.as_ref(), Some(&said), "and the status reads it");
            #[cfg(target_os = "linux")]
            {
                let listed = heard.take_listed();
                let orca = heard.take_orca();
                if changed {
                    assert_eq!(
                        listed.last(),
                        Some(&row),
                        "{query:?}: the list reports its change of selection to {row:?}"
                    );
                    assert!(
                        orca.ends_with(&[row, said]),
                        "{query:?}: Orca speaks the row and then its place, the command once: \
                         {orca:?}"
                    );
                } else {
                    assert_eq!(
                        listed,
                        Vec::<String>::new(),
                        "{query:?}: the list reports no change of selection"
                    );
                    assert_eq!(orca, [said], "{query:?}: Orca speaks the whole reading");
                }
            }
        };
        let selected = |query: &str| {
            let results = matches(query);
            results[first_available(&results, &availability)]
        };

        // A query that selects Go to History.
        typed(cx, &mut heard, "hist");
        assert_eq!(
            COMMANDS[selected("hist")].id,
            CommandId::History,
            "\"hist\" selects Go to History"
        );
        rests(&mut heard, "hist", true);
        // One that leaves it selected, the one command it matches.
        typed(cx, &mut heard, " go");
        assert_eq!(
            matches("hist go"),
            [selected("hist")],
            "\"hist go\" matches it alone"
        );
        rests(&mut heard, "hist go", false);
        // One that matches none.
        typed(cx, &mut heard, "x");
        assert!(
            matches("hist gox").is_empty(),
            "\"hist gox\" matches nothing"
        );
        assert_eq!(
            heard.take(),
            ["No matching commands"],
            "a query that matches nothing is announced whole"
        );
        assert_eq!(heard.named.as_deref(), Some("No matching commands"));
        #[cfg(target_os = "linux")]
        {
            heard.take_listed();
            assert_eq!(
                heard.take_orca(),
                ["No matching commands"],
                "and Orca speaks it"
            );
        }
        // Backspace brings back the one command, a change of selection.
        cx.simulate_keystrokes("backspace");
        heard.frame(cx);
        heard.wait(cx, 2000);
        rests(&mut heard, "hist go", true);
    }

    /// A change of selection whose frame is drawn late, as on a loaded host,
    /// keeps the command in the status's reading. "i" selects Pin or unpin
    /// this repository and its frame is drawn 140 ms after it is handled;
    /// "t", handled 156 ms after "i", selects Go to History in a frame drawn
    /// at once, so the AT-SPI adapter reports the two changes 16 ms apart
    /// and Orca 51.1 drops the second. The rest announces Go to History's
    /// whole reading, the last thing Orca says, and Orca never names it
    /// otherwise. Timed as their keys were handled, the second change was
    /// taken as spoken and the status said "1 of 4" alone, Go to History's
    /// place after the row Orca spoke for "i".
    #[gpui::test]
    fn a_late_frame_keeps_the_command_in_the_reading(cx: &mut TestAppContext) {
        let (app, cx) = hub(cx);
        let mut heard = Heard::new(cx);
        let availability = cx.update(|window, cx| app.read(cx).palette_availability(window, cx));
        heard.wait(cx, 1000);
        cx.simulate_input("h");
        heard.frame(cx);
        heard.wait(cx, 2000);
        heard.take();
        #[cfg(target_os = "linux")]
        {
            heard.take_listed();
            heard.take_orca();
        }
        // "i", whose frame is drawn 140 ms after it is handled.
        cx.simulate_input("i");
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(140));
        heard.frame(cx);
        let first = |query: &str| first_available(&matches(query), &availability);
        let (_, pin) = reading_and_row("hi", first("hi"), &availability);
        assert_eq!(
            heard.row_name(),
            Some(pin.as_str()),
            "\"hi\" selects {pin:?}"
        );
        // "s" and "t" 16 ms after that frame, drawn at once.
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(16));
        cx.simulate_input("st");
        heard.frame(cx);
        let (whole, row) = reading_and_row("hist", first("hist"), &availability);
        assert_eq!(
            heard.row_name(),
            Some(row.as_str()),
            "\"hist\" selects {row:?}"
        );
        heard.wait(cx, 2000);
        assert_eq!(
            heard.take(),
            std::slice::from_ref(&whole),
            "the rest announces the command with its place"
        );
        #[cfg(target_os = "linux")]
        {
            let orca = heard.take_orca();
            assert_eq!(
                orca,
                [pin, whole],
                "Orca speaks the row \"i\" selected, drops the change \"t\" made 16 ms after it, \
                 and speaks the status's reading"
            );
        }
    }

    /// A change of selection reported soon after the one before it keeps the
    /// command in the status's reading even where the frame after the one
    /// that drew it comes late, as behind a long task. "i" selects Pin or
    /// unpin this repository, drawn and timed at once; "t", 60 ms later,
    /// selects Go to History in a frame drawn at once, so the AT-SPI adapter
    /// reports it 60 ms after "i"'s change and Orca 51.1 drops it, and the
    /// frame after that one comes 110 ms later. The rest announces Go to
    /// History's whole reading. Timed by that late frame, 170 ms after
    /// "i"'s, the change was taken as spoken and the status said "1 of 4"
    /// alone after Orca had said Pin's name. The test's AT-SPI model sees
    /// the window's tree only with frames that also run the next frame's
    /// callbacks, so it hears "t"'s change at 170 ms and cannot show Orca
    /// dropping it; the status is what this checks.
    #[gpui::test]
    fn a_late_frame_after_a_change_keeps_the_command_in_the_reading(cx: &mut TestAppContext) {
        let (app, cx) = hub(cx);
        let mut heard = Heard::new(cx);
        let availability = cx.update(|window, cx| app.read(cx).palette_availability(window, cx));
        heard.wait(cx, 1000);
        cx.simulate_input("h");
        heard.frame(cx);
        heard.wait(cx, 2000);
        heard.take();
        #[cfg(target_os = "linux")]
        {
            heard.take_listed();
            heard.take_orca();
        }
        // "i", drawn and timed at once.
        cx.simulate_input("i");
        heard.frame(cx);
        // "s" and "t" 60 ms later, drawn at once, and the frame after that
        // one 110 ms later.
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(60));
        cx.simulate_input("st");
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(110));
        heard.frame(cx);
        let results = matches("hist");
        let (whole, row) = reading_and_row(
            "hist",
            first_available(&results, &availability),
            &availability,
        );
        assert_eq!(
            heard.row_name(),
            Some(row.as_str()),
            "\"hist\" selects {row:?}"
        );
        heard.wait(cx, 2000);
        assert_eq!(
            heard.take(),
            std::slice::from_ref(&whole),
            "the rest announces the command with its place"
        );
        #[cfg(target_os = "linux")]
        {
            let orca = heard.take_orca();
            assert_eq!(
                orca.last(),
                Some(&whole),
                "Orca speaks the status's reading last: {orca:?}"
            );
        }
    }

    /// A query that keeps the selected command reads whole, even where a
    /// click outside any rest selected that command: a click on a command
    /// the context cannot run, which leaves the palette open, and, 5 s
    /// later, a query that keeps that command selected at another place.
    /// The rest announces the whole reading, on every platform: the click,
    /// heard from the list on Linux, led to no rest. Counted toward the
    /// query's rest, the click had the status say the place alone, "1 of
    /// 1", though no change of selection led to it.
    #[gpui::test]
    fn a_query_that_keeps_a_clicked_command_reads_whole(cx: &mut TestAppContext) {
        let (app, cx) = hub(cx);
        let mut heard = Heard::new(cx);
        let availability = cx.update(|window, cx| app.read(cx).palette_availability(window, cx));
        // A key whose list draws, past its first rows, a command the context
        // cannot run, and letters typed after it that keep that command
        // selected at each key, at another place: the shortest part of its
        // label that starts with the key.
        let selects = |query: &str, command: usize| {
            let found = matches(query);
            let first = first_available(&found, &availability);
            (found.get(first) == Some(&command)).then_some(first)
        };
        let (key, at, then) = ('a'..='z')
            .map(String::from)
            .find_map(|key| {
                let results = matches(&key);
                (1..results.len().min(6)).find_map(|at| {
                    let spec = COMMANDS[results[at]];
                    spec.id.reason(&availability)?;
                    let label = spec.label.to_lowercase();
                    (2..=label.len())
                        .flat_map(|len| (0..=label.len() - len).map(move |start| (start, len)))
                        .filter_map(|(start, len)| label.get(start..start + len))
                        .filter(|part| part.starts_with(key.as_str()))
                        .find(|part| {
                            (key.len() + 1..=part.len())
                                .filter_map(|end| part.get(..end))
                                .all(|typed| selects(typed, results[at]).is_some())
                                && selects(part, results[at]) != Some(at)
                        })
                        .map(|part| (key.clone(), at, part[key.len()..].to_owned()))
                })
            })
            .expect("a command the context cannot run, and letters that keep it selected");
        let query = format!("{key}{then}");
        cx.simulate_input(&key);
        heard.frame(cx);
        heard.wait(cx, 2000);
        // A second later, past the frame that timed the key's change.
        heard.wait(cx, 1000);
        heard.take();
        let row = cx
            .debug_bounds(format!("palette-command-{at}").leak())
            .expect("the list draws the command's row");
        cx.simulate_click(row.center(), gpui::Modifiers::default());
        heard.frame(cx);
        assert_eq!(
            heard.row_name(),
            Some(reading_and_row(&key, at, &availability).1.as_str()),
            "the click selects the command"
        );
        heard.wait(cx, 5000);
        heard.take();
        #[cfg(target_os = "linux")]
        {
            heard.take_listed();
            heard.take_orca();
        }
        cx.simulate_input(&then);
        heard.frame(cx);
        heard.wait(cx, 2000);
        let found = matches(&query);
        let whole = reading_and_row(
            &query,
            first_available(&found, &availability),
            &availability,
        )
        .0;
        assert_eq!(
            heard.take(),
            std::slice::from_ref(&whole),
            "{query:?}, which keeps the clicked command selected, reads whole"
        );
        #[cfg(target_os = "linux")]
        assert_eq!(
            heard.take_orca(),
            [whole],
            "Orca speaks the whole reading, the list's selection unchanged"
        );
    }

    /// A click on a command the context cannot run, which leaves the palette
    /// open on it and shows why, is a change of selection as a key's is: the
    /// status takes the command's whole reading at once, announcing it where
    /// the list does not speak its selection (macOS) and taking it quietly
    /// where it does (Linux), where Orca speaks the row, which names the
    /// command and why it cannot run. The click left the status on the
    /// reading before.
    #[gpui::test]
    fn a_click_on_a_command_that_cannot_run_reads_it(cx: &mut TestAppContext) {
        let (app, cx) = hub(cx);
        let mut heard = Heard::new(cx);
        let availability = cx.update(|window, cx| app.read(cx).palette_availability(window, cx));
        // A key whose list draws, past its first rows, a command the context
        // cannot run.
        let (key, at) = ('a'..='z')
            .map(String::from)
            .find_map(|key| {
                let results = matches(&key);
                let first = first_available(&results, &availability);
                (1..results.len().min(6))
                    .find(|&at| {
                        at != first && COMMANDS[results[at]].id.reason(&availability).is_some()
                    })
                    .map(|at| (key, at))
            })
            .expect("a key that lists a command the context cannot run");
        cx.simulate_input(&key);
        heard.frame(cx);
        heard.wait(cx, 2000);
        heard.wait(cx, 1000);
        heard.take();
        #[cfg(target_os = "linux")]
        {
            heard.take_listed();
            heard.take_orca();
        }
        let row = cx
            .debug_bounds(format!("palette-command-{at}").leak())
            .expect("the list draws the command's row");
        cx.simulate_click(row.center(), gpui::Modifiers::default());
        heard.frame(cx);
        let (whole, named) = reading_and_row(&key, at, &availability);
        assert_eq!(
            heard.row_name(),
            Some(named.as_str()),
            "the click selects the command"
        );
        assert!(
            cx.update(|window, cx| window.has_active_dialog(cx)),
            "and leaves the palette open"
        );
        assert!(
            cx.debug_bounds("command-palette-error").is_some(),
            "showing why the command cannot run"
        );
        assert_eq!(
            heard.named.as_deref(),
            Some(whole.as_str()),
            "the status reads the command clicked"
        );
        let own = if shortcuts::LIST_SPEAKS_SELECTION {
            Vec::new()
        } else {
            vec![whole]
        };
        assert_eq!(
            heard.take(),
            own,
            "the click is the list's where it speaks it, and the status's elsewhere"
        );
        #[cfg(target_os = "linux")]
        assert_eq!(
            heard.take_orca(),
            [named],
            "Orca speaks the row clicked, once"
        );
        heard.wait(cx, 2000);
        assert_eq!(heard.take(), Vec::<String>::new(), "and nothing after it");
    }

    /// Down and Up 50 ms apart leave Orca's last word Down's command, since
    /// it drops Up's change as one of a burst, though the selection rests on
    /// the command Up came back to, the reading the status took before:
    /// where the list speaks its selection (Linux), the rest says that
    /// command's whole reading, once, from a fresh node of the status, whose
    /// name already says it. 200 ms apart, Orca surely spoke both, and the
    /// rest says nothing. A key that selects another command and Backspace
    /// 60 ms later end on the reading they started from the same way. The
    /// rest said nothing, and Orca's last word was a command no longer
    /// selected. On macOS the status announces each move at once, and the
    /// rests nothing.
    #[gpui::test]
    fn a_burst_that_comes_back_to_its_reading_is_heard_once(cx: &mut TestAppContext) {
        let (app, cx) = hub(cx);
        let mut heard = Heard::new(cx);
        let availability = cx.update(|window, cx| app.read(cx).palette_availability(window, cx));
        heard.wait(cx, 1000);
        heard.take();
        #[cfg(target_os = "linux")]
        {
            heard.take_listed();
            heard.take_orca();
        }
        let first = reading_and_row("", 0, &availability).0;
        let second = reading_and_row("", 1, &availability).0;
        // The rows Orca speaks, where the list speaks its selection.
        #[cfg(target_os = "linux")]
        let (first_row, second_row) = (
            reading_and_row("", 0, &availability).1,
            reading_and_row("", 1, &availability).1,
        );
        let again = |missed: bool| {
            if shortcuts::LIST_SPEAKS_SELECTION && missed {
                vec![first.clone()]
            } else {
                Vec::new()
            }
        };
        for (apart, missed) in [(50, true), (200, false)] {
            cx.simulate_keystrokes("down");
            heard.frame(cx);
            heard.wait(cx, apart);
            cx.simulate_keystrokes("up");
            heard.frame(cx);
            let own = if shortcuts::LIST_SPEAKS_SELECTION {
                Vec::new()
            } else {
                vec![second.clone(), first.clone()]
            };
            assert_eq!(
                heard.take(),
                own,
                "Down and Up {apart} ms apart are the list's where it speaks them"
            );
            heard.wait(cx, 2000);
            assert_eq!(
                heard.take(),
                again(missed),
                "Down and Up {apart} ms apart: the rest says the command Up came back to only \
                 where Orca may have missed it"
            );
            assert_eq!(heard.named.as_deref(), Some(first.as_str()));
            #[cfg(target_os = "linux")]
            assert_eq!(
                heard.take_orca(),
                if missed {
                    vec![second_row.clone(), first.clone()]
                } else {
                    vec![second_row.clone(), first_row.clone()]
                },
                "Down and Up {apart} ms apart: what Orca says"
            );
            heard.wait(cx, 1000);
        }

        // A key that selects another command, and Backspace 60 ms later.
        let key = ('a'..='z')
            .map(String::from)
            .find(|key| {
                let found = matches(key);
                found.get(first_available(&found, &availability)) != Some(&matches("")[0])
            })
            .expect("a key that selects another command");
        cx.simulate_input(&key);
        heard.frame(cx);
        heard.wait(cx, 60);
        cx.simulate_keystrokes("backspace");
        heard.frame(cx);
        heard.wait(cx, 2000);
        assert_eq!(
            heard.take(),
            again(true),
            "{key:?} and Backspace 60 ms later: the rest says the command they came back to \
             where Orca may have missed it"
        );
        #[cfg(target_os = "linux")]
        {
            let found = matches(&key);
            let typed =
                reading_and_row(&key, first_available(&found, &availability), &availability).1;
            assert_eq!(
                heard.take_orca(),
                [typed, first],
                "Orca speaks {key:?}'s command, drops Backspace's change, and speaks the status"
            );
        }
    }

    /// Down held at 33 ms a repeat makes changes of selection Orca drops,
    /// each less than 100 ms after the one before: where the list speaks
    /// its selection (Linux), Orca says the first command Down reached and
    /// none after it, and the rest says the whole reading of the command the
    /// repeats end on, once, which went unheard (QA-94's quiet moves). A
    /// write that starts as the repeats end, which the rest renames that
    /// command's row for, is said there too: Orca does not speak the rename
    /// of a row it does not present, so the status, which says nothing at a
    /// rest that renames a row Orca surely spoke, says the whole reading
    /// beside it. On macOS the status announces each move at once, and the
    /// write's reading at the rest.
    #[gpui::test]
    fn held_down_is_heard_as_the_command_it_ends_on(cx: &mut TestAppContext) {
        let (app, cx) = hub(cx);
        let mut heard = Heard::new(cx);
        let availability = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| app.read(cx).palette_availability(window, cx))
        };
        let idle = availability(cx);
        heard.wait(cx, 1000);
        heard.take();
        #[cfg(target_os = "linux")]
        {
            heard.take_listed();
            heard.take_orca();
        }
        // Each key 33 ms after the one before.
        let held = |cx: &mut VisualTestContext, heard: &mut Heard, keys: &[&str]| {
            for (at, key) in keys.iter().enumerate() {
                if at > 0 {
                    heard.wait(cx, 33);
                }
                cx.simulate_keystrokes(key);
                heard.frame(cx);
            }
        };
        held(cx, &mut heard, &["down"; 5]);
        let moved: Vec<String> = (1..=5).map(|at| reading_and_row("", at, &idle).0).collect();
        let own = if shortcuts::LIST_SPEAKS_SELECTION {
            Vec::new()
        } else {
            moved.clone()
        };
        assert_eq!(
            heard.take(),
            own,
            "the moves are the list's where it speaks them"
        );
        heard.wait(cx, 2000);
        let rested = if shortcuts::LIST_SPEAKS_SELECTION {
            vec![moved[4].clone()]
        } else {
            Vec::new()
        };
        assert_eq!(
            heard.take(),
            rested,
            "the rest says the command the repeats end on where the list speaks the moves"
        );
        #[cfg(target_os = "linux")]
        assert_eq!(
            heard.take_orca(),
            [reading_and_row("", 1, &idle).1, moved[4].clone()],
            "Orca speaks the first command Down reached, drops the rest, and speaks the status"
        );
        held(cx, &mut heard, &["up"; 5]);
        heard.wait(cx, 2000);
        heard.take();
        heard.take_renamed();
        #[cfg(target_os = "linux")]
        {
            heard.take_listed();
            heard.take_orca();
        }

        // Down held past a command a write makes wait, and Up back onto it,
        // as the write starts.
        let at = row_a_write(true, &idle);
        let mut keys = vec!["down"; at + 1];
        keys.push("up");
        held(cx, &mut heard, &keys);
        app.update(cx, |app, cx| {
            app.operation_busy = Some("Fetching…");
            cx.notify();
        });
        heard.frame(cx);
        heard.take();
        heard.take_renamed();
        heard.wait(cx, 499);
        assert_eq!(
            heard.take(),
            Vec::<String>::new(),
            "nothing before the rest"
        );
        heard.wait(cx, 1);
        let (waiting, waiting_row) = reading_and_row("", at, &availability(cx));
        assert_eq!(
            heard.take(),
            std::slice::from_ref(&waiting),
            "the rest says the command the repeats end on, waiting for the write, once"
        );
        if ROW_CARRIES_CONTEXT {
            assert_eq!(
                heard.take_renamed(),
                [waiting_row],
                "beside the row's one rename"
            );
        }
        #[cfg(target_os = "linux")]
        assert_eq!(
            heard.take_orca().last(),
            Some(&waiting),
            "Orca speaks the status's reading last"
        );
        heard.wait(cx, 2000);
        assert_eq!(heard.take(), Vec::<String>::new(), "and nothing after it");
    }

    /// A move inside the query's rest is the change of selection that rest
    /// follows: a key, Down 200 ms later and, 200 ms after that, a key that
    /// keeps Down's command selected at another place. Where the list speaks
    /// its selection (Linux) and Orca surely spoke Down's change, the rest
    /// says the command's place alone, which the row Orca spoke does not
    /// say; elsewhere (macOS) the whole reading. Taken as the move's own,
    /// Down led to no rest, and the status said the command a second time.
    #[gpui::test]
    fn a_move_inside_the_query_rest_leads_it(cx: &mut TestAppContext) {
        let (app, cx) = hub(cx);
        let mut heard = Heard::new(cx);
        let availability = cx.update(|window, cx| app.read(cx).palette_availability(window, cx));
        heard.wait(cx, 1000);
        heard.take();
        let first = |query: &str| first_available(&matches(query), &availability);
        // A key, and a second one that keeps the command Down reaches from
        // the first key's command selected, at another place.
        let letters = || ('a'..='z').map(String::from);
        let (key, then) = letters()
            .flat_map(|key| letters().map(move |then| (key.clone(), then)))
            .find(|(key, then)| {
                let (found, query) = (matches(key), format!("{key}{then}"));
                let down = first(key) + 1;
                let kept = matches(&query);
                found.len() > down
                    && kept.get(first(&query)) == Some(&found[down])
                    && first(&query) != down
            })
            .expect("a key, and a second one that keeps Down's command");
        let query = format!("{key}{then}");
        cx.simulate_input(&key);
        heard.frame(cx);
        heard.wait(cx, 200);
        cx.simulate_keystrokes("down");
        heard.frame(cx);
        let (moved, row) = reading_and_row(&key, first(&key) + 1, &availability);
        assert_eq!(heard.row_name(), Some(row.as_str()), "Down reaches {row:?}");
        let own = if shortcuts::LIST_SPEAKS_SELECTION {
            Vec::new()
        } else {
            vec![moved]
        };
        assert_eq!(
            heard.take(),
            own,
            "Down is the list's where it speaks it, and the status's at once elsewhere"
        );
        heard.wait(cx, 200);
        cx.simulate_input(&then);
        heard.frame(cx);
        heard.wait(cx, 2000);
        let at = first(&query);
        let said = if shortcuts::LIST_SPEAKS_SELECTION {
            place_of(&query, at)
        } else {
            reading_and_row(&query, at, &availability).0
        };
        assert_eq!(
            heard.take(),
            std::slice::from_ref(&said),
            "{query:?}, which keeps Down's command, rests on {said:?}"
        );
        #[cfg(target_os = "linux")]
        assert!(
            heard.take_orca().ends_with(&[row, said]),
            "Orca speaks the row Down reached and then its place"
        );
    }

    /// A selected row the wheel brings back into the list is a change of
    /// selection: it enters the window's tree already selected, which the
    /// AT-SPI adapter reports as a change of the list's selection, and Orca
    /// speaks it. A key that selects another command 50 ms after it makes a
    /// change Orca 51.1 drops as one of a burst, so the query's rest
    /// announces the whole reading of the command it selects. Untimed, the
    /// row's return left that key's change timed against the palette's
    /// opening, and the rest said the command's place alone, the command
    /// unheard.
    #[gpui::test]
    fn a_selected_row_brought_back_into_the_list_is_a_change(cx: &mut TestAppContext) {
        row_brought_back(cx, 800.);
    }

    /// As [`a_selected_row_brought_back_into_the_list_is_a_change`], in a
    /// list one row tall, as a short window at a large text size leaves it:
    /// the list at its top draws its first row alone, the range the toolkit
    /// also lays out each frame to measure that row, and the row's return
    /// is read from the rows drawn ([`Palette::note_drawn_rows`]).
    #[gpui::test]
    fn a_selected_row_brought_back_into_a_list_one_row_tall_is_a_change(cx: &mut TestAppContext) {
        row_brought_back(cx, 354.);
    }

    /// As [`a_selected_row_brought_back_into_a_list_one_row_tall_is_a_change`],
    /// with the second command selected: the wheel takes the list to its
    /// top, where it draws its first row alone, and back onto the second
    /// row, whose return the AT-SPI adapter reports and Orca speaks, and a
    /// key 50 ms later makes a change Orca drops, so the rest says the whole
    /// reading of the command the key selects. Told apart from the toolkit's
    /// measuring of the first row by their range, the rows drawn at the top
    /// read as a measuring call, so the return went untimed, and the rest
    /// said the place alone, Orca's last word the second command.
    #[gpui::test]
    fn a_second_row_brought_back_into_a_list_one_row_tall_is_a_change(cx: &mut TestAppContext) {
        let (app, cx) = hub(cx);
        cx.simulate_resize(size(px(1200.), px(354.)));
        let mut heard = Heard::new(cx);
        let availability = cx.update(|window, cx| app.read(cx).palette_availability(window, cx));
        heard.wait(cx, 1000);
        heard.step(cx, "down");
        heard.wait(cx, 1000);
        heard.take();
        #[cfg(target_os = "linux")]
        {
            heard.take_listed();
            heard.take_orca();
        }
        let results = matches("");
        // The row Orca speaks, where the list speaks its selection.
        #[cfg(target_os = "linux")]
        let second = reading_and_row("", 1, &availability).1;
        let key = ["g", "b", "t", "h", "c", "s", "r", "p"]
            .into_iter()
            .find(|key| {
                let found = matches(key);
                found.get(first_available(&found, &availability)) != Some(&results[1])
            })
            .expect("a key that selects another command");
        let row = "palette-command-1";
        assert!(
            cx.debug_bounds(row).is_some(),
            "Down selects the second row"
        );
        let centre = cx
            .debug_bounds("command-palette-results")
            .expect("the list")
            .center();
        crate::tags::tests::scroll_down(
            cx,
            centre,
            gpui::ScrollDelta::Pixels(point(px(0.), px(600.))),
        );
        heard.frame(cx);
        assert!(
            cx.debug_bounds(row).is_none() && cx.debug_bounds("palette-command-0").is_some(),
            "the wheel takes the list to its top, where it draws its first row alone"
        );
        heard.wait(cx, 1000);
        heard.take();
        #[cfg(target_os = "linux")]
        {
            heard.take_listed();
            heard.take_orca();
        }
        crate::tags::tests::scroll_down(
            cx,
            centre,
            gpui::ScrollDelta::Pixels(point(px(0.), px(-60.))),
        );
        heard.frame(cx);
        assert!(
            cx.debug_bounds(row).is_some(),
            "and back onto the second row"
        );
        #[cfg(target_os = "linux")]
        assert_eq!(
            heard.take_listed(),
            std::slice::from_ref(&second),
            "the adapter reports the row's return as a change of the list's selection"
        );
        // A key that selects another command 50 ms later.
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(50));
        cx.simulate_input(key);
        heard.frame(cx);
        heard.wait(cx, 2000);
        let found = matches(key);
        let whole = reading_and_row(key, first_available(&found, &availability), &availability).0;
        assert_eq!(
            heard.take(),
            std::slice::from_ref(&whole),
            "the rest announces the command with its place"
        );
        #[cfg(target_os = "linux")]
        assert_eq!(
            heard.take_orca(),
            [second, whole],
            "Orca speaks the returned row, drops the key's change 50 ms after it, and speaks the \
             status's reading"
        );
    }

    /// A selected row the wheel takes out of the list is no change of
    /// selection, nor is any frame drawn while it stays out, as the query's
    /// caret draws them as it blinks: the list counts no change, and the
    /// rest, which a change it was not sure Orca spoke would have the status
    /// say whole, says nothing. Read from the toolkit's measuring of the
    /// first row, the selected first row read as drawn there and not drawn
    /// in the rows the list drew, a return made up on every frame, each
    /// restarting the rest, which then said the command whole.
    #[gpui::test]
    fn a_selected_row_scrolled_out_of_the_list_is_no_change(cx: &mut TestAppContext) {
        let (_app, cx) = hub(cx);
        let mut heard = Heard::new(cx);
        heard.wait(cx, 1000);
        heard.take();
        #[cfg(target_os = "linux")]
        {
            heard.take_listed();
            heard.take_orca();
        }
        let palette = OPENED_PALETTE
            .with_borrow(|opened| opened.as_ref().and_then(WeakEntity::upgrade))
            .expect("the open palette");
        let changes =
            |cx: &mut VisualTestContext| cx.update(|_, cx| palette.read(cx).listed.changes());
        let row = "palette-command-0";
        assert!(
            cx.debug_bounds(row).is_some(),
            "the selected first row is drawn"
        );
        let centre = cx
            .debug_bounds("command-palette-results")
            .expect("the list")
            .center();
        let counted = changes(cx);
        crate::tags::tests::scroll_down(
            cx,
            centre,
            gpui::ScrollDelta::Pixels(point(px(0.), px(-600.))),
        );
        heard.frame(cx);
        assert!(
            cx.debug_bounds(row).is_none(),
            "the wheel takes the selected row out of the list"
        );
        // Frames 100 ms apart while it stays out, and the rest after them.
        for _ in 0..10 {
            heard.wait(cx, 100);
        }
        heard.wait(cx, 2000);
        assert!(cx.debug_bounds(row).is_none(), "the row stays out");
        assert_eq!(
            changes(cx),
            counted,
            "the list counts no change of selection as the row leaves, nor at any frame after"
        );
        assert_eq!(
            heard.take(),
            Vec::<String>::new(),
            "and the rest says nothing"
        );
        #[cfg(target_os = "linux")]
        {
            assert_eq!(
                heard.take_listed(),
                Vec::<String>::new(),
                "the adapter reports no change of selection"
            );
            assert_eq!(
                heard.take_orca(),
                Vec::<String>::new(),
                "and Orca hears nothing"
            );
        }
    }

    /// Wheels the palette's selected first row out of its list and back, in
    /// a window `height` tall, and types a key 50 ms after its return.
    fn row_brought_back(cx: &mut TestAppContext, height: f32) {
        let (app, cx) = hub(cx);
        cx.simulate_resize(size(px(1200.), px(height)));
        let mut heard = Heard::new(cx);
        let availability = cx.update(|window, cx| app.read(cx).palette_availability(window, cx));
        heard.wait(cx, 1000);
        heard.take();
        let results = matches("");
        assert_eq!(
            first_available(&results, &availability),
            0,
            "the whole list starts on its first command"
        );
        // The row Orca speaks, where the list speaks its selection.
        #[cfg(target_os = "linux")]
        let first = reading_and_row("", 0, &availability).1;
        let key = ["g", "b", "t", "h", "c", "s", "r", "p"]
            .into_iter()
            .find(|key| {
                let found = matches(key);
                found.get(first_available(&found, &availability)) != Some(&results[0])
            })
            .expect("a key that selects another command");
        let row = "palette-command-0";
        assert!(cx.debug_bounds(row).is_some(), "the selected row is drawn");
        if height < 400. {
            assert!(
                cx.debug_bounds("palette-command-1").is_none(),
                "the list draws its first row alone"
            );
        }
        let centre = cx
            .debug_bounds("command-palette-results")
            .expect("the list")
            .center();
        crate::tags::tests::scroll_down(
            cx,
            centre,
            gpui::ScrollDelta::Pixels(point(px(0.), px(-600.))),
        );
        heard.frame(cx);
        assert!(
            cx.debug_bounds(row).is_none(),
            "the wheel takes the selected row out of the list"
        );
        heard.wait(cx, 1000);
        heard.take();
        #[cfg(target_os = "linux")]
        {
            heard.take_listed();
            heard.take_orca();
        }
        crate::tags::tests::scroll_down(
            cx,
            centre,
            gpui::ScrollDelta::Pixels(point(px(0.), px(600.))),
        );
        heard.frame(cx);
        assert!(cx.debug_bounds(row).is_some(), "and brings it back");
        #[cfg(target_os = "linux")]
        assert_eq!(
            heard.take_listed(),
            std::slice::from_ref(&first),
            "the adapter reports the row's return as a change of the list's selection"
        );
        // A key that selects another command 50 ms later.
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(50));
        cx.simulate_input(key);
        heard.frame(cx);
        heard.wait(cx, 2000);
        let found = matches(key);
        let whole = reading_and_row(key, first_available(&found, &availability), &availability).0;
        assert_eq!(
            heard.take(),
            std::slice::from_ref(&whole),
            "the rest announces the command with its place"
        );
        #[cfg(target_os = "linux")]
        assert_eq!(
            heard.take_orca(),
            [first, whole],
            "Orca speaks the returned row, drops the key's change 50 ms after it, and speaks the \
             status's reading"
        );
    }

    /// A search that takes away the command Orca last spoke leaves Orca
    /// nothing to say but the command each move reaches: the row it left
    /// stays in libatspi's cache and answers the list as its parent (the
    /// vendored AT-SPI adapter's patches), so Orca takes it as alive, finds
    /// the list they share and reads no window, dialog or list before the
    /// command, as it did in Keyboard Shortcuts once a search took away its
    /// row (QA-94).
    #[cfg(target_os = "linux")]
    #[gpui::test]
    fn a_search_that_takes_the_spoken_command_away_leaves_moves_bare(cx: &mut TestAppContext) {
        let (_app, cx) = hub(cx);
        let mut heard = Heard::new(cx);
        heard.locus = Some(None);
        cx.simulate_keystrokes("down");
        heard.frame(cx);
        let spoken = heard.take_listed();
        assert_eq!(
            heard.take_orca(),
            spoken,
            "Down speaks the command it reaches"
        );
        heard.wait(cx, 1000);
        let row = spoken.first().expect("Down selects a command");
        assert!(
            !matches("go")
                .iter()
                .any(|&command| COMMANDS[command].label == row.as_str()),
            "\"go\" takes away {row:?}"
        );
        for key in ["g", "o"] {
            cx.simulate_input(key);
            heard.frame(cx);
            heard.wait(cx, 60);
        }
        heard.wait(cx, 2000);
        heard.take();
        heard.take_listed();
        let typed = heard.take_orca();
        assert!(
            !typed.iter().any(|said| said == "<context>"),
            "nothing of the window, the dialog or the list while typing: {typed:?}"
        );
        cx.simulate_keystrokes("down");
        heard.frame(cx);
        let listed = heard.take_listed();
        assert_eq!(listed.len(), 1, "Down selects one command: {listed:?}");
        assert_eq!(
            heard.take_orca(),
            listed,
            "only the command Down reaches, with nothing before it"
        );
        cx.simulate_keystrokes("escape");
        heard.frame(cx);
    }

    /// Typing "go" into the palette's query 60 ms a key, as steady typing
    /// does, makes one announcement, 500 ms after the last key
    /// ([`shortcuts::COUNT_REST`]) and not at 499 ms, of the reading the
    /// query rests on, its first available command with its place, and
    /// nothing after it; on Linux Orca speaks that reading last, the command
    /// included though the list speaks its selection there: Orca drops the
    /// list's change of selection that "o" makes 60 ms after the one before
    /// it ([`Listed::spoken()`]), so a reading of the place alone would leave
    /// the command unheard. Each key's
    /// reading was announced at once, and Orca 51.1, whose spam filter drops
    /// an event of a type the application sent less than 100 ms before,
    /// spoke the reading for "g" and dropped the one for "go", sent 51 ms
    /// after it, so the last reading heard was stale (QA-94). Closing the
    /// palette while its query rests drops the rest, and nothing is said.
    #[gpui::test]
    fn a_burst_of_keys_announces_once_the_command_it_rests_on(cx: &mut TestAppContext) {
        let (app, cx) = hub(cx);
        let mut heard = Heard::new(cx);
        let availability = cx.update(|window, cx| app.read(cx).palette_availability(window, cx));
        let reading = |query: &str| {
            let first = first_available(&matches(query), &availability);
            reading_and_row(query, first, &availability).0
        };
        let settled = reading("go");
        assert_ne!(reading("g"), settled, "\"g\" selects another command");
        cx.simulate_input("g");
        heard.frame(cx);
        heard.wait(cx, 60);
        cx.simulate_input("o");
        heard.frame(cx);
        heard.wait(cx, 499);
        assert_eq!(
            heard.take(),
            Vec::<String>::new(),
            "nothing is announced while the query has rested under 500 ms"
        );
        heard.wait(cx, 1);
        assert_eq!(
            heard.take(),
            std::slice::from_ref(&settled),
            "one announcement: the reading the query rests on"
        );
        heard.wait(cx, 2000);
        assert_eq!(heard.take(), Vec::<String>::new(), "and nothing after it");
        #[cfg(target_os = "linux")]
        {
            let orca = heard.take_orca();
            assert_eq!(
                orca.last(),
                Some(&settled),
                "Orca speaks the reading the query rests on, last: {orca:?}"
            );
            assert!(
                !orca.contains(&reading("g")),
                "and no reading of a query the person typed past: {orca:?}"
            );
        }

        let palette = OPENED_PALETTE
            .with_borrow(|opened| opened.as_ref().and_then(WeakEntity::upgrade))
            .expect("the open palette");
        cx.simulate_input("x");
        heard.wait(cx, 100);
        assert!(
            cx.update(|_, cx| palette.read(cx).settling.is_some()),
            "the query rests"
        );
        cx.simulate_keystrokes("escape");
        heard.frame(cx);
        assert!(
            !cx.update(|window, cx| window.has_active_dialog(cx)),
            "Escape closes the palette"
        );
        // Held here past its close, the palette no longer waits for the rest.
        assert!(
            cx.update(|_, cx| palette.read(cx).settling.is_none()),
            "closing drops the query's rest"
        );
        drop(palette);
        heard.wait(cx, 2000);
        assert_eq!(
            heard.take(),
            Vec::<String>::new(),
            "a query whose rest the closing cut short says nothing"
        );
    }

    /// After Down reaches a command that a running write makes wait, the
    /// write's start, a single change of context, changes the command's
    /// reading, which is heard once, once the context has rested for 500 ms
    /// ([`shortcuts::COUNT_REST`]) and not at 499 ms; the write's end
    /// changes it back, heard once the same way. Where the selected row's
    /// name carries a change of context ([`ROW_CARRIES_CONTEXT`], Linux),
    /// the row is renamed once at each rest, which the AT-SPI adapter
    /// reports and Orca speaks of the list's selected item, and the status
    /// announces neither (QA-96); elsewhere the row takes each reading as the
    /// context changes, and the status announces each once, politely, even
    /// after a move it took quietly. The status stayed quiet
    /// after a move where the list speaks it, so a reason appearing or
    /// going as a Fetch ran went unheard; announced at once, a change of
    /// context followed by another lost the second to Orca 51.1's spam
    /// filter (QA-95,
    /// [`a_writes_end_and_its_reload_are_heard_once_as_the_reading_they_end_on`]).
    #[gpui::test]
    fn a_context_change_after_a_move_is_heard(cx: &mut TestAppContext) {
        let (app, cx) = hub(cx);
        let mut heard = Heard::new(cx);
        let availability = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| app.read(cx).palette_availability(window, cx))
        };
        let fetching = |cx: &mut VisualTestContext, busy: Option<&'static str>| {
            app.update(cx, |app, cx| {
                app.operation_busy = busy;
                cx.notify();
            });
        };
        let idle = availability(cx);
        let mut busy = idle.clone();
        busy.busy = Some("Fetching…");
        let results = matches("");
        let at = (1..results.len())
            .find(|&at| {
                COMMANDS[results[at]].id.reason(&idle) != COMMANDS[results[at]].id.reason(&busy)
            })
            .expect("a running write makes a command wait");
        for _ in 0..at {
            heard.step(cx, "down");
        }
        let (quiet, quiet_row) = reading_and_row("", at, &idle);
        #[cfg(target_os = "linux")]
        let command = COMMANDS[results[at]].label;
        assert_eq!(
            heard.named.as_deref(),
            Some(quiet.as_str()),
            "Down reaches it"
        );
        assert_eq!(
            heard.row_name(),
            Some(quiet_row.as_str()),
            "and selects its row"
        );
        if shortcuts::LIST_SPEAKS_SELECTION {
            assert_eq!(
                heard.take(),
                Vec::<String>::new(),
                "the moves are the list's"
            );
        } else {
            heard.take();
        }
        heard.take_renamed();
        #[cfg(target_os = "linux")]
        {
            heard.take_orca();
            heard.take_listed();
            heard.take_items_renamed(command);
        }
        // Each change is heard once, at its rest: as the selected row's
        // rename where it carries the context, otherwise as the status's
        // announcement.
        let rests_on =
            |cx: &mut VisualTestContext, heard: &mut Heard, had: &str, ends: (&str, &str)| {
                let (reading, row) = ends;
                // Where the row does not carry the change (macOS), its name
                // took the live reading as the context changed.
                #[cfg(not(target_os = "linux"))]
                assert_eq!(
                    heard.take_renamed(),
                    [row],
                    "the change renames the row at once, to {row:?}"
                );
                heard.wait(cx, 499);
                assert_eq!(
                    heard.take(),
                    Vec::<String>::new(),
                    "{reading:?} is not announced before the context has rested 500 ms"
                );
                let named = if ROW_CARRIES_CONTEXT { had } else { row };
                assert_eq!(
                    heard.row_name(),
                    Some(named),
                    "before the rest, the row is named {named:?}"
                );
                heard.wait(cx, 1);
                assert_eq!(heard.named.as_deref(), Some(reading), "the status reads it");
                if ROW_CARRIES_CONTEXT {
                    assert_eq!(
                        heard.take_renamed(),
                        [row],
                        "the rest renames the row once, to {row:?}"
                    );
                    assert_eq!(
                        heard.take(),
                        Vec::<String>::new(),
                        "and the status announces none of it"
                    );
                } else {
                    assert_eq!(
                        heard.take(),
                        [reading],
                        "the status announces {reading:?} once it rests, once"
                    );
                    assert_eq!(
                        heard.take_renamed(),
                        Vec::<String>::new(),
                        "and the rest renames the row no more"
                    );
                }
                #[cfg(target_os = "linux")]
                {
                    assert_eq!(
                        heard.take_items_renamed(command),
                        [row],
                        "the AT-SPI adapter reports the row renamed once, to {row:?}"
                    );
                    assert_eq!(
                        heard.take_orca(),
                        Vec::<String>::new(),
                        "and no announcement nor change of selection"
                    );
                }
            };
        fetching(cx, Some("Fetching…"));
        heard.frame(cx);
        let (waiting, waiting_row) = reading_and_row("", at, &availability(cx));
        assert_ne!(waiting, quiet, "the write changes the command's reading");
        rests_on(
            cx,
            &mut heard,
            quiet_row.as_str(),
            (waiting.as_str(), waiting_row.as_str()),
        );
        fetching(cx, None);
        heard.frame(cx);
        rests_on(
            cx,
            &mut heard,
            waiting_row.as_str(),
            (quiet.as_str(), quiet_row.as_str()),
        );
        heard.wait(cx, 2000);
        assert_eq!(heard.take(), Vec::<String>::new(), "and nothing after it");
        assert_eq!(heard.take_renamed(), Vec::<String>::new(), "nor any rename");
        #[cfg(target_os = "linux")]
        assert_eq!(
            heard.take_items_renamed(command),
            Vec::<String>::new(),
            "that the adapter reports"
        );
    }

    /// QA-95 and QA-96: with the palette on Browse stashes… while a Fetch
    /// runs, the Fetch's end changes the command's reading to wait for the
    /// file list to refresh, and the reload's end 40 ms later makes it
    /// available. The two are heard once, 500 ms after the reload's end
    /// ([`shortcuts::COUNT_REST`]) and not at 499 ms, as the command
    /// available, and nothing after it. Where the selected row's name
    /// carries a change of context ([`ROW_CARRIES_CONTEXT`], Linux), that
    /// name keeps the reading it had until then and takes the final one in
    /// one rename, the one the AT-SPI adapter reports, and the status
    /// announces nothing: renamed at each change, Orca 51.1 spoke both
    /// renames of the selected row, 57 ms apart, the transient "Wait for
    /// the file list to refresh" first, and then the status's announcement
    /// of the final reading a third time (QA-96). Elsewhere the row's name
    /// follows each change at once, and the status announces the command
    /// available with its place, once: announced at
    /// each change of context, Orca 51.1's spam filter, which drops an event
    /// of a type the application sent less than 100 ms before, dropped the
    /// second, so the command becoming available was never heard (QA-95).
    #[gpui::test]
    fn a_writes_end_and_its_reload_are_heard_once_as_the_reading_they_end_on(
        cx: &mut TestAppContext,
    ) {
        use crate::tags::tests::{tagged_repository, window};
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        let (app, cx) = window(cx, &repo);
        cx.simulate_resize(size(px(1200.), px(800.)));
        let availability = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| app.read(cx).palette_availability(window, cx))
        };
        // The Fetch is held as the palette opens and finds Browse stashes….
        app.update(cx, |app, cx| {
            app.operation_busy = Some("Fetching…");
            cx.notify();
        });
        cx.update(|window, cx| app.update(cx, |app, cx| app.open_command_palette(window, cx)));
        let mut heard = Heard::new(cx);
        let query = "bro";
        cx.simulate_input(query);
        heard.wait(cx, 2000);
        let at = matches(query)
            .iter()
            .position(|&index| COMMANDS[index].id == CommandId::Stashes)
            .expect("\"bro\" finds Browse stashes…");
        let palette = OPENED_PALETTE
            .with_borrow(|opened| opened.as_ref().and_then(WeakEntity::upgrade))
            .expect("the open palette");
        let selected = cx.update(|_, cx| palette.read(cx).selection.index);
        for _ in selected..at {
            heard.step(cx, "down");
        }
        assert_eq!(
            cx.update(|_, cx| palette.read(cx).selection.index),
            at,
            "Down reaches Browse stashes…"
        );
        drop(palette);
        let (fetching, fetching_row) = reading_and_row(query, at, &availability(cx));
        assert!(
            fetching.ends_with(crate::workspace::BUSY_REASON),
            "while the Fetch runs, Browse stashes… waits for it: {fetching:?}"
        );
        assert_eq!(
            heard.row_name(),
            Some(fetching_row.as_str()),
            "and its row says so"
        );
        heard.take();
        heard.take_renamed();
        #[cfg(target_os = "linux")]
        {
            heard.take_orca();
            heard.take_listed();
            heard.take_items_renamed("Browse stashes…");
        }

        // The Fetch ends and its reload starts.
        app.update(cx, |app, cx| {
            app.operation_busy = None;
            app.status_task = Some(Task::ready(()));
            app.status_after_write = Some(app.work_generation);
            cx.notify();
        });
        heard.frame(cx);
        let (reloading, reloading_row) = reading_and_row(query, at, &availability(cx));
        assert!(
            reloading.ends_with(crate::workspace::REFRESHING_ROWS_REASON),
            "through the reload, Browse stashes… waits for it: {reloading:?}"
        );
        // Where the row does not carry the change (macOS), its name follows
        // the live context at once.
        #[cfg(not(target_os = "linux"))]
        assert_eq!(
            heard.take_renamed(),
            std::slice::from_ref(&reloading_row),
            "the Fetch's end renames the row at once, to wait for the reload"
        );
        // The reload ends 40 ms later.
        heard.wait(cx, 40);
        app.update(cx, |app, cx| {
            app.status_task = None;
            app.status_after_write = None;
            cx.notify();
        });
        heard.frame(cx);
        let (available, available_row) = reading_and_row(query, at, &availability(cx));
        assert_eq!(
            available,
            format!("Browse stashes… · {} of {}", at + 1, matches(query).len()),
            "the reload's end makes Browse stashes… available"
        );
        #[cfg(not(target_os = "linux"))]
        assert_eq!(
            heard.take_renamed(),
            std::slice::from_ref(&available_row),
            "and the reload's end renames it at once, to the command available"
        );
        heard.wait(cx, 499);
        assert_eq!(
            heard.take(),
            Vec::<String>::new(),
            "nothing is announced while the context has rested under 500 ms"
        );
        if ROW_CARRIES_CONTEXT {
            assert_eq!(
                heard.take_renamed(),
                Vec::<String>::new(),
                "the row is renamed to none while the context has rested under 500 ms, \
                 {reloading_row:?} included"
            );
            assert_eq!(
                heard.row_name(),
                Some(fetching_row.as_str()),
                "and keeps the reading it had"
            );
        }
        heard.wait(cx, 1);
        if ROW_CARRIES_CONTEXT {
            assert_eq!(
                heard.take_renamed(),
                std::slice::from_ref(&available_row),
                "one rename: the command available"
            );
            assert_eq!(
                heard.take(),
                Vec::<String>::new(),
                "and the status announces none of it"
            );
            assert_eq!(
                heard.named.as_deref(),
                Some(available.as_str()),
                "which it takes quietly"
            );
        } else {
            assert_eq!(
                heard.take(),
                std::slice::from_ref(&available),
                "one announcement: the command available"
            );
            assert_eq!(heard.row_name(), Some(available_row.as_str()));
        }
        #[cfg(target_os = "linux")]
        {
            assert_eq!(
                heard.take_items_renamed("Browse stashes…"),
                std::slice::from_ref(&available_row),
                "the AT-SPI adapter reports one rename of the row, to the command available"
            );
            assert_eq!(
                heard.take_orca(),
                Vec::<String>::new(),
                "and no announcement nor change of selection"
            );
        }
        heard.wait(cx, 2000);
        assert_eq!(heard.take(), Vec::<String>::new(), "and nothing after it");
        assert_eq!(heard.take_renamed(), Vec::<String>::new(), "nor any rename");
        #[cfg(target_os = "linux")]
        assert_eq!(
            heard.take_items_renamed("Browse stashes…"),
            Vec::<String>::new(),
            "that the adapter reports"
        );
        cx.simulate_keystrokes("escape");
        crate::tags::tests::draw(cx);
    }

    /// A change of context during the query's rest, as a Fetch starts
    /// 300 ms after "go" is typed and makes its command wait, restarts the
    /// one rest the query and the context share: nothing is heard at the
    /// query's 500 ms nor 499 ms after the change, and then the reading both
    /// end on is heard once, the command waiting, and nothing after it: the
    /// status announces it with its place, on every platform. Where the
    /// selected row's name carries a change of context
    /// ([`ROW_CARRIES_CONTEXT`], Linux), the row keeps the name the query
    /// selected it with until the rest and is then renamed once, to the
    /// command waiting, beside the status's announcement, which the query's
    /// change makes ([`Palette::queried`]): taken quietly at a rest that
    /// renamed the row, a query typed as a Fetch ended was heard as nothing
    /// where Orca had dropped the list's change of selection to the row and
    /// so ignored its rename (QA-97). Elsewhere the row's name takes the
    /// command waiting as the Fetch starts.
    #[gpui::test]
    fn a_context_change_while_the_query_rests_is_heard_once_as_the_final_reading(
        cx: &mut TestAppContext,
    ) {
        let (app, cx) = hub(cx);
        let mut heard = Heard::new(cx);
        let availability = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| app.read(cx).palette_availability(window, cx))
        };
        let idle = availability(cx);
        let query = "go";
        let at = first_available(&matches(query), &idle);
        let (typed, typed_row) = reading_and_row(query, at, &idle);
        cx.simulate_input(query);
        heard.frame(cx);
        heard.wait(cx, 300);
        assert_eq!(
            heard.row_name(),
            Some(typed_row.as_str()),
            "the query selects its command"
        );
        heard.take_renamed();
        #[cfg(target_os = "linux")]
        let command = COMMANDS[matches(query)[at]].label;
        #[cfg(target_os = "linux")]
        heard.take_items_renamed(command);
        app.update(cx, |app, cx| {
            app.operation_busy = Some("Fetching…");
            cx.notify();
        });
        heard.frame(cx);
        let (waiting, waiting_row) = reading_and_row(query, at, &availability(cx));
        assert_ne!(waiting, typed, "the Fetch makes the command wait");
        // Where the row does not carry the change (macOS), its name follows
        // the live context at once.
        #[cfg(not(target_os = "linux"))]
        assert_eq!(
            heard.take_renamed(),
            std::slice::from_ref(&waiting_row),
            "the Fetch renames the row at once, to the command waiting"
        );
        heard.wait(cx, 200);
        assert_eq!(
            heard.take(),
            Vec::<String>::new(),
            "the change of context restarts the query's rest"
        );
        heard.wait(cx, 299);
        assert_eq!(
            heard.take(),
            Vec::<String>::new(),
            "nothing is announced while the context has rested under 500 ms"
        );
        if ROW_CARRIES_CONTEXT {
            assert_eq!(
                heard.row_name(),
                Some(typed_row.as_str()),
                "the row keeps its name until the rest"
            );
        }
        heard.wait(cx, 1);
        assert_eq!(
            heard.named.as_deref(),
            Some(waiting.as_str()),
            "the status reads the reading the query and the context end on"
        );
        assert_eq!(
            heard.take(),
            std::slice::from_ref(&waiting),
            "one announcement: the reading the query and the context end on, \
             the query's change making the rest heard"
        );
        if ROW_CARRIES_CONTEXT {
            assert_eq!(
                heard.take_renamed(),
                std::slice::from_ref(&waiting_row),
                "beside one rename of the row, at the rest"
            );
        }
        #[cfg(target_os = "linux")]
        {
            assert_eq!(
                heard.take_items_renamed(command),
                std::slice::from_ref(&waiting_row),
                "which the AT-SPI adapter reports once"
            );
            let orca = heard.take_orca();
            assert_eq!(
                orca.last(),
                Some(&waiting),
                "Orca speaks the status's reading last: {orca:?}"
            );
            assert!(
                !orca.contains(&typed),
                "and nothing of the reading the Fetch replaced: {orca:?}"
            );
        }
        heard.wait(cx, 2000);
        assert_eq!(heard.take(), Vec::<String>::new(), "and nothing after it");
        assert_eq!(heard.take_renamed(), Vec::<String>::new(), "nor any rename");
    }

    /// QA-97: with the palette open while a Fetch runs, "bro" typed 60 ms a
    /// key selects Browse and manage tags…, which leads its results, every
    /// one of them waiting, and the Fetch's end 60 ms after the last key
    /// makes that command available within the query's rest; the reload's
    /// end 40 ms later changes only Browse stashes…. The one rest the query
    /// and the context share, 500 ms after the Fetch's end, announces the
    /// reading they end on, the command available with its place, once, on
    /// every platform, and nothing after it. Where the selected row's name
    /// carries a change of context ([`ROW_CARRIES_CONTEXT`], Linux), the row
    /// keeps the waiting name the query selected it with until the rest and
    /// is then renamed once, beside the announcement. With the status quiet
    /// at that rest, Orca 51.1 heard nothing of the query in 2 of 3 runs: it
    /// had dropped the list's change of selection to the row as one of a
    /// burst ("multiple instances in short time"), and ignored the row's
    /// rename as "not from the locus of focus". Elsewhere (macOS) the row's
    /// name takes the command available as the Fetch ends.
    #[gpui::test]
    fn a_query_resting_with_a_writes_end_on_its_command_is_announced(cx: &mut TestAppContext) {
        query_resting_with_a_writes_end(cx, 60);
    }

    /// As QA-97's, with "bro" typed 150 ms a key: where the list speaks its
    /// selection (Linux), Orca speaks the list's change of selection to
    /// Browse and manage tags…, waiting, as "r" makes it, and at the rest
    /// the row's rename says it is available and the status's announcement
    /// says only its place ("1 of 4"), what neither the row nor its rename
    /// says. Elsewhere (macOS) the status announces the whole reading.
    #[gpui::test]
    fn a_query_typed_slowly_resting_with_a_writes_end_announces_its_place(cx: &mut TestAppContext) {
        query_resting_with_a_writes_end(cx, 150);
    }

    /// "bro" typed `key` ms a key while a Fetch runs, the Fetch ending 60 ms
    /// after the last key and its reload 40 ms after that.
    fn query_resting_with_a_writes_end(cx: &mut TestAppContext, key: u64) {
        use crate::tags::tests::{tagged_repository, window};
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        let (app, cx) = window(cx, &repo);
        cx.simulate_resize(size(px(1200.), px(800.)));
        let availability = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| app.read(cx).palette_availability(window, cx))
        };
        // The Fetch is held as the palette opens.
        app.update(cx, |app, cx| {
            app.operation_busy = Some("Fetching…");
            cx.notify();
        });
        cx.update(|window, cx| app.update(cx, |app, cx| app.open_command_palette(window, cx)));
        let mut heard = Heard::new(cx);
        let query = "bro";
        let at = first_available(&matches(query), &availability(cx));
        assert_eq!(
            COMMANDS[matches(query)[at]].id,
            CommandId::Tags,
            "while the Fetch runs, {query:?} selects Browse and manage tags…"
        );
        let (waiting, waiting_row) = reading_and_row(query, at, &availability(cx));
        assert!(
            waiting.ends_with(crate::workspace::BUSY_REASON),
            "which waits for the Fetch: {waiting:?}"
        );
        for (typed, input) in ["b", "r", "o"].into_iter().enumerate() {
            if typed > 0 {
                heard.wait(cx, key);
            }
            cx.simulate_input(input);
            heard.frame(cx);
        }
        heard.wait(cx, 60);
        assert_eq!(
            heard.row_name(),
            Some(waiting_row.as_str()),
            "the query selects the command waiting"
        );
        // Typed slowly, the query's last change of selection is spoken where
        // the list speaks it, and the status says only the place.
        let said = |available: &str| {
            if key >= 150 && shortcuts::LIST_SPEAKS_SELECTION {
                place_of(query, at)
            } else {
                available.to_owned()
            }
        };
        assert_eq!(
            heard.take(),
            Vec::<String>::new(),
            "nothing is announced while the query rests"
        );
        heard.take_renamed();
        #[cfg(target_os = "linux")]
        heard.take_items_renamed("");

        // The Fetch ends and its reload starts.
        app.update(cx, |app, cx| {
            app.operation_busy = None;
            app.status_task = Some(Task::ready(()));
            app.status_after_write = Some(app.work_generation);
            cx.notify();
        });
        heard.frame(cx);
        let (available, available_row) = reading_and_row(query, at, &availability(cx));
        assert_eq!(
            available,
            format!(
                "Browse and manage tags… · {} of {}",
                at + 1,
                matches(query).len()
            ),
            "the Fetch's end makes Browse and manage tags… available"
        );
        // Where the row does not carry the change (macOS), its name follows
        // the live context at once.
        #[cfg(not(target_os = "linux"))]
        assert_eq!(
            heard.take_renamed(),
            std::slice::from_ref(&available_row),
            "the Fetch's end renames the row at once, to the command available"
        );
        // The reload ends 40 ms later and leaves the command's reading.
        heard.wait(cx, 40);
        app.update(cx, |app, cx| {
            app.status_task = None;
            app.status_after_write = None;
            cx.notify();
        });
        heard.frame(cx);
        assert_eq!(
            reading_and_row(query, at, &availability(cx)).0,
            available,
            "the reload's end leaves Browse and manage tags… available"
        );
        heard.wait(cx, 459);
        assert_eq!(
            heard.take(),
            Vec::<String>::new(),
            "nothing is announced while the query and the context have rested under 500 ms"
        );
        if ROW_CARRIES_CONTEXT {
            assert_eq!(
                heard.row_name(),
                Some(waiting_row.as_str()),
                "the row keeps the name the query selected it with until the rest"
            );
        }
        heard.wait(cx, 1);
        let said = said(&available);
        assert_eq!(
            heard.take(),
            std::slice::from_ref(&said),
            "one announcement: the reading the query and the context end on"
        );
        if ROW_CARRIES_CONTEXT {
            assert_eq!(
                heard.take_renamed(),
                std::slice::from_ref(&available_row),
                "beside one rename of the row, at the rest"
            );
        }
        #[cfg(target_os = "linux")]
        {
            assert_eq!(
                heard.take_items_renamed(COMMANDS[matches(query)[at]].label),
                std::slice::from_ref(&available_row),
                "which the AT-SPI adapter reports once"
            );
            let orca = heard.take_orca();
            if said == available {
                assert_eq!(
                    orca.last(),
                    Some(&available),
                    "Orca speaks the status's reading last: {orca:?}"
                );
            } else {
                assert!(
                    orca.ends_with(&[waiting_row, said]),
                    "Orca speaks the row the query selected, waiting, and after the row's rename \
                     the status's place: {orca:?}"
                );
            }
        }
        heard.wait(cx, 2000);
        assert_eq!(heard.take(), Vec::<String>::new(), "and nothing after it");
        assert_eq!(heard.take_renamed(), Vec::<String>::new(), "nor any rename");
        cx.simulate_keystrokes("escape");
        crate::tags::tests::draw(cx);
    }

    /// A row of the whole list after its first, by its place, whose reading
    /// a running write leaves as it is or, where it `changes` it, changes
    /// that of the row after it too.
    fn row_a_write(changes: bool, idle: &Availability) -> usize {
        let mut busy = idle.clone();
        busy.busy = Some("Fetching…");
        let results = matches("");
        let changed = |at: usize| {
            let id = COMMANDS[results[at]].id;
            id.reason(idle) != id.reason(&busy)
        };
        (1..results.len() - 1)
            .find(|&at| changed(at) == changes && (!changes || changed(at + 1)))
            .expect("such a row")
    }

    /// A change of context that leaves the selected command's reading as it
    /// was, while it renames other rows, renames the selected row at no
    /// time and announces nothing; nor does a change that the context undoes
    /// within the rest, as a Fetch starting and a second write's end 100 ms
    /// later would. Each rename of the selected row is spoken on Linux
    /// (QA-96), so one that came back to the reading heard was heard twice.
    /// Where the row's name does not carry a change of context (macOS), it
    /// follows the change and its undoing at once, and the status says
    /// nothing.
    #[gpui::test]
    fn a_context_change_that_leaves_the_selected_reading_renames_nothing(cx: &mut TestAppContext) {
        let (app, cx) = hub(cx);
        let mut heard = Heard::new(cx);
        let idle = cx.update(|window, cx| app.read(cx).palette_availability(window, cx));
        let fetching = |cx: &mut VisualTestContext, busy: Option<&'static str>| {
            app.update(cx, |app, cx| {
                app.operation_busy = busy;
                cx.notify();
            });
        };
        #[cfg(target_os = "linux")]
        let results = matches("");
        let flush = |heard: &mut Heard| {
            heard.take();
            heard.take_renamed();
            #[cfg(target_os = "linux")]
            {
                heard.take_orca();
                heard.take_listed();
                heard.take_items_renamed("");
            }
        };
        let unchanged = row_a_write(false, &idle);
        for _ in 0..unchanged {
            heard.step(cx, "down");
        }
        let named = reading_and_row("", unchanged, &idle);
        assert_eq!(heard.named.as_deref(), Some(named.0.as_str()));
        assert_eq!(heard.row_name(), Some(named.1.as_str()));
        flush(&mut heard);
        fetching(cx, Some("Fetching…"));
        heard.frame(cx);
        heard.wait(cx, 2000);
        assert_eq!(
            heard.row_name(),
            Some(named.1.as_str()),
            "the selected row reads as it did"
        );
        assert_eq!(
            heard.take_renamed(),
            Vec::<String>::new(),
            "a write that leaves its reading renames it at no time"
        );
        assert_eq!(heard.take(), Vec::<String>::new(), "nor announces anything");
        #[cfg(target_os = "linux")]
        {
            let renamed = std::mem::take(&mut heard.items_renamed);
            assert!(
                !renamed.is_empty(),
                "while it renames rows whose reading it changes"
            );
            assert!(
                !renamed
                    .iter()
                    .any(|name| shows(name, COMMANDS[results[unchanged]].label)),
                "the AT-SPI adapter reports the selected row renamed at no time: {renamed:?}"
            );
            assert_eq!(
                heard.take_orca(),
                Vec::<String>::new(),
                "and Orca hears nothing"
            );
        }

        // A change the context undoes within the rest.
        fetching(cx, None);
        heard.wait(cx, 2000);
        let changed = row_a_write(true, &idle);
        let key = if changed > unchanged { "down" } else { "up" };
        for _ in 0..changed.abs_diff(unchanged) {
            heard.step(cx, key);
        }
        let named = reading_and_row("", changed, &idle);
        assert_eq!(heard.named.as_deref(), Some(named.0.as_str()));
        assert_eq!(heard.row_name(), Some(named.1.as_str()));
        flush(&mut heard);
        fetching(cx, Some("Fetching…"));
        heard.frame(cx);
        // Where the row does not carry the change (macOS), its name follows
        // the live context at once, there and back.
        #[cfg(not(target_os = "linux"))]
        {
            let busy = cx.update(|window, cx| app.read(cx).palette_availability(window, cx));
            assert_eq!(
                heard.take_renamed(),
                [reading_and_row("", changed, &busy).1],
                "the Fetch renames the row at once"
            );
        }
        heard.wait(cx, 100);
        fetching(cx, None);
        heard.frame(cx);
        #[cfg(not(target_os = "linux"))]
        assert_eq!(
            heard.take_renamed(),
            std::slice::from_ref(&named.1),
            "and its undoing renames the row back at once"
        );
        heard.wait(cx, 2000);
        assert_eq!(heard.row_name(), Some(named.1.as_str()));
        if ROW_CARRIES_CONTEXT {
            assert_eq!(
                heard.take_renamed(),
                Vec::<String>::new(),
                "a change undone within the rest renames the selected row at no time"
            );
        }
        assert_eq!(heard.take(), Vec::<String>::new(), "and announces nothing");
        #[cfg(target_os = "linux")]
        assert_eq!(
            heard.take_items_renamed(COMMANDS[results[changed]].label),
            Vec::<String>::new(),
            "the AT-SPI adapter reports it renamed at no time"
        );
    }

    /// A move while a change of context rests reads the row it reaches at
    /// once, by its live reading, which on Linux the list's change of
    /// selection reports and Orca speaks. Where the selected row's name
    /// carries the change ([`ROW_CARRIES_CONTEXT`], Linux), the row it
    /// leaves keeps the name it held through the move's frame and takes its
    /// live reading at the rest, so the AT-SPI adapter reports the list's
    /// change of selection a frame before that row's rename, which Orca, no
    /// longer presenting the row, does not speak: the adapter reports a
    /// rename as it walks a frame's changes and the change of selection
    /// after them, so a row renamed as it was left was still the item Orca
    /// presented when its rename arrived. Elsewhere (macOS) the selected row
    /// takes the write's reading at once, as every row does. The rest
    /// announces nothing.
    #[gpui::test]
    fn a_move_during_the_rest_reads_the_live_reading_of_the_row_it_reaches(
        cx: &mut TestAppContext,
    ) {
        let (app, cx) = hub(cx);
        let mut heard = Heard::new(cx);
        let availability = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| app.read(cx).palette_availability(window, cx))
        };
        let idle = availability(cx);
        let results = matches("");
        let at = row_a_write(true, &idle);
        for _ in 0..at {
            heard.step(cx, "down");
        }
        let left = format!("palette-command-{}", results[at]);
        let row_named = |id: &str| {
            crate::native_accessibility::written::get(id)
                .and_then(|row| row.node.label().map(str::to_owned))
        };
        assert_eq!(
            heard.row_name(),
            Some(reading_and_row("", at, &idle).1.as_str())
        );
        heard.take();
        heard.take_renamed();
        #[cfg(target_os = "linux")]
        {
            heard.take_orca();
            heard.take_listed();
            heard.take_items_renamed("");
        }
        app.update(cx, |app, cx| {
            app.operation_busy = Some("Fetching…");
            cx.notify();
        });
        heard.frame(cx);
        heard.wait(cx, 200);
        let busy = availability(cx);
        if ROW_CARRIES_CONTEXT {
            assert_eq!(
                heard.row_name(),
                Some(reading_and_row("", at, &idle).1.as_str()),
                "the change of context rests"
            );
        }
        // Where the row does not carry the change (macOS), its name took the
        // write's reading as it began.
        #[cfg(not(target_os = "linux"))]
        assert_eq!(
            heard.take_renamed(),
            [reading_and_row("", at, &busy).1],
            "the write renames the selected row at once"
        );
        // The rows it does not hold, the one Down reaches among them, took
        // the write's readings at once.
        #[cfg(target_os = "linux")]
        assert_eq!(
            heard.take_items_renamed(COMMANDS[results[at]].label),
            Vec::<String>::new(),
            "the selected row is held"
        );
        cx.simulate_keystrokes("down");
        heard.frame(cx);
        let (reached, reached_row) = reading_and_row("", at + 1, &busy);
        let (left_held, left_row) = (
            reading_and_row("", at, &idle).1,
            reading_and_row("", at, &busy).1,
        );
        assert_ne!(
            reached_row,
            reading_and_row("", at + 1, &idle).1,
            "the write changes the reading of the row Down reaches"
        );
        #[cfg(target_os = "linux")]
        {
            assert_eq!(
                heard.take_listed(),
                std::slice::from_ref(&reached_row),
                "the AT-SPI adapter reports the list's selection changed, and Orca speaks the \
                 row's live reading"
            );
            let renamed = std::mem::take(&mut heard.items_renamed);
            assert!(
                !renamed.iter().any(|name| {
                    shows(name, COMMANDS[results[at]].label)
                        || shows(name, COMMANDS[results[at + 1]].label)
                }),
                "and renames neither the row left nor the row reached in that frame, so the \
                 change of selection comes before any rename of the row left: {renamed:?}"
            );
        }
        assert_eq!(
            heard.row_name(),
            Some(reached_row.as_str()),
            "the row Down reaches reads its live reading at once"
        );
        assert_eq!(heard.named.as_deref(), Some(reached.as_str()));
        let named = if ROW_CARRIES_CONTEXT {
            &left_held
        } else {
            &left_row
        };
        assert_eq!(
            row_named(&left).as_ref(),
            Some(named),
            "the row it left still reads {named:?} in the move's frame"
        );
        let own = if shortcuts::LIST_SPEAKS_SELECTION {
            Vec::new()
        } else {
            vec![reached]
        };
        assert_eq!(
            heard.take(),
            own,
            "the move is the list's where it speaks it"
        );
        heard.wait(cx, 2000);
        assert_eq!(
            row_named(&left),
            Some(left_row.clone()),
            "the row left takes its live reading by the rest"
        );
        assert_eq!(heard.row_name(), Some(reached_row.as_str()));
        assert_eq!(
            heard.take(),
            Vec::<String>::new(),
            "the rest announces nothing"
        );
        assert_eq!(
            heard.take_renamed(),
            Vec::<String>::new(),
            "and renames nothing selected"
        );
        #[cfg(target_os = "linux")]
        {
            let renamed = std::mem::take(&mut heard.items_renamed);
            assert_eq!(
                renamed
                    .iter()
                    .filter(|name| shows(name, COMMANDS[results[at]].label))
                    .collect::<Vec<_>>(),
                [&left_row],
                "the AT-SPI adapter reports the row left renamed once, frames after the change \
                 of selection"
            );
            assert!(
                !renamed
                    .iter()
                    .any(|name| shows(name, COMMANDS[results[at + 1]].label)),
                "and the row reached renamed at no time: {renamed:?}"
            );
        }
    }

    /// A move back onto the row holding its name, before the change of
    /// context rests, reads that row's live reading in the frame that
    /// reports the list's change of selection, which Orca speaks, and the
    /// rest renames nothing more. Its rename from the held reading lands in
    /// that frame, ahead of the change of selection, while Orca still
    /// presents the row Up leaves, so it is not spoken; kept held, the row
    /// would be selected again with the reading the write had replaced and
    /// renamed while selected at the rest. Where the row's name does not
    /// carry a change of context (macOS), it took the write's reading as
    /// the write began, before Down left it.
    #[gpui::test]
    fn a_move_back_onto_the_held_row_reads_its_live_reading(cx: &mut TestAppContext) {
        let (app, cx) = hub(cx);
        let mut heard = Heard::new(cx);
        let availability = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| app.read(cx).palette_availability(window, cx))
        };
        let idle = availability(cx);
        #[cfg(target_os = "linux")]
        let results = matches("");
        let at = row_a_write(true, &idle);
        for _ in 0..at {
            cx.simulate_keystrokes("down");
            heard.frame(cx);
        }
        app.update(cx, |app, cx| {
            app.operation_busy = Some("Fetching…");
            cx.notify();
        });
        heard.frame(cx);
        heard.wait(cx, 100);
        cx.simulate_keystrokes("down");
        heard.frame(cx);
        heard.wait(cx, 50);
        let busy = availability(cx);
        let (back, back_row) = reading_and_row("", at, &busy);
        assert_ne!(
            back_row,
            reading_and_row("", at, &idle).1,
            "the write changes the held row's reading"
        );
        // Where the row does not carry the change (macOS), its name took the
        // write's reading as it began, before Down left it.
        #[cfg(not(target_os = "linux"))]
        assert_eq!(
            heard.take_renamed(),
            std::slice::from_ref(&back_row),
            "the write renames the selected row at once"
        );
        heard.take();
        heard.take_renamed();
        #[cfg(target_os = "linux")]
        {
            heard.take_listed();
            heard.take_orca();
            let renamed = std::mem::take(&mut heard.items_renamed);
            assert!(
                !renamed
                    .iter()
                    .any(|name| shows(name, COMMANDS[results[at]].label)),
                "the row Down left still holds its name: {renamed:?}"
            );
        }

        cx.simulate_keystrokes("up");
        heard.frame(cx);
        assert_eq!(
            heard.row_name(),
            Some(back_row.as_str()),
            "Up back onto the held row reads its live reading at once"
        );
        assert_eq!(heard.named.as_deref(), Some(back.as_str()));
        let own = if shortcuts::LIST_SPEAKS_SELECTION {
            Vec::new()
        } else {
            vec![back.clone()]
        };
        assert_eq!(
            heard.take(),
            own,
            "the move is the list's where it speaks it"
        );
        #[cfg(target_os = "linux")]
        assert_eq!(
            heard.take_listed(),
            std::slice::from_ref(&back_row),
            "the AT-SPI adapter reports the list's selection changed, and Orca speaks the row's \
             live reading"
        );
        heard.wait(cx, 2000);
        assert_eq!(heard.row_name(), Some(back_row.as_str()));
        // Up came 50 ms after Down, a change Orca drops as one of a burst:
        // where the list speaks the moves, the rest says the command Up
        // reached, whole.
        let again = if shortcuts::LIST_SPEAKS_SELECTION {
            vec![back]
        } else {
            Vec::new()
        };
        assert_eq!(
            heard.take(),
            again,
            "the rest announces only the command Up reached, where Orca may have missed it"
        );
        assert_eq!(
            heard.take_renamed(),
            Vec::<String>::new(),
            "and renames the row selected at no time"
        );
        #[cfg(target_os = "linux")]
        {
            let renamed = std::mem::take(&mut heard.items_renamed);
            assert_eq!(
                renamed
                    .iter()
                    .filter(|name| shows(name, COMMANDS[results[at]].label))
                    .collect::<Vec<_>>(),
                [&back_row],
                "the adapter reports the row renamed once, in the frame Up reached it"
            );
            assert!(
                !renamed
                    .iter()
                    .any(|name| shows(name, COMMANDS[results[at + 1]].label)),
                "and the row Up left renamed at no time: {renamed:?}"
            );
            assert_eq!(
                heard.take_orca(),
                again,
                "and Orca hears the status say it, and nothing more"
            );
        }
    }

    /// A query typed while a change of context to the selected command
    /// rests, whose rest selects another command, is announced at that rest
    /// as the query's rest always is, the command it selects with its place,
    /// once: the row left holding its name is renamed at the rest, no longer
    /// selected, so no rename carries the reading. Where the selected row's
    /// name carries a change of context ([`ROW_CARRIES_CONTEXT`], Linux), the
    /// row left is renamed at no time while selected; taking the rest as one
    /// that renamed the selected row, the status would say nothing of the
    /// command the query selected. Elsewhere (macOS) the row takes the
    /// write's reading as the write begins, while still selected.
    #[gpui::test]
    fn a_query_that_selects_another_command_during_the_rest_is_announced(cx: &mut TestAppContext) {
        let (app, cx) = hub(cx);
        let mut heard = Heard::new(cx);
        let availability = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| app.read(cx).palette_availability(window, cx))
        };
        let idle = availability(cx);
        let mut busy = idle.clone();
        busy.busy = Some("Fetching…");
        let held = matches("")[row_a_write(true, &idle)];
        // A query that keeps the held command among its first results,
        // where the list draws its row, and whose first command the write
        // leaves available is another: a word of the held command's label.
        let label = COMMANDS[held].label.to_lowercase();
        let (query, selected) = label
            .split_whitespace()
            .find_map(|query| {
                let results = matches(query);
                let at = first_available(&results, &busy);
                (results.iter().position(|&command| command == held)? < 4
                    && results[at] != held
                    && COMMANDS[results[at]].id.reason(&busy).is_none())
                .then_some((query, at))
            })
            .expect("a query that selects another command");
        let place = |query: &str| {
            matches(query)
                .iter()
                .position(|&command| command == held)
                .expect("the held command is among the query's results")
        };
        let (shown, place) = (place(query), place(""));
        for _ in 0..place {
            cx.simulate_keystrokes("down");
            heard.frame(cx);
        }
        assert_eq!(
            heard.row_name(),
            Some(reading_and_row("", place, &idle).1.as_str())
        );
        heard.take();
        heard.take_renamed();
        #[cfg(target_os = "linux")]
        {
            heard.take_listed();
            heard.take_orca();
            heard.take_items_renamed("");
        }
        app.update(cx, |app, cx| {
            app.operation_busy = Some("Fetching…");
            cx.notify();
        });
        heard.frame(cx);
        heard.wait(cx, 100);
        // Where the row does not carry the change (macOS), its name took the
        // write's reading as it began.
        #[cfg(not(target_os = "linux"))]
        assert_eq!(
            heard.take_renamed(),
            [reading_and_row("", place, &availability(cx)).1],
            "the write renames the selected row at once"
        );
        cx.simulate_input(query);
        heard.frame(cx);
        assert!(
            cx.debug_bounds(format!("palette-command-{shown}").leak())
                .is_some(),
            "{query:?}'s list draws the held command's row"
        );
        let reading = reading_and_row(query, selected, &availability(cx)).0;
        #[cfg(target_os = "linux")]
        let renamed_to = reading_and_row(query, shown, &availability(cx)).1;
        heard.wait(cx, 499);
        assert_eq!(
            heard.take(),
            Vec::<String>::new(),
            "nothing is announced before the query has rested 500 ms"
        );
        heard.wait(cx, 1);
        assert_eq!(
            heard.take(),
            std::slice::from_ref(&reading),
            "the query's rest announces the command it selects, once"
        );
        heard.wait(cx, 2000);
        assert_eq!(heard.take(), Vec::<String>::new(), "and nothing after it");
        if ROW_CARRIES_CONTEXT {
            assert_eq!(
                heard.take_renamed(),
                Vec::<String>::new(),
                "no row is renamed while selected"
            );
        }
        #[cfg(target_os = "linux")]
        {
            let orca = heard.take_orca();
            assert_eq!(
                orca.last(),
                Some(&reading),
                "Orca speaks the query's reading last: {orca:?}"
            );
            assert_eq!(
                heard.take_items_renamed(COMMANDS[held].label),
                [renamed_to],
                "the row left is renamed once, at the rest, no longer selected"
            );
        }
    }

    /// How a held key's repeats reach the window after its first press.
    #[derive(Clone, Copy, Debug)]
    enum Repeats {
        /// Marked held, as macOS and Wayland send them.
        Held,
        /// Fresh presses with no release between, as X11 sends them.
        Fresh,
        /// A release and a press together, as an input method on Wayland
        /// (fcitx5 on Omarchy) sends each repeat while a text field is
        /// focused.
        InputMethod,
    }

    fn enter_down(cx: &mut VisualTestContext, is_held: bool) {
        cx.update(|window, cx| {
            window.dispatch_event(
                gpui_kit::PlatformInput::KeyDown(gpui_kit::KeyDownEvent {
                    keystroke: gpui_kit::Keystroke::parse("enter").unwrap(),
                    is_held,
                    prefer_character_input: false,
                }),
                cx,
            );
        });
    }

    fn enter_up(cx: &mut VisualTestContext) {
        cx.update(|window, cx| {
            window.dispatch_event(
                gpui_kit::PlatformInput::KeyUp(gpui_kit::KeyUpEvent {
                    keystroke: gpui_kit::Keystroke::parse("enter").unwrap(),
                }),
                cx,
            );
        });
    }

    /// Three repeats of a held Return, as `repeats` arrive, each followed
    /// by the frames drawn before the next.
    fn repeat_enter(cx: &mut VisualTestContext, repeats: Repeats) {
        for _ in 0..3 {
            match repeats {
                Repeats::Held => enter_down(cx, true),
                Repeats::Fresh => enter_down(cx, false),
                Repeats::InputMethod => {
                    enter_up(cx);
                    enter_down(cx, false);
                }
            }
            crate::views::tests::draw(cx);
        }
    }

    /// Return held on a palette command that opens a dialog opens it once,
    /// and nothing takes the held key's repeats until it comes up: the
    /// dialog stays open with focus where it put it, nothing inside it acts
    /// and nothing behind it opens, however the platform sends the repeats.
    /// Then a fresh Return acts in the dialog as usual. In History, with
    /// focus on a commit's changed files, held on "Browse reflog and recover
    /// a commit…" under fcitx5, the first repeat closed the Reflog and the
    /// next opened Compare on the selected file (QA-105): the input method
    /// sends each repeat as a release and a press, and the release ended the
    /// press the Reflog waited out. Held on "Quick Open File…", any repeat
    /// reached Quick Open's query, which opened the highlighted file.
    #[gpui::test]
    async fn a_held_return_on_a_palette_command_opens_its_dialog_once(cx: &mut TestAppContext) {
        use crate::views::tests::{draw, fixture_git, history_script, history_window_from};
        use gpui_kit::component::WindowExt as _;
        let (fixture, app, cx) = history_window_from(cx, history_script(2, 3)).await;
        // Checked out, so Quick Open lists the worktree's tracked file and
        // the Reflog holds HEAD's entry.
        fixture_git(
            &fixture.path().join("narrow"),
            &["reset", "--hard", "--quiet"],
        );
        cx.update(|_, cx| {
            // A dialog otherwise slides in on a wall-clock animation.
            cx.set_reduce_motion(true);
            crate::shortcuts::bind_keys(cx);
        });
        let files = app.read_with(cx, |app, _| {
            assert!(!app.files.is_empty(), "the selected commit's changed files");
            app.file_focus.clone()
        });
        let compare = |app: &Entity<GitTurtle>, cx: &mut VisualTestContext| {
            app.read_with(cx, |app, _| app.mode == WorkspaceMode::Compare)
        };
        let focused = |cx: &mut VisualTestContext| cx.update(|window, cx| window.focused(cx));

        for repeats in [Repeats::Held, Repeats::Fresh, Repeats::InputMethod] {
            for (query, command, title) in [
                ("reflog", CommandId::Reflog, "reflog-title"),
                ("Quick Open", CommandId::QuickOpen, "quick-open-title"),
            ] {
                let at = format!("{query:?}, repeats {repeats:?}");
                cx.update(|window, cx| window.focus(&files, cx));
                draw(cx);
                cx.update(|window, cx| {
                    app.update(cx, |app, cx| app.open_command_palette(window, cx))
                });
                draw(cx);
                cx.simulate_input(query);
                draw(cx);
                assert_eq!(
                    matches(query).first().map(|&index| COMMANDS[index].id),
                    Some(command),
                    "{at}: the highlighted command"
                );

                enter_down(cx, false);
                draw(cx);
                assert!(
                    cx.debug_bounds(title).is_some(),
                    "{at}: the press opens the dialog"
                );
                assert!(
                    cx.debug_bounds("palette-command-0").is_none(),
                    "{at}: the palette closed"
                );
                if command == CommandId::QuickOpen {
                    // Its paths land before the key repeats, as on a
                    // platform's repeat delay.
                    crate::revision_inspection::settle_quick_open(cx).await;
                    draw(cx);
                }
                let opened = focused(cx);
                assert!(
                    opened.is_some() && opened != Some(files.clone()),
                    "{at}: the dialog took focus"
                );

                repeat_enter(cx, repeats);
                assert!(
                    cx.debug_bounds(title).is_some(),
                    "{at}: the dialog stays open through the repeats"
                );
                assert_eq!(
                    focused(cx),
                    opened,
                    "{at}: focus stays where the dialog put it"
                );
                assert!(!compare(&app, cx), "{at}: nothing behind the dialog opens");

                enter_up(cx);
                draw(cx);
                assert!(
                    cx.debug_bounds(title).is_some(),
                    "{at}: the key-up leaves it open"
                );
                enter_down(cx, false);
                draw(cx);
                if command == CommandId::Reflog {
                    // Return in the Reflog's filter is the filter's own: it
                    // selects the first entry it matches and leaves the
                    // Reflog open (`reflog::ReflogBrowser::confirm_in_field`).
                    assert!(
                        cx.update(|window, cx| window.has_active_dialog(cx)),
                        "{at}: a fresh Return acts in the filter, the Reflog open"
                    );
                    enter_up(cx);
                    cx.simulate_keystrokes("escape");
                    draw(cx);
                    assert!(
                        !cx.update(|window, cx| window.has_active_dialog(cx)),
                        "{at}: Escape closes the Reflog"
                    );
                } else {
                    assert!(
                        !cx.update(|window, cx| window.has_active_dialog(cx)),
                        "{at}: a fresh Return acts in the dialog, which closes"
                    );
                    enter_up(cx);
                }
                draw(cx);
                if command == CommandId::QuickOpen {
                    assert!(compare(&app, cx), "{at}: Quick Open opened its file");
                    // Back returns to History's selected commit.
                    cx.simulate_keystrokes("escape");
                    draw(cx);
                }
                // The Reflog's Escape closed it, so History shows on.
                assert!(
                    app.read_with(cx, |app, _| app.mode == WorkspaceMode::History),
                    "{at}: History shows"
                );
            }
        }
    }

    /// A held Return on a palette command a write refuses runs it once per
    /// press, under X11 too: refused as the key goes down, the command does
    /// not run once the write ends during the hold, however the repeats
    /// arrive, and the palette stays open; after the key-up a new press
    /// runs it. The query's own `PressEnter`, which it sends for every Enter
    /// key-down, ran the command as well as the dialog's default action, so
    /// the first repeat after the write ended opened the Reflog.
    #[gpui::test]
    async fn a_held_return_runs_a_command_a_write_refused_once_per_press(cx: &mut TestAppContext) {
        use crate::views::tests::{draw, history_script, history_window_from};
        use gpui_kit::component::WindowExt as _;
        let (_fixture, app, cx) = history_window_from(cx, history_script(2, 3)).await;
        cx.update(|_, cx| {
            cx.set_reduce_motion(true);
            crate::shortcuts::bind_keys(cx);
        });
        let reflog = |cx: &mut VisualTestContext| cx.debug_bounds("reflog-title").is_some();
        let palette = |cx: &mut VisualTestContext| cx.debug_bounds("palette-command-0").is_some();
        let busy = |app: &Entity<GitTurtle>, cx: &mut VisualTestContext, busy: bool| {
            app.update(cx, |app, cx| {
                app.operation_busy = busy.then_some("Testing");
                cx.notify();
            });
            draw(cx);
        };
        for repeats in [Repeats::Held, Repeats::Fresh, Repeats::InputMethod] {
            let at = format!("repeats {repeats:?}");
            cx.update(|window, cx| app.update(cx, |app, cx| app.open_command_palette(window, cx)));
            draw(cx);
            cx.simulate_input("reflog");
            draw(cx);
            assert_eq!(
                matches("reflog").first().map(|&index| COMMANDS[index].id),
                Some(CommandId::Reflog),
                "{at}: the highlighted command"
            );
            // A write runs as the key goes down and ends during the hold.
            busy(&app, cx, true);
            enter_down(cx, false);
            draw(cx);
            assert!(
                palette(cx) && !reflog(cx),
                "{at}: the write refuses the command"
            );
            busy(&app, cx, false);
            repeat_enter(cx, repeats);
            assert!(
                !reflog(cx),
                "{at}: the held key runs nothing once the write ends"
            );
            assert!(palette(cx), "{at}: the palette stays open");
            enter_up(cx);
            draw(cx);
            enter_down(cx, false);
            draw(cx);
            assert!(reflog(cx), "{at}: a new press runs the command");
            enter_up(cx);
            cx.simulate_keystrokes("escape");
            draw(cx);
            assert!(
                !cx.update(|window, cx| window.has_active_dialog(cx)),
                "{at}: Escape closes the Reflog"
            );
        }
    }

    /// The command palette's query, a dialog's field, draws its caret in
    /// the frame that opens the palette on it, the one frame the opening
    /// draws, and in the first frame after Tab, a click or code focuses it
    /// (`caret_focus_tests::draws_its_caret_as_it_takes_focus`). The opening
    /// frame is the one drawn as the update that opens the palette ends:
    /// GPUI reports focus to the new query only once that update's effects
    /// have run, so a frame drawn inside the update reports none, and the
    /// caret it draws never starts blinking.
    #[gpui::test]
    async fn the_palette_s_query_draws_its_caret_as_it_takes_focus(cx: &mut TestAppContext) {
        use crate::caret_focus_tests::{draws_its_caret_as_it_takes_focus, painted_carets};
        use crate::views::tests::{draw, history_window};
        let (_fixture, app, cx) = history_window(cx).await;
        cx.update(|window, cx| {
            // A dialog otherwise slides in on a wall-clock animation.
            cx.set_reduce_motion(true);
            window.activate_window();
        });
        cx.run_until_parked();
        let frames = |cx: &mut VisualTestContext| app.read_with(cx, |app, _| app.draws.len());
        let before = frames(cx);
        cx.update(|window, cx| app.update(cx, |app, cx| app.open_command_palette(window, cx)));
        assert_eq!(frames(cx) - before, 1, "the opening draws one frame");
        assert_eq!(
            cx.update(|window, cx| painted_carets(window, cx)),
            1,
            "the frame that opens the palette draws its caret"
        );
        draw(cx);
        let query = cx.update(|_, cx| {
            OPENED_PALETTE
                .with_borrow(|opened| opened.as_ref().and_then(WeakEntity::upgrade))
                .expect("the open palette")
                .read(cx)
                .query
                .clone()
        });
        draws_its_caret_as_it_takes_focus(cx, "the command palette's query", &query);
    }

    #[gpui::test]
    async fn command_palette_dismisses_open_pointer_menu_and_restores_focus_behind_it(
        cx: &mut TestAppContext,
    ) {
        use crate::views::tests::{draw, history_window};
        let (_fixture, app, cx) = history_window(cx).await;
        let list_focus = app.read_with(cx, |app, _| app.focus.clone());
        cx.update(|window, cx| list_focus.focus(window, cx));
        draw(cx);
        // Right-click the first commit row to open a PointerMenu.
        let row = cx
            .debug_bounds("history-row-0")
            .expect("first history row bounds");
        cx.simulate_mouse_move(row.center(), None, gpui::Modifiers::default());
        cx.simulate_mouse_down(row.center(), MouseButton::Right, gpui::Modifiers::default());
        cx.simulate_mouse_up(row.center(), MouseButton::Right, gpui::Modifiers::default());
        draw(cx);
        draw(cx);
        assert!(
            cx.update(|window, cx| crate::native_accessibility::pointer_menu_return(window, cx))
                .is_some(),
            "right-click opens a PointerMenu holding focus"
        );
        let dismissed = crate::native_accessibility::tab_dismissals();
        cx.update(|window, cx| app.update(cx, |app, cx| app.open_command_palette(window, cx)));
        draw(cx);
        draw(cx);
        assert!(
            crate::native_accessibility::tab_dismissals() > dismissed,
            "opening Command Palette dismisses open context menus"
        );
        assert!(
            cx.update(|window, cx| window.has_active_dialog(cx)),
            "Command Palette stays open"
        );
        let query_focus = cx.update(|_, cx| {
            OPENED_PALETTE
                .with_borrow(|opened| opened.as_ref().and_then(WeakEntity::upgrade))
                .expect("open palette")
                .read(cx)
                .query
                .read(cx)
                .focus_handle(cx)
        });
        assert!(
            cx.update(|window, _| query_focus.is_focused(window)),
            "PointerMenu must not steal focus back from Command Palette"
        );
        cx.simulate_keystrokes("escape");
        draw(cx);
        assert!(
            !cx.update(|window, cx| window.has_active_dialog(cx)),
            "Escape closes Command Palette"
        );
        assert!(
            cx.update(|window, _| list_focus.is_focused(window)),
            "closing Command Palette returns focus to the list behind the dismissed menu"
        );
    }
}
