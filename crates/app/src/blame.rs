//! Transient attribution with retained comparison state and replaceable reads.

use crate::*;
use gitturtle_core::BlameTarget;
use gitturtle_history_ui::blame::Pending;
#[cfg(test)]
pub(crate) use gitturtle_history_ui::blame::{
    heading_drawn, line_history_label_drawn, reload_tooltip_drawn, source_scope_name,
    source_scope_tooltip,
};
use std::ops::{Deref, DerefMut};
use std::rc::Rc;

#[derive(Default)]
pub(super) struct State(pub(super) gitturtle_history_ui::blame::State);

impl Deref for State {
    type Target = gitturtle_history_ui::blame::State;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for State {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl State {
    pub(super) fn rescale_lists(&self, scales: settings::ListScales) {
        self.0.rescale_lists(scales.history);
    }
}

struct AppBlameHost(WeakEntity<GitTurtle>);

impl gitturtle_history_ui::host::BlameHost for AppBlameHost {
    fn close_blame(&self, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            this.close_blame(window, cx);
        });
    }

    fn reload_blame(&self, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            this.load_blame(window, cx);
        });
    }

    fn select_line(&self, index: usize, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            this.select_blame_line(index, window, cx);
        });
    }

    fn copy_line(&self, button: bool, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            this.copy_blame_line(button, window, cx);
        });
    }

    fn open_commit(&self, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            this.open_blame_commit(window, cx);
        });
    }

    fn load_line_history(&self, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            this.load_line_history(window, cx);
        });
    }

    fn toggle_note(&self, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            this.blame.note_open = !this.blame.note_open;
            cx.notify();
        });
    }

    fn full_date(&self, timestamp: i64) -> String {
        full_date(timestamp)
    }
}

impl GitTurtle {
    pub(super) fn open_blame(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != AppPage::Repository
            || self.operation_busy.is_some()
            || self.blame.is_visible()
        {
            return;
        }
        if self.blame.depth() >= 4 {
            self.error = Some(
                "Four attribution contexts are already open. Use Back before opening another."
                    .into(),
            );
            cx.notify();
            return;
        }
        let Some(repo_path) = self.repository.as_ref().map(|repo| repo.path().to_owned()) else {
            return;
        };
        let target = if self.mode == WorkspaceMode::Working {
            let Some(entry) = self
                .work_status
                .as_ref()
                .and_then(|status| status.entries.get(index))
            else {
                return;
            };
            BlameTarget::Working {
                path: entry.path.clone(),
            }
        } else if let Some(target) = self.file_history_blame_target() {
            target
        } else if self.revision_inspection.is_active() {
            let Some(target) = self.inspection_blame_target(index) else {
                self.error = Some("This file is absent on the selected comparison side. Choose its existing side for attribution.".into());
                cx.notify();
                return;
            };
            target
        } else {
            let Some(file) = self.files.get(index) else {
                return;
            };
            let oid = if let Some(range) = &self.history_range {
                if file.new_oid.is_some() {
                    range.after_oid.clone()
                } else {
                    range.before_oid.clone()
                }
            } else {
                let Some(commit) = self.selected_commit.and_then(|i| self.commits.get(i)) else {
                    return;
                };
                commit.oid.clone()
            };
            BlameTarget::Committed {
                oid,
                path: file.path().to_owned(),
            }
        };
        let previous = self
            .workspace
            .blame
            .target
            .is_some()
            .then(|| Box::new(std::mem::take(&mut self.workspace.blame.0)));
        self.blame = State(gitturtle_history_ui::blame::State {
            visible: true,
            // The lines are one Tab stop: GPUI ignores the `tab_stop` of the
            // div that tracks this handle, so the handle carries it.
            focus: Some(cx.focus_handle().tab_stop(true)),
            previous,
            repository: Some(repo_path),
            target: Some(target),
            return_context: Some(Rc::new((
                self.mode,
                self.pane,
                self.sidebar,
                self.inspection_opener(window, cx),
            ))),
            ..Default::default()
        });
        if self.mode == WorkspaceMode::History {
            self.mode = WorkspaceMode::Compare;
            self.sidebar = false;
        }
        self.pane = Pane::Files;
        if let Some(focus) = &self.blame.focus {
            window.focus(focus, cx);
        }
        self.load_blame(window, cx);
    }

