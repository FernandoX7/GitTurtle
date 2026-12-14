//! Native worktree manager; all reads run on a bounded serial worker and all
//! accepted mutations enter GitTurtle's existing operation executor.
use crate::*;
use gitturtle_core::{WorktreeCommand, WorktreeDetails, WriteCommand};
pub(crate) use gitturtle_projects_ui::worktrees::{
    GitWriteRequest, RemovalMode, WorktreeManager, WorktreesHost, open_worktree_created_dialog,
    open_worktree_manager_dialog,
};
#[cfg(test)]
use gitturtle_projects_ui::worktrees::{ROW_RING_CLEARANCE, TEXT_INSET, worktree_row};
use std::{
    path::{Path, PathBuf},
    rc::Rc,
};

mod removal_review;

#[derive(Default)]
pub(super) struct State {
    draft: Option<Entity<WorktreeManager>>,
}

struct AppWorktreesHost(WeakEntity<GitTurtle>);

impl WorktreesHost for AppWorktreesHost {
    fn refusal(&self, repo: &Path, cx: &App) -> (bool, bool) {
        crate::workspace::dialog_refusal(&self.0, Some(repo), cx)
    }

    fn can_act_on(&self, repo: &Path, cx: &App) -> bool {
        self.0.upgrade().is_some_and(|app| {
            let app = app.read(cx);
            app.path.as_deref() == Some(repo) && app.operation_busy.is_none()
        })
    }

    fn open_worktree(&self, path: PathBuf, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |owner, cx| {
            owner.open(path, None, window, cx);
        });
    }

    fn open_worktree_editor(&self, path: PathBuf, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |owner, cx| {
            owner.open_worktree_editor(path, window, cx);
        });
    }

    fn confirm_git_write(&self, request: GitWriteRequest, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |owner, cx| {
            if owner.path.as_deref() != Some(request.repo.as_path())
                || owner.operation_busy.is_some()
            {
                return;
            }
            owner.confirm_git_write(
                request.title.into(),
                request.body,
                request.ok_label,
                request.command,
                window,
                cx,
            );
        });
    }

    fn confirm_force_worktree_removal(
        &self,
        details: WorktreeDetails,
        window: &mut Window,
        cx: &mut App,
    ) {
        let _ = self.0.update(cx, |owner, cx| {
            owner.confirm_force_worktree_removal(details, window, cx);
        });
    }

    fn write_force_remove(
        &self,
        repository_path: Option<&Path>,
        command: WriteCommand,
        window: &mut Window,
        cx: &mut App,
    ) {
        let repository_path = repository_path.map(Path::to_path_buf);
        let _ = self.0.update(cx, |owner, cx| {
            if owner.path == repository_path
                && owner.repository.as_ref().map(|repo| repo.path()) == repository_path.as_deref()
                && owner.page == AppPage::Repository
                && owner.operation_busy.is_none()
            {
                owner.write(command, "Force remove worktree", window, cx);
            }
        });
    }
}

impl GitTurtle {
    pub(super) fn open_worktree_manager(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_worktree_manager(None, window, cx);
    }