    pub(super) fn close_blame(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.blame.is_visible() {
            return false;
        }
        self.invalidate_read();
        if let Some((mode, pane, sidebar, focus)) =
            self.blame.return_context.take().and_then(|ctx| {
                ctx.downcast_ref::<(WorkspaceMode, Pane, bool, Option<FocusHandle>)>()
                    .cloned()
            })
        {
            self.mode = mode;
            self.pane = pane;
            self.sidebar = sidebar;
            let focus = self.saved_focus(focus);
            if self.page == AppPage::Repository {
                let focus = focus.unwrap_or_else(|| self.take_mode_list());
                self.give_inspection_focus_back(focus, window, cx);
            } else if self.page_return_focus.is_some() && self.page_return_focus == self.blame.focus
            {
                self.page_return_focus = focus;
            }
        }
        self.blame = State(
            self.blame
                .previous
                .take()
                .map(|previous| *previous)
                .unwrap_or_default(),
        );
        if self.mode == WorkspaceMode::Compare && self.content.is_none() {
            self.read_selected_preview(window, cx);
        } else if self.page == AppPage::Repository
            && self.mode != WorkspaceMode::History
            && !self.blame.is_visible()
            && self.content.is_some()
        {
            self.prepare_editor(false, window, cx);
        }
        let owner = cx.entity().downgrade();
        window.on_next_frame(move |window, cx| {
            let _ = owner.update(cx, |this, cx| this.try_automatic_refresh(window, cx));
        });
        cx.notify();
        true
    }

    fn load_blame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(repo), Some(target)) = (self.repository.clone(), self.blame.target.clone())
        else {
            return;
        };
        if self.blame.repository.as_deref() != Some(repo.path()) {
            return;
        }
        self.release_text_review(cx);
        self.invalidate_read();
        let generation = self.generation;
        let repository = repo.path().to_owned();
        self.blame.pending = Some(Pending::Attribution);
        self.blame.error = None;
        self.blame.history = None;
        let response = self.worker.submit(Job::Blame {
            repo,
            target: target.clone(),
        });
        self.blame.task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = response.await.unwrap_or_else(|_| {
                Err(anyhow::anyhow!(
                    "Attribution was interrupted. Reload to try again."
                ))
            });
            let _ =
                this.update_in(cx, |this, _, cx| {
                    if this.generation != generation
                        || this.path.as_ref() != Some(&repository)
                        || !this
                            .blame
                            .accepts(&repository, &target, Pending::Attribution)
                    {
                        return;
                    }
                    this.blame.pending = None;
                    this.blame.task = None;
                    match result {
                        Ok(Output::Blame(data)) if data.target == target => {
                            this.blame.selected = if data.lines.is_empty() {
                                None
                            } else {
                                Some(this.blame.selected.unwrap_or(0).min(data.lines.len() - 1))
                            };
                            this.blame.data = Some(data);
                        }
                        Ok(_) => this.blame.error = Some(
                            "The attribution result did not match this file. Reload to try again."
                                .into(),
                        ),
                        Err(error) => this.blame.error = Some(format!("{error:#}")),
                    }
                    cx.notify();
                });
        }));
        cx.notify();
    }

    fn select_blame_line(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.blame.is_visible()
            || self
                .blame
                .data
                .as_ref()
                .is_none_or(|data| index >= data.lines.len())
        {
            return;
        }
        if matches!(self.blame.pending, Some(Pending::History(_))) {
            self.invalidate_read();
            self.blame.pending = None;
            self.blame.task = None;
        }
        self.blame.selected = Some(index);
        self.blame.history = None;
        self.blame.error = None;
        self.blame
            .scroll
            .scroll_to_item(index, ScrollStrategy::Center);
        if let Some(focus) = &self.blame.focus {
            window.focus(focus, cx);
        }
        cx.notify();
    }

    pub(super) fn move_blame_line(
        &mut self,
        direction: i32,
        edge: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.page != AppPage::Repository || !self.blame.owns_focus(window) {
            return false;
        }
        let count = self.blame.data.as_ref().map_or(0, |data| data.lines.len());
        if count > 0 {
            let index = if edge {
                if direction < 0 { 0 } else { count - 1 }
            } else {
                (self.blame.selected.unwrap_or(0) as i32 + direction).clamp(0, count as i32 - 1)
                    as usize
            };
            self.select_blame_line(index, window, cx);
        }
        true
    }

    /// Copies the selected line's text, confirmed on the Copy line button
    /// when `button` asked, or only announced for the list's Copy.
    pub(super) fn copy_blame_line(
        &self,
        button: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.blame.is_visible() {
            return false;
        }
        if let Some(line) = self
            .blame
            .selected
            .and_then(|index| self.blame.data.as_ref()?.lines.get(index))
        {
            let mark = button.then(|| self.blame.copy_line_mark());
            copy_feedback::copy(window, cx, mark, "line", line.text.clone());
        }
        true
    }

    pub(super) fn open_blame_commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(attribution) = self.blame.selected.and_then(|index| {
            self.blame
                .data
                .as_ref()?
                .lines
                .get(index)?
                .attribution
                .clone()
        }) else {
            return;
        };
        self.open_file_history_at(
            attribution.oid.clone(),
            attribution.path.clone(),
            window,
            cx,
        );
    }

    pub(super) fn load_line_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(repo), Some(target), Some(index)) = (
            self.repository.clone(),
            self.blame.target.clone(),
            self.blame.selected,
        ) else {
            return;
        };
        let Some(line) = self
            .blame
            .data
            .as_ref()
            .and_then(|data| data.lines.get(index))
        else {
            return;
        };
        let Some(attribution) = line.attribution.clone() else {
            return;
        };
        let line_number = line.original_line;
        let oid = attribution.oid.clone();
        let path = attribution.path.clone();
        self.invalidate_read();
        let generation = self.generation;
        let repository = repo.path().to_owned();
        self.blame.pending = Some(Pending::History(index));
        self.blame.error = None;
        self.blame.history = None;
        let response = self.worker.submit(Job::LineHistory {
            repo,
            oid: oid.clone(),
            path: path.clone(),
            line: line_number,
        });
        self.blame.task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = response.await.unwrap_or_else(|_| {
                Err(anyhow::anyhow!(
                    "Line history was interrupted. Select History of line to retry."
                ))
            });
            let _ = this.update_in(cx, |this, window, cx| {
                if this.generation != generation
                    || this.path.as_ref() != Some(&repository)
                    || this.blame.selected != Some(index)
                    || !this
                        .blame
                        .accepts(&repository, &target, Pending::History(index))
                {
                    return;
                }
                this.blame.pending = None;
                this.blame.task = None;
                match result {
                    Ok(Output::LineHistory(history))
                        if history.anchor == oid
                            && history.path == path
                            && history.line == line_number =>
                    {
                        let count = history.commits.len();
                        let changes = if count == 1 { "change" } else { "changes" };
                        copy_feedback::announce(
                            window,
                            cx,
                            format!("Line history ready · {count} line {changes}"),
                        );
                        this.blame.history = Some(history)
                    }
                    Ok(_) => {
                        copy_feedback::announce(window, cx, "Line history could not be read");
                        this.blame.error = Some(
                            "The returned line history did not match this selection. Retry the read."
                                .into(),
                        )
                    }
                    Err(error) => {
                        copy_feedback::announce(window, cx, "Line history could not be read");
                        this.blame.error = Some(format!("{error:#}"))
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Blame in a pane `pane` big, in the frame it is drawn.
    pub(super) fn render_blame(
        &self,
        pane: Size<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let host: Rc<dyn gitturtle_history_ui::host::BlameHost> =
            Rc::new(AppBlameHost(cx.entity().downgrade()));
        self.blame.render(
            pane,
            self.settings.density.history_row_height(),
            &self.focus_ring,
            host,
            window,
            cx,
        )
    }

    #[cfg(test)]
    pub(super) fn blame_source_scope(
        &self,
        source: &str,
        lineage: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Button {
        let host: Rc<dyn gitturtle_history_ui::host::BlameHost> =
            Rc::new(AppBlameHost(cx.entity().downgrade()));
        self.blame.blame_source_scope(source, lineage, host, window)
    }
}

/// Returns once the attribution `open_blame` started has landed and been
/// drawn. It is read on the app's reader, a thread `run_until_parked` cannot
/// wait for, so the test waits for that thread, which holds the test clock,
/// and then parks to handle the reply.
#[cfg(test)]
pub(crate) fn lands(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) {
    app.read_with(cx, |app, _| app.worker.wait_idle());
    crate::views::tests::draw(cx);
    assert!(
        app.read_with(cx, |app, _| app.blame.pending.is_none()
            && app.blame.task.is_none()),
        "the attribution lands"
    );
}

#[cfg(test)]
mod tests {
    /// Attribution opened over a Quick Open working-tree source, whose read
    /// it cancels, and closed, reads the source again as it was opened, by
    /// its tracked read and no comparison read: the file's working content
    /// shows. Read again as a comparison, the source asked for neither
    /// side's object, since its working side has none, and showed an empty
    /// file.
    #[gpui_kit::test]
    async fn closing_attribution_over_a_source_shows_its_content(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use crate::{Content, GitTurtle, WorkspaceMode};
        use gitturtle_core::{HistoryCancellation, PathScope};
        let (_fixture, app, cx) = crate::views::tests::history_window(cx).await;
        let path = app.read_with(cx, |app, _| app.path.clone().unwrap());
        crate::tags::tests::git(&path, &["reset", "--quiet", "--hard"]);
        std::fs::write(path.join("notes.txt"), "working notes\n").unwrap();
        crate::views::tests::settle(&app, cx).await;
        let reads = |app: &GitTurtle| (app.worker.previews(), app.worker.tracked_previews());
        let held = app.read_with(cx, |app, _| {
            app.worker.wait_idle();
            app.worker.hold()
        });
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                let repo = app.repository.clone().expect("a repository");
                let paths = repo
                    .search_tracked_paths(
                        &PathScope::Worktree,
                        "notes",
                        &HistoryCancellation::default(),
                    )
                    .expect("tracked paths");
                let entry = paths.entries.first().expect("the file").clone();
                app.show_tracked_file(paths.scope, entry, window, cx);
                assert_eq!(app.loading, Some("Reading tracked file…"));
                app.open_blame(0, window, cx);
                assert!(app.blame.is_visible());
            })
        });
        drop(held);
        crate::views::tests::settle(&app, cx).await;
        let (previews, tracked) = app.read_with(cx, |app, _| {
            assert!(app.content.is_none(), "the source's read was cancelled");
            reads(app)
        });
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                assert!(app.close_blame(window, cx));
                assert_eq!(app.loading, Some("Reading tracked file…"));
            })
        });
        crate::views::tests::settle(&app, cx).await;
        app.read_with(cx, |app, _| {
            assert_eq!(reads(app), (previews, tracked + 1), "by its tracked read");
            assert!(app.mode == WorkspaceMode::Compare && app.is_quick_source());
            assert!(
                matches!(
                    app.content.as_deref(),
                    Some(Content::Text { new, .. }) if new == "working notes\n"
                ),
                "its working content shows"
            );
        });
    }
}