    /// Opens Worktrees as [`Self::open_worktree_manager`] does and returns
    /// the manager, `None` where it did not open, for a test that reads the
    /// dialog once its reads have landed (`focus_ring::sweep::Opened`).
    #[cfg(test)]
    pub(crate) fn open_worktree_manager_entity(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<WorktreeManager>> {
        self.show_worktree_manager(None, window, cx)
    }

    pub(super) fn open_worktree_actions(
        &mut self,
        tree: Worktree,
        removal: Option<RemovalMode>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_worktree_manager(Some((tree, removal)), window, cx);
    }

    fn show_worktree_manager(
        &mut self,
        target: Option<(Worktree, Option<RemovalMode>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<WorktreeManager>> {
        if self.operation_busy.is_some() {
            return None;
        }
        let repo = self.repository.clone()?;
        let owner: Rc<dyn WorktreesHost> = Rc::new(AppWorktreesHost(cx.entity().downgrade()));
        let manager = self
            .worktree_management
            .draft
            .as_ref()
            .filter(|draft| draft.read(cx).repo.path() == repo.path())
            .cloned()
            .unwrap_or_else(|| cx.new(|cx| WorktreeManager::new(owner, repo, window, cx)));
        self.worktree_management.draft = Some(manager.clone());
        manager.update(cx, |this, cx| {
            this.reveal_field = true;
            if let Some((tree, removal)) = target {
                this.creating = false;
                this.filter
                    .update(cx, |input, cx| input.set_value("", window, cx));
                this.refresh_target(Some((tree, removal)), window, cx);
            } else {
                this.refresh(window, cx);
            }
        });

        let opened = manager.clone();
        open_worktree_manager_dialog(manager, window, cx);
        // Opening the dialog focuses its shell, which draws no ring: focus
        // the shown form's first field, the filter in Manage or the branch
        // field in Create, so the first frame draws its ring, as the Reflog
        // focuses its filter. The dialog keeps the opener to return to.
        let field = self
            .worktree_management
            .draft
            .as_ref()
            .map(|manager| manager.read(cx).first_field(cx));
        if let Some(field) = field {
            field.focus(window, cx);
        }
        window.refresh();
        Some(opened)
    }

    pub(super) fn finish_worktree_write(
        &mut self,
        path: &std::path::Path,
        command: &WorktreeCommand,
        succeeded: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !succeeded || self.path.as_deref() != Some(path) {
            return;
        }
        let WorktreeCommand::Create(plan) = command else {
            return;
        };
        let plan = plan.clone();

        let owner: Rc<dyn WorktreesHost> = Rc::new(AppWorktreesHost(cx.entity().downgrade()));
        open_worktree_created_dialog(owner, path.to_path_buf(), plan, window, cx);
    }

    fn open_worktree_editor(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.settings.external_editor.trim().to_owned();
        let response = self
            .preferences_writer
            .submit_read(move || platform_polish::open_in_editor(&editor, &path));
        cx.spawn_in(window, async move |this, cx| {
            let result = response.await;
            let _ =
                this.update_in(cx, |this, window, cx| {
                    match result {
                        Ok(Ok(Some(_))) => {
                            this.operation_notice =
                                Some("Opened the selected worktree in your editor.".into())
                        }
                        Ok(Ok(None)) => {
                            window.close_dialog(cx);
                            this.show_settings(window, cx);
                            this.operation_notice = Some(
                                "Choose an editor in Settings → Projects, then use Worktrees → Open in editor."
                                    .into(),
                            );
                        }
                        Ok(Err(error)) => this.operation_error = Some(crate::views::OperationFailure::of(&error)),
                        Err(_) => this.operation_error = Some(
                            "Editor launcher interrupted; check whether it opened before retrying."
                                .into(),
                        ),
                    };
                    cx.notify();
                });
        })
        .detach();
    }
}

#[cfg(test)]
pub(crate) mod tests;

/// The focus sweep (`focus_ring::sweep`) and the dialog tests read Worktrees
/// once its reads have landed: the worktrees with their branches, and then
/// the details of the row that reply selects. Both run on the manager's own
/// executor, which neither `run_until_parked` nor the drain of the app's
/// executors waits for: opened with nothing to wait on, the dialog tests
/// read it while either could still change it.
#[cfg(test)]
impl crate::focus_ring::sweep::Opened for Option<Entity<WorktreeManager>> {
    fn finish(self, cx: &mut gpui::VisualTestContext) {
        let Some(manager) = self else {
            return;
        };
        // Each read has answered once the executor drains, and its reply
        // lands as the test parks; the list's reply starts the next read.
        for _ in 0..4 {
            if !manager.read_with(cx, |manager, _| manager.pending) {
                break;
            }
            manager.read_with(cx, |manager, _| manager.reader.drain());
            cx.executor().run_until_parked();
        }
        assert!(
            !manager.read_with(cx, |manager, _| manager.pending),
            "the Worktrees reads land"
        );
    }
}

/// Lets the open manager's reads land, the registrations and then the row a
/// targeted refresh inspects, so the narrow-window walk (`width_walk`)
/// measures the manager with its worktrees listed. They run on the
/// manager's own tasks, which `run_until_parked` alone does not finish.
#[cfg(test)]
pub(crate) async fn settle_manager(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) {
    let Some(manager) = app.read_with(cx, |app, _| app.worktree_management.draft.clone()) else {
        return;
    };
    for _ in 0..4 {
        cx.executor().run_until_parked();
        let Some(task) = manager.update(cx, |manager, _| manager.task.take()) else {
            break;
        };
        task.await;
    }
    cx.executor().run_until_parked();
    assert!(!manager.read_with(cx, |manager, _| manager.pending));
}

/// The open manager's first field: the filter in Manage, the branch field
/// in Create, for the focus sweep.
#[cfg(test)]
pub(crate) fn first_field(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) -> FocusHandle {
    let manager = app
        .read_with(cx, |app, _| app.worktree_management.draft.clone())
        .expect("the manager is open");
    manager.read_with(cx, |manager, cx| manager.first_field(cx))
}

/// Shows the open manager as it stands while a read runs, its reading row
/// and Cancel above the list, until the next read lands.
#[cfg(test)]
pub(crate) fn show_reading(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) {
    let manager = app
        .read_with(cx, |app, _| app.worktree_management.draft.clone())
        .expect("the manager is open");
    manager.update(cx, |manager, cx| {
        manager.pending = true;
        cx.notify();
    });
}

/// The manager's room for focus rings, on the shared clipping fixtures of the
/// Tags and Reflog dialogs.
#[cfg(test)]
pub(crate) mod ring_room_tests {
    use super::*;
    use crate::tags::tests::{
        assert_rings_whole, assert_room_for_rings, assert_room_moves_nothing, draw, git, rendered,
        scroll_down, tagged_repository, window,
    };
    use ::core::prelude::v1::test;
    use gpui::accesskit::Toggled;
    use gpui_kit::component::Theme;

    /// A fixture directory whose path is short on every platform, so the
    /// selected worktree's path in its details takes one line at 13 pt in a
    /// 461 × 490 half tile, as the test text system lays it out:
    /// `/tmp/.tmp…/second` on Linux and `/private/tmp/.tmp…/second` on
    /// macOS. In the system's temporary directory, macOS's
    /// `/private/var/folders/…/T/.tmp…/second` wrapped, and the details,
    /// 3 px clear of the content's fold with the path on one line, ran past
    /// it there (hosted run 42154950197).
    fn short_fixture() -> tempfile::TempDir {
        tempfile::Builder::new()
            .tempdir_in("/tmp")
            .expect("a fixture directory in /tmp")
    }

    /// The manager on `repo`, opened in a window, with its first refresh
    /// finished.
    async fn opened_manager<'a>(
        cx: &'a mut TestAppContext,
        repo: &GitRepository,
    ) -> (
        Entity<GitTurtle>,
        Entity<WorktreeManager>,
        &'a mut VisualTestContext,
    ) {
        let (app, cx) = window(cx, repo);
        cx.update(|window, cx| app.update(cx, |app, cx| app.open_worktree_manager(window, cx)));
        let manager = app.read_with(cx, |app, _| {
            app.worktree_management
                .draft
                .clone()
                .expect("the manager opens")
        });
        // A refresh lists the registrations, then inspects any selected row.
        for _ in 0..4 {
            cx.executor().run_until_parked();
            let Some(task) = manager.update(cx, |manager, _| manager.task.take()) else {
                break;
            };
            task.await;
        }
        draw(cx);
        assert!(!manager.read_with(cx, |manager, _| manager.pending));
        (app, manager, cx)
    }

    /// The dialog clips its body to the body's bounds, and the manager's
    /// content and its list of worktrees scroll, so GPUI clips each to its
    /// bounds on both axes. Manage, Create worktree… and Refresh, at the
    /// content's top edge, and the first and last worktree rows keep their
    /// rings whole, and the room the content and the list keep moves
    /// nothing. Rows stand apart by the ring's room and 2 px more, so a ring
    /// of another size moves every row after the first; the room is therefore
    /// checked with the list filtered to one row.
    #[gpui::test]
    async fn manager_keeps_room_for_every_focus_ring(cx: &mut TestAppContext) {
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        for branch in ["first", "second"] {
            let folder = fixture.path().join(branch);
            git(
                repo.path(),
                &[
                    "worktree",
                    "add",
                    "--quiet",
                    "-b",
                    branch,
                    folder.to_str().unwrap(),
                ],
            );
        }
        let (app, manager, cx) = opened_manager(cx, &repo).await;
        assert_eq!(manager.read_with(cx, |manager, _| manager.trees.len()), 3);
        let tabs = [
            "worktree-browse-tab",
            "worktree-create-tab",
            "refresh-worktrees",
        ];
        assert_rings_whole(
            cx,
            &[
                &tabs[..],
                &["managed-worktree-row-0", "managed-worktree-row-2"],
            ]
            .concat(),
        );

        cx.update(|window, cx| {
            manager.update(cx, |manager, cx| {
                manager
                    .filter
                    .update(cx, |input, cx| input.set_value("second", window, cx))
            })
        });
        draw(cx);
        assert!(cx.debug_bounds("managed-worktree-row-1").is_none());
        assert_room_for_rings(
            cx,
            &app,
            &[&tabs[..], &["managed-worktree-row-0"]].concat(),
            &["worktree-manager-title", "managed-worktree-entries"],
        );
    }

    /// The create form's list of branch choices scrolls, so GPUI clips it to
    /// its bounds on both axes, inside the manager's scrolling content.
    /// Scrolled to either end, the choice at that end keeps its ring whole,
    /// and nothing moves.
    #[gpui::test]
    async fn branch_choices_keep_room_for_rings_at_either_end(cx: &mut TestAppContext) {
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        for index in 0..11 {
            git(repo.path(), &["branch", &format!("feature-{index:02}")]);
        }
        // With no branch checked out, every choice is available, so each
        // paints the hovered fill that shows the mask it paints in.
        git(repo.path(), &["checkout", "--quiet", "--detach"]);
        let (app, manager, cx) = opened_manager(cx, &repo).await;
        manager.update(cx, |manager, cx| {
            manager.set_creating(true, cx);
            manager.new_branch = false;
            cx.notify();
        });
        draw(cx);

        // Main and eleven features: the twelve choices the form shows.
        let (first, last) = ("worktree-branch-choice-0", "worktree-branch-choice-11");
        let fixed = [
            "worktree-manager-title",
            "worktree-branch-label",
            "worktree-branch-entries",
            "worktree-parent",
        ];
        let list = rendered(cx, "worktree-branch-choices");
        assert!(
            rendered(cx, last).bottom() > list.bottom(),
            "the list is long enough to scroll"
        );
        assert_rings_whole(cx, &[first]);
        assert_room_moves_nothing(cx, &app, &[first], &fixed);

        scroll_down(
            cx,
            list.center(),
            ScrollDelta::Pixels(point(px(0.), px(-10_000.))),
        );
        let list = rendered(cx, "worktree-branch-choices");
        assert!(
            rendered(cx, first).top() < list.top(),
            "the list scrolls to its end"
        );
        assert_rings_whole(cx, &[last]);
        assert_room_moves_nothing(cx, &app, &[last], &fixed);
    }

    /// Four worktrees on `fixture`: the tagged repository's main worktree and
    /// three linked ones.
    fn four_worktrees(fixture: &std::path::Path) -> GitRepository {
        let repo = tagged_repository(fixture);
        for branch in ["first", "second", "third"] {
            let folder = fixture.join(branch);
            git(
                repo.path(),
                &[
                    "worktree",
                    "add",
                    "--quiet",
                    "-b",
                    branch,
                    folder.to_str().unwrap(),
                ],
            );
        }
        repo
    }

    /// Applies `interface` as the interface text size, as Settings does.
    fn set_interface_text_size(cx: &mut VisualTestContext, app: &Entity<GitTurtle>, interface: u8) {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.settings.interface_text_size = interface;
                let code = app.settings.code_text_size;
                appearance::apply_text_sizes(interface, code, window, cx);
                cx.notify();
            })
        });
        draw(cx);
    }

    /// Moves the pointer onto the dialog's backdrop, where it hovers nothing.
    fn park_pointer(cx: &mut VisualTestContext) {
        cx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::default());
        draw(cx);
    }

    /// The room the installed Button focus ring takes outside an edge.
    fn ring_footprint(cx: &mut VisualTestContext) -> Pixels {
        cx.read(|cx| {
            let ring = Theme::global(cx).button_focus_ring;
            ring.gap + ring.width
        })
    }

    /// Moves keyboard focus along the window's tab order until the Button at
    /// `selector` draws its focus ring.
    fn focus_button(cx: &mut VisualTestContext, selector: &'static str) {
        for _ in 0..64 {
            cx.update(|window, cx| window.focus_next(cx));
            draw(cx);
            let bounds = rendered(cx, selector);
            if !appearance::painted_button(cx, bounds).1.is_empty() {
                return;
            }
        }
        panic!("keyboard focus never reaches {selector}");
    }

    /// The bounds of every outline the last frame drew in `color` on or around
    /// `element`: border-only or bordered quads lying at its edge or at the
    /// installed ring's footprint, each counted once although GPUI paints a
    /// border-only quad once per side.
    fn outlines(
        cx: &mut VisualTestContext,
        element: Bounds<Pixels>,
        color: Hsla,
    ) -> Vec<Bounds<Pixels>> {
        let footprint = ring_footprint(cx);
        cx.update(|window, _| {
            let scale = window.scale_factor();
            let device = px(1. / scale);
            let logical = |value: ScaledPixels| px(value.as_f32() / scale);
            let near = |drawn: Bounds<Pixels>, expected: Bounds<Pixels>| {
                [
                    (drawn.left(), expected.left()),
                    (drawn.top(), expected.top()),
                    (drawn.right(), expected.right()),
                    (drawn.bottom(), expected.bottom()),
                ]
                .into_iter()
                .all(|(edge, expected)| (edge - expected).abs() <= device)
            };
            let mut found: Vec<Bounds<Pixels>> = Vec::new();
            for quad in window.painted_quads() {
                let widths = quad.border_widths;
                let bordered = [widths.top, widths.right, widths.bottom, widths.left]
                    .into_iter()
                    .any(|width| width.as_f32() > 0.);
                let drawn = Bounds::from_corners(
                    point(logical(quad.bounds.left()), logical(quad.bounds.top())),
                    point(logical(quad.bounds.right()), logical(quad.bounds.bottom())),
                );
                let around = near(drawn, element) || near(drawn, element.dilate(footprint));
                if bordered && around && quad.border_color == color && !found.contains(&drawn) {
                    found.push(drawn);
                }
            }
            found
        })
    }

    /// Rows stand apart by the ring's room and 2 px more at the smallest,
    /// default and largest tested interface text sizes. Each row, focused,
    /// draws its ring at its bounds grown by the installed ring's gap plus
    /// width, and that footprint ends at least 2 px before the next row's
    /// border and begins at least 2 px after the previous row's; scrolled to
    /// the end of the list that shows it whole, it lies inside the content
    /// mask the row paints in, the intersection of every ancestor's.
    #[gpui::test]
    async fn focused_worktree_rows_keep_clear_of_the_next_row(cx: &mut TestAppContext) {
        const ROWS: [&str; 4] = [
            "managed-worktree-row-0",
            "managed-worktree-row-1",
            "managed-worktree-row-2",
            "managed-worktree-row-3",
        ];
        let fixture = tempfile::tempdir().unwrap();
        let repo = four_worktrees(fixture.path());
        let (app, manager, cx) = opened_manager(cx, &repo).await;
        assert_eq!(manager.read_with(cx, |manager, _| manager.trees.len()), 4);
        let footprint = ring_footprint(cx);
        assert_eq!(footprint, px(3.), "the default ring is installed");
        let ring = cx.read(|cx| Theme::global(cx).ring);
        let clear = |clearance: Pixels| clearance >= ROW_RING_CLEARANCE - px(0.01);

        for size in [11_u8, 13, 18] {
            set_interface_text_size(cx, &app, size);
            // The rows whose rings the list shows at the top of its scroll,
            // then, scrolled to its end, the rest.
            let mut whole = Vec::new();
            for end in [false, true] {
                if end {
                    let list = rendered(cx, "managed-worktree-list");
                    scroll_down(
                        cx,
                        list.center(),
                        ScrollDelta::Pixels(point(px(0.), px(-10_000.))),
                    );
                }
                let list = rendered(cx, "managed-worktree-list");
                let shown: Vec<_> = ROWS
                    .into_iter()
                    .filter(|row| !whole.contains(row))
                    .filter(|row| {
                        let ring = rendered(cx, row).dilate(footprint);
                        ring.top() >= list.top() && ring.bottom() <= list.bottom()
                    })
                    .collect();
                assert_rings_whole(cx, &shown);
                for &row in &shown {
                    focus_button(cx, row);
                    park_pointer(cx);
                    let bounds = rendered(cx, row);
                    let (_, rings) = appearance::painted_button(cx, bounds);
                    assert_eq!(
                        rings,
                        [ring],
                        "at {size} pt the focused {row} draws {rings:?}"
                    );
                    let drawn = bounds.dilate(footprint);
                    let index = ROWS.iter().position(|other| *other == row).unwrap();
                    if let Some(&next) = ROWS.get(index + 1) {
                        let border = rendered(cx, next).top();
                        let clearance = border - drawn.bottom();
                        assert!(
                            clear(clearance),
                            "at {size} pt the ring around {row} ends at {:?}, \
                             {clearance:?} before the next row's border at {border:?}",
                            drawn.bottom()
                        );
                    }
                    if let Some(&previous) = index.checked_sub(1).and_then(|at| ROWS.get(at)) {
                        let border = rendered(cx, previous).bottom();
                        let clearance = drawn.top() - border;
                        assert!(
                            clear(clearance),
                            "at {size} pt the ring around {row} begins at {:?}, \
                             {clearance:?} after the previous row's border at {border:?}",
                            drawn.top()
                        );
                    }
                }
                whole.extend(shown);
            }
            assert_eq!(
                whole.len(),
                ROWS.len(),
                "at {size} pt only {whole:?} show whole"
            );
            let list = rendered(cx, "managed-worktree-list");
            scroll_down(
                cx,
                list.center(),
                ScrollDelta::Pixels(point(px(0.), px(10_000.))),
            );
        }
        set_interface_text_size(cx, &app, appearance::DEFAULT_INTERFACE_TEXT_SIZE);
    }

    /// A selected worktree row shows its selection through the selected
    /// surface and its selected and toggled state, and keeps the palette's
    /// neutral border, so the only accent outline around it is the focus
    /// ring, drawn once when it is focused.
    #[gpui::test]
    async fn a_selected_worktree_row_draws_one_accent_outline(cx: &mut TestAppContext) {
        let fixture = tempfile::tempdir().unwrap();
        let repo = four_worktrees(fixture.path());
        let (_app, manager, cx) = opened_manager(cx, &repo).await;
        manager.update(cx, |manager, cx| {
            manager.selected = Some(manager.trees[1].path.clone());
            cx.notify();
        });
        park_pointer(cx);
        let (p, ring) = cx.read(|cx| (palette(cx), Theme::global(cx).ring));
        let color = |value: u32| Hsla::from(rgb(value));
        let selected_fill = gpui_kit::Background::from(color(p.selected));
        let row = rendered(cx, "managed-worktree-row-1");
        let footprint = row.dilate(ring_footprint(cx));

        let (fills, rings) = appearance::painted_button(cx, row);
        assert_eq!(fills, [selected_fill], "the selected row paints {fills:?}");
        assert!(rings.is_empty(), "the unfocused row draws {rings:?}");
        assert_eq!(
            outlines(cx, row, color(p.border)),
            [row],
            "the border is neutral"
        );
        assert!(outlines(cx, row, color(p.accent)).is_empty());
        assert!(outlines(cx, row, ring).is_empty());

        focus_button(cx, "managed-worktree-row-1");
        park_pointer(cx);
        let (fills, rings) = appearance::painted_button(cx, row);
        assert_eq!(
            fills,
            [selected_fill],
            "the focused selected row paints {fills:?}"
        );
        assert_eq!(rings, [ring], "the focused selected row draws {rings:?}");
        assert_eq!(
            outlines(cx, row, color(p.border)),
            [row],
            "the border stays neutral"
        );
        let accent = [color(p.accent), ring]
            .into_iter()
            .flat_map(|accent| outlines(cx, row, accent))
            .fold(Vec::new(), |mut all, outline| {
                if !all.contains(&outline) {
                    all.push(outline);
                }
                all
            });
        assert_eq!(accent.len(), 1, "one accent outline, not {accent:?}");
        let near = |a: Bounds<Pixels>, b: Bounds<Pixels>| {
            (a.left() - b.left()).abs() < px(0.01)
                && (a.top() - b.top()).abs() < px(0.01)
                && (a.right() - b.right()).abs() < px(0.01)
                && (a.bottom() - b.bottom()).abs() < px(0.01)
        };
        assert!(
            near(accent[0], footprint),
            "the accent outline {accent:?} is the ring"
        );

        // The row keeps the kit's selected state, and the node its Button
        // writes reports the selection as the row's toggled state. The kit
        // gives AccessKit's selected state to tab roles only, so a row's
        // node, selected or not, reports none.
        assert!(worktree_row(1, "second".into(), true, p).is_selected());
        let rows = [(1, true, Toggled::True), (0, false, Toggled::False)];
        let text = |index: usize| format!("worktree row {index}");
        let nodes = row_nodes(
            cx,
            rows.map(|(index, selected, _)| worktree_row(index, text(index), selected, p))
                .into(),
        );
        assert_eq!(nodes.len(), rows.len());
        for ((index, selected, toggled), node) in rows.into_iter().zip(&nodes) {
            assert_eq!(node.role(), Role::Button);
            assert_eq!(node.label(), Some(text(index).as_str()));
            assert_eq!(
                node.toggled(),
                Some(toggled),
                "the node of a row with selected {selected}"
            );
            assert_eq!(
                node.is_selected(),
                None,
                "the node of a row with selected {selected}"
            );
        }
    }

    /// The accessibility nodes the kit's Button writes for `rows`: the role
    /// and properties a window's tree gives each while assistive technology
    /// is active, less its bounds. The test platform never turns
    /// accessibility on, so no frame builds that tree; like the rendered
    /// Button checks in `native_accessibility`, a probe view renders each
    /// row, while it is prepainted, to the element that writes its node, and
    /// asks that element. The kit's Button renders a base Button, which GPUI
    /// renders in turn when it is laid out, to an element type of the base's
    /// own; a base Button rendered beside it names that type.
    pub(crate) fn row_nodes(
        cx: &mut VisualTestContext,
        rows: Vec<Button>,
    ) -> Vec<gpui::accesskit::Node> {
        use gpui::Element as _;
        type Nodes = std::rc::Rc<std::cell::RefCell<Vec<gpui::accesskit::Node>>>;
        /// The element `element` renders when it is laid out.
        fn laid_out<E: gpui::Element>(
            mut element: E,
            window: &mut Window,
            cx: &mut App,
        ) -> Option<AnyElement> {
            let (_, mut layout) = element.request_layout(None, None, window, cx);
            (&mut layout as &mut dyn std::any::Any)
                .downcast_mut::<Option<AnyElement>>()?
                .take()
        }
        /// `element`, if it is of `witness`'s type.
        fn of_type<'a, E: gpui::Element>(
            _witness: &E,
            element: &'a mut AnyElement,
        ) -> Option<&'a mut E> {
            element.downcast_mut()
        }
        fn node(row: Button, window: &mut Window, cx: &mut App) -> gpui::accesskit::Node {
            let outer = RenderOnce::render(row, window, cx).into_element();
            let mut base =
                laid_out(outer, window, cx).expect("the kit's Button renders a base Button");
            let witness =
                RenderOnce::render(gpui_kit::base::Button::new("row-node-witness"), window, cx)
                    .into_element();
            let element = of_type(&witness, &mut base)
                .expect("a base Button renders the element that writes its node");
            let mut node =
                gpui::accesskit::Node::new(element.a11y_role().expect("the row has a role"));
            element.write_a11y_info(&mut node);
            node
        }
        struct Probe {
            rows: Vec<Button>,
            nodes: Nodes,
        }
        impl Render for Probe {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let rows = std::mem::take(&mut self.rows);
                let nodes = self.nodes.clone();
                canvas(
                    move |_, window, cx| {
                        let rendered = rows.into_iter().map(|row| node(row, window, cx));
                        nodes.borrow_mut().extend(rendered);
                    },
                    |_, _, _, _| {},
                )
                .size_full()
            }
        }
        let nodes = Nodes::default();
        let (_, probe) = cx.add_window_view({
            let nodes = nodes.clone();
            move |_, _| Probe { rows, nodes }
        });
        probe.update(|window, cx| window.draw(cx).clear(cx));
        nodes.take()
    }

    /// The manager's text starts at one inset, where its filter's text and
    /// placeholder start, at 13 and 18 pt in a 1480 × 980 window and a
    /// 461 × 490 half tile: its title, each worktree row's name and the
    /// selected worktree's details. A row's name was centred in its row,
    /// and the other lines started at the content's edge.
    #[gpui::test]
    async fn manager_text_starts_at_the_filters_inset(cx: &mut TestAppContext) {
        let fixture = tempfile::tempdir().unwrap();
        let repo = four_worktrees(fixture.path());
        let (app, manager, cx) = opened_manager(cx, &repo).await;
        let filter = manager.read_with(cx, |manager, _| manager.filter.clone());
        for (width, height) in [(1480., 980.), (461., 490.)] {
            for size in [13, 18] {
                cx.simulate_resize(gpui::size(px(width), px(height)));
                set_interface_text_size(cx, &app, size);
                park_pointer(cx);
                let at = format!("{size} pt in {width} × {height}");
                let text = cx.read(|cx| filter.read(cx).input_bounds().left());
                for selector in [
                    "worktree-manager-title",
                    "managed-worktree-row-text-0",
                    "managed-worktree-row-text-3",
                ] {
                    let start = rendered(cx, selector).left();
                    assert!(
                        (start - text).abs() < px(0.01),
                        "{at}: {selector} starts at {start:?}, the filter's text at {text:?}"
                    );
                }
            }
        }
        set_interface_text_size(cx, &app, appearance::DEFAULT_INTERFACE_TEXT_SIZE);
    }

    /// In a 461 × 490 half tile, with a worktree selected and its details
    /// below the list, the manager's list shows both of two worktrees whole
    /// at 13 and 18 pt: it kept one, with nothing to cue the other.
    #[gpui::test]
    async fn a_half_tile_keeps_two_worktree_rows_whole(cx: &mut TestAppContext) {
        let fixture = short_fixture();
        let repo = tagged_repository(fixture.path());
        let folder = fixture.path().join("second");
        git(
            repo.path(),
            &[
                "worktree",
                "add",
                "--quiet",
                "-b",
                "second",
                folder.to_str().unwrap(),
            ],
        );
        let (app, manager, cx) = opened_manager(cx, &repo).await;
        let tree = manager.read_with(cx, |manager, _| manager.trees[1].clone());
        cx.update(|window, cx| manager.update(cx, |manager, cx| manager.select(tree, window, cx)));
        for _ in 0..4 {
            cx.executor().run_until_parked();
            let Some(task) = manager.update(cx, |manager, _| manager.task.take()) else {
                break;
            };
            task.await;
        }
        // The half tile at both sizes, then a shorter window at 13 pt, where
        // the details still run past the content's fold.
        for (height, size) in [(490., 13), (490., 18), (400., 13)] {
            cx.simulate_resize(gpui::size(px(461.), px(height)));
            set_interface_text_size(cx, &app, size);
            park_pointer(cx);
            assert!(
                cx.debug_bounds("worktree-selected-identity").is_some(),
                "at {size} pt a worktree's details are shown"
            );
            let list = rendered(cx, "managed-worktree-list");
            for selector in ["managed-worktree-row-0", "managed-worktree-row-1"] {
                let row = rendered(cx, selector);
                assert!(
                    row.top() >= list.top() - px(0.01) && row.bottom() <= list.bottom() + px(0.01),
                    "at {size} pt {selector} {row:?} lies whole in the list {list:?}"
                );
            }
            // Where the details run past the content's fold, at 18 pt in the
            // half tile and at 13 pt in the shorter window, its scrollbar
            // cues them beside it, clear of the content and its rings' room.
            // Taking all the dialog's cap leaves it, the content holds them
            // whole at 13 pt in the half tile, where the worktree's path
            // takes one line of them (`short_fixture`), and paints no thumb.
            let content = rendered(cx, "worktree-manager-content");
            let track = rendered(cx, "worktree-manager-scrollbar");
            let overflows = rendered(cx, "worktree-selected-identity").bottom() > content.bottom()
                || cx
                    .debug_bounds("remove-managed-worktree")
                    .is_none_or(|remove| remove.bottom() > content.bottom());
            let fits = height == 490. && size == 13;
            assert!(
                overflows != fits,
                "at {size} pt in 461 × {height} the details {:?} overflow the content \
                 {content:?}: {overflows}",
                rendered(cx, "worktree-selected-identity")
            );
            if fits {
                assert!(
                    crate::tags::tests::painted_thumb(cx, track).is_none(),
                    "at {size} pt in 461 × {height} a content that holds its details paints no thumb"
                );
                continue;
            }
            let thumb = crate::tags::tests::painted_thumb(cx, track).unwrap_or_else(|| {
                panic!("at {size} pt in 461 × {height} the content's scrollbar {track:?} paints a thumb")
            });
            assert!(
                thumb.left() >= content.right() && track.left() >= content.right() - px(0.01),
                "at {size} pt the thumb {thumb:?} stands beside the content {content:?}"
            );
        }
        set_interface_text_size(cx, &app, appearance::DEFAULT_INTERFACE_TEXT_SIZE);
    }

    /// At 13 and 18 pt, in a 461 × 490 half tile and in a 1480 × 800 window,
    /// the manager's content ends above Done, in Manage with a worktree's
    /// details shown and in Create with its branch choices: it takes what
    /// the dialog's cap leaves it and scrolls the rest, cued by its
    /// scrollbar's thumb while it overflows.
    #[gpui::test]
    async fn the_manager_content_ends_above_done(cx: &mut TestAppContext) {
        let fixture = tempfile::tempdir().unwrap();
        let repo = four_worktrees(fixture.path());
        for index in 0..11 {
            git(repo.path(), &["branch", &format!("feature-{index:02}")]);
        }
        let (app, manager, cx) = opened_manager(cx, &repo).await;
        let tree = manager.read_with(cx, |manager, _| manager.trees[1].clone());
        cx.update(|window, cx| manager.update(cx, |manager, cx| manager.select(tree, window, cx)));
        for _ in 0..4 {
            cx.executor().run_until_parked();
            let Some(task) = manager.update(cx, |manager, _| manager.task.take()) else {
                break;
            };
            task.await;
        }
        let scroll = manager.read_with(cx, |manager, _| manager.content.scroll().clone());
        for creating in [false, true] {
            manager.update(cx, |manager, cx| {
                manager.set_creating(creating, cx);
                manager.new_branch = false;
                cx.notify();
            });
            for (width, height) in [(461., 490.), (1480., 800.)] {
                cx.simulate_resize(gpui::size(px(width), px(height)));
                for size in [13, 18] {
                    set_interface_text_size(cx, &app, size);
                    park_pointer(cx);
                    let form = if creating { "Create" } else { "Manage" };
                    let at = format!("{form} at {size} pt in {width} × {height}");
                    let content = rendered(cx, "worktree-manager-content");
                    let done = rendered(cx, "dialog-ok: Done");
                    assert!(
                        content.bottom() <= done.top() + px(0.01),
                        "{at}: the content {content:?} runs past Done {done:?}"
                    );
                    if scroll.max_offset().y > px(0.) {
                        let track = rendered(cx, "worktree-manager-scrollbar");
                        assert!(
                            crate::tags::tests::painted_thumb(cx, track).is_some(),
                            "{at}: the overflowing content paints a thumb in {track:?}"
                        );
                    }
                }
            }
        }
        set_interface_text_size(cx, &app, appearance::DEFAULT_INTERFACE_TEXT_SIZE);
    }

    /// In a 461 × 490 half tile four worktrees overflow the manager's list
    /// at 13 and 18 pt, and its scrollbar's thumb follows the list's offset
    /// in a gutter clear of every row's ring; the list cued nothing.
    #[gpui::test]
    async fn a_short_worktree_list_cues_rows_beyond_its_edge(cx: &mut TestAppContext) {
        let fixture = tempfile::tempdir().unwrap();
        let repo = four_worktrees(fixture.path());
        let (app, manager, cx) = opened_manager(cx, &repo).await;
        cx.simulate_resize(gpui::size(px(461.), px(490.)));
        draw(cx);
        let room = cx.update(|_, cx| appearance::button_ring_room(cx));
        let scroll = manager.read_with(cx, |manager, _| manager.rows.scroll().clone());
        let rows = crate::tags::tests::selectors("managed-worktree-row", 4);
        crate::tags::tests::assert_scroll_cue(
            cx,
            &app,
            &scroll,
            "managed-worktree-list",
            room,
            &rows,
        );
    }

    /// Create's twelve branch choices overflow their list in a 461 px wide
    /// window and in a 1480 × 980 one, at 13 and 18 pt, and their
    /// scrollbar's thumb follows the list's offset in a gutter clear of
    /// every choice's ring, as the worktree list's does; the choices cued
    /// nothing. With one choice, the list keeps no gutter and draws none.
    #[gpui::test]
    async fn branch_choices_cue_choices_beyond_their_edge(cx: &mut TestAppContext) {
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        for index in 0..11 {
            git(repo.path(), &["branch", &format!("feature-{index:02}")]);
        }
        git(repo.path(), &["checkout", "--quiet", "--detach"]);
        let (app, manager, cx) = opened_manager(cx, &repo).await;
        manager.update(cx, |manager, cx| {
            manager.set_creating(true, cx);
            manager.set_new_branch(false, cx);
        });
        draw(cx);
        let room = cx.update(|_, cx| appearance::button_ring_room(cx));
        let scroll = manager.read_with(cx, |manager, _| manager.choices.scroll().clone());
        let choices = crate::tags::tests::selectors("worktree-branch-choice", 12);
        // In a 461 × 490 half tile at 18 pt the list lies below the
        // content's fold until a choice Tab moves onto reveals it, so its
        // thumb is checked in a window as narrow and taller.
        for (width, height) in [(461., 900.), (1480., 980.)] {
            cx.simulate_resize(gpui::size(px(width), px(height)));
            draw(cx);
            crate::tags::tests::assert_scroll_cue(
                cx,
                &app,
                &scroll,
                "worktree-branch-choices",
                room,
                &choices,
            );
        }
        cx.update(|window, cx| {
            manager.update(cx, |manager, cx| {
                manager
                    .branch
                    .update(cx, |input, cx| input.set_value("feature-07", window, cx))
            })
        });
        draw(cx);
        draw(cx);
        crate::tags::tests::assert_no_scroll_cue(
            cx,
            &app,
            "worktree-branch-choices",
            room,
            &["worktree-branch-choice-0"],
        );
    }
}
