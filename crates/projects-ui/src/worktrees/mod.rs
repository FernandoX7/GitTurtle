use crate::{DIALOG_FOOTER_GAP, error_line, set_error_line};
use gitturtle_core::{
    Branch, CreateWorktreePlan, GitRepository, HistoryCancellation, Worktree, WorktreeCommand,
    WorktreeDetails, WriteCommand,
};
use gitturtle_ui::{
    a11y::{self as native_accessibility, text as a11y_text},
    appearance::{self, palette},
    button, counted, edge_button, edge_row, empty_state,
    focus_reveal::{FocusReveal, Trigger},
    focus_ring, ghost_pull, operations, refusing,
    scroll_cue::{ScrollCue, dialog_footer},
    text_layout::status_bar_top,
};
use gpui_kit::{
    component::{
        Disableable, Selectable, WindowExt,
        button::{Button, ButtonVariants},
        input::{Input, InputEvent, InputState},
    },
    prelude::FluentBuilder,
    *,
};
use std::{
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

pub mod removal_review;

fn short_oid(oid: &str) -> String {
    oid.chars().take(7).collect()
}

fn row_text(selector: String, text: String) -> Div {
    div()
        .debug_selector(move || selector)
        .flex_1()
        .min_w_0()
        .whitespace_nowrap()
        .text_ellipsis()
        .line_height(relative(1.))
        .child(text)
}

pub struct GitWriteRequest {
    pub repo: PathBuf,
    pub title: SharedString,
    pub body: String,
    pub ok_label: &'static str,
    pub command: WriteCommand,
}

pub trait WorktreesHost: 'static {
    fn refusal(&self, repo: &Path, cx: &App) -> (bool, bool);
    fn can_act_on(&self, repo: &Path, cx: &App) -> bool;
    fn open_worktree(&self, path: PathBuf, window: &mut Window, cx: &mut App);
    fn open_worktree_editor(&self, path: PathBuf, window: &mut Window, cx: &mut App);
    fn confirm_git_write(&self, request: GitWriteRequest, window: &mut Window, cx: &mut App);
    fn confirm_force_worktree_removal(
        &self,
        details: WorktreeDetails,
        window: &mut Window,
        cx: &mut App,
    );
    fn write_force_remove(
        &self,
        repository_path: Option<&Path>,
        command: WriteCommand,
        window: &mut Window,
        cx: &mut App,
    );
}

/// Which reviewed removal a navigator action or manager button requests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemovalMode {
    /// `git worktree remove` on a clean, unlocked linked worktree.
    Ordinary,
    /// `git worktree remove --force`: deletes dirty content and unfinished
    /// operation state. Locked, main, current and missing worktrees stay refused.
    Force,
}

impl RemovalMode {
    pub fn blocked(self, details: &WorktreeDetails) -> Option<&str> {
        match self {
            Self::Ordinary => details.removal_blocked.as_deref(),
            Self::Force => details.force_removal_blocked.as_deref(),
        }
    }
}

/// Where the worktree manager's text starts, in from its content edge: the
/// filter's text inset, where its placeholder starts at every size. The
/// title, the labels, the details and each worktree row's name start here,
/// as the Reflog's text does; the rows centred their names, and the other
/// lines started at the content's edge.
pub const TEXT_INSET: Pixels = appearance::FIELD_TEXT_INSET;

/// [`native_accessibility::text`] at the manager's [`TEXT_INSET`].
fn label(
    id: impl Into<ElementId>,
    value: impl Into<SharedString>,
) -> native_accessibility::StaticText<Stateful<Div>> {
    a11y_text(id, value).ml(TEXT_INSET)
}

pub fn open_worktree_manager_dialog(
    manager: Entity<WorktreeManager>,
    window: &mut Window,
    cx: &mut App,
) {
    window.open_alert_dialog(cx, move |dialog, window, cx| {
        let done = manager.clone();
        let cancel = manager.clone();
        let shown = manager.clone();
        // The dialog clips its body to the body's bounds, and the manager
        // keeps the focus ring's room inside them above Manage and below
        // its last control. The title's margin and the footer's gap give
        // the room back, so nothing in the dialog moves. The manager lies
        // in the dialog's content rather than its scrolling body, whose
        // scroller lays what it holds out at full height: there its
        // content, sized from the window's height, ran past the dialog's
        // fold at 18 pt in a 1480 × 800 window, its foot cut with
        // nothing to cue it. Here the content takes what the dialog's
        // cap leaves it, above Done, and scrolls the rest, cued.
        let room = appearance::button_ring_room(cx);
        dialog
            .title(
                native_accessibility::dialog_title("worktree-manager-title", "Worktrees")
                    .ml(TEXT_INSET)
                    .mb(-room),
            )
            .width(appearance::dialog_width(px(700.), window))
            .max_h(appearance::dialog_max_height(
                window,
                status_bar_top(window),
            ))
            .gap(DIALOG_FOOTER_GAP - room)
            .content(move |content, _, _| content.min_h_0().child(shown.clone()))
            .footer(dialog_footer("Done", None))
            // Done and Escape close the dialog here, stopping the read.
            // The kit's alert dialog never calls an `on_close` (its
            // surface takes the alert's own button props, which hold
            // none), so one set here never ran.
            .on_ok(move |_, _, cx| {
                done.update(cx, |this, _| this.cancel());
                true
            })
            .on_cancel(move |_, _, cx| {
                cancel.update(cx, |this, _| this.cancel());
                true
            })
    });
    // Opening the dialog focuses its shell, which draws no ring: focus
}

pub fn open_worktree_created_dialog(
    owner: Rc<dyn WorktreesHost>,
    repo_path: PathBuf,
    plan: CreateWorktreePlan,
    window: &mut Window,
    cx: &mut App,
) {
    // The body's scroll, which reveals the action Tab moves onto, kept
    // across the frames the dialog builds its content in.
    let body = FocusReveal::new(Trigger::Keyboard);
    window.open_alert_dialog(cx, move |dialog, window, cx| {
            let (plan, owner, body, repo_path) = (
                plan.clone(),
                owner.clone(),
                body.clone(),
                repo_path.clone(),
            );
            // In the dialog's content, as the profile form is: the body takes
            // what the cap leaves it and scrolls the rest, revealing the
            // action Tab moves onto, with the ring's room around the actions,
            // given back through its margin, and below them inside the
            // dialog's clip, which the footer's gap gives back. In the
            // dialog's own scrolling body, which reveals nothing, Open in
            // editor's ring was cut at its foot at 18 pt in a 461 × 490
            // window.
            dialog.title(native_accessibility::dialog_title("worktree-created-title", "Worktree created"))
                .width(appearance::dialog_width(px(600.), window)).max_h(appearance::dialog_max_height(window, status_bar_top(window))).gap(DIALOG_FOOTER_GAP - appearance::button_ring_room(cx))
                .content(move |content, window, cx| {
                    let open_owner = owner.clone(); let open_path = plan.destination.clone();
                    let finder = plan.destination.clone(); let editor_owner = owner.clone(); let editor_path = plan.destination.clone(); let repo_path = repo_path.clone();
                    let room = appearance::button_ring_room(cx);
                    let lead = ghost_pull(window) + room;
                    body.reveal(window, cx);
                    let actions = ["open-created-worktree", "reveal-created-worktree", "edit-created-worktree"].map(|id| body.focus(id, cx));
                    let cue = ScrollCue::revealing(&body, room);
                    content.min_h_0().child(div().flex().flex_col().min_h_0().pb(room).child(cue.list(div().on_children_prepainted(cue.observe(body.observe())).id("worktree-created-body").debug_selector(|| "worktree-created-body".into()).min_h_0().overflow_y_scroll().track_scroll(body.scroll()).p(room).m(-room).pl(lead).ml(-lead).flex().flex_col().gap_3()
                        .child(native_accessibility::text("worktree-created-target", format!("{}\n{}", plan.branch, plan.destination.display())).text_size(appearance::ui_text(13.)))
                        .child(native_accessibility::text("worktree-created-context", "Each worktree keeps its own working files, index, HEAD, and GitTurtle commit draft. Branches and objects are shared.").text_size(appearance::ui_text(12.)))
                        // Ghost Buttons at the dialog's text edge, each line's
                        // first standing its label on it (`edge_row`).
                        .child(edge_row(window).on_children_prepainted(body.controls(actions.iter().cloned().map(Some).collect(), room))
                            .child(edge_button("open-created-worktree", "Open in GitTurtle").track_focus(&actions[0]).debug_selector(|| "open-created-worktree".into()).on_click(move |_, window, cx| { if open_owner.can_act_on(&repo_path, cx) { window.close_dialog(cx); open_owner.open_worktree(open_path.clone(), window, cx); } }))
                            .child(edge_button("reveal-created-worktree", if cfg!(target_os = "macos") { "Show in Finder" } else { "Show in files" }).track_focus(&actions[1]).debug_selector(|| "reveal-created-worktree".into()).on_click(move |_, _, cx| cx.reveal_path(&finder)))
                            .child(edge_button("edit-created-worktree", "Open in editor").track_focus(&actions[2]).debug_selector(|| "edit-created-worktree".into()).on_click(move |_, window, cx| { editor_owner.open_worktree_editor(editor_path.clone(), window, cx); }))), "worktree-created-scrollbar").min_h_0()))
                })
                .footer(dialog_footer("Done", None))
        });
}

pub struct WorktreeManager {
    owner: Rc<dyn WorktreesHost>,
    pub repo: GitRepository,
    pub reader: operations::SerialExecutor,
    pub task: Option<Task<()>>,
    cancellation: HistoryCancellation,
    pub trees: Vec<Worktree>,
    pub branches: Vec<Branch>,
    pub selected: Option<PathBuf>,
    pub details: Option<WorktreeDetails>,
    pub pending: bool,
    /// The loading row's Cancel, which hands focus to the shown form's first
    /// field as the row goes.
    pub cancel_read: focus_ring::LoadingCancel,
    /// Whether the next frame scrolls the content to show the shown form's
    /// first field, if it holds focus: set as the dialog opens.
    pub reveal_field: bool,
    /// The content's scroll, which its scrollbar follows and which reveals
    /// the control the keyboard moves focus onto, the worktree list or
    /// Create's branch choices as a whole for one of theirs.
    pub content: FocusReveal,
    /// The worktree list's scroll, which its scroll cue follows and which
    /// reveals the row the keyboard moves focus onto.
    pub rows: FocusReveal,
    /// Create's branch choices' scroll, which reveals the choice the
    /// keyboard moves focus onto.
    pub choices: FocusReveal,
    reviewing: bool,
    pub error: Option<String>,
    pub creating: bool,
    pub new_branch: bool,
    pub filter: Entity<InputState>,
    pub branch: Entity<InputState>,
    pub start: Entity<InputState>,
    pub folder: Entity<InputState>,
    pub parent: PathBuf,
    _subscriptions: Vec<Subscription>,
}
impl Drop for WorktreeManager {
    fn drop(&mut self) {
        self.cancellation.cancel();
    }
}
impl WorktreeManager {
    pub fn new(
        owner: Rc<dyn WorktreesHost>,
        repo: GitRepository,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let filter = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Filter worktrees by branch or path")
        });
        let branch = cx.new(|cx| InputState::new(window, cx).placeholder("Branch name"));
        let subscriptions = [&filter, &branch]
            .map(|input| cx.subscribe_in(input, window, |_, _, _: &InputEvent, _, cx| cx.notify()))
            .into();
        let parent = repo.path().parent().unwrap_or(repo.path()).to_owned();
        Self {
            owner,
            repo,
            reader: operations::SerialExecutor::new("worktree-manager"),
            task: None,
            cancellation: Default::default(),
            trees: Vec::new(),
            branches: Vec::new(),
            selected: None,
            details: None,
            pending: false,
            cancel_read: focus_ring::LoadingCancel::new(cx),
            reveal_field: false,
            content: FocusReveal::new(Trigger::Keyboard),
            rows: FocusReveal::new(Trigger::Keyboard),
            choices: FocusReveal::new(Trigger::Keyboard),
            reviewing: false,
            error: None,
            creating: false,
            new_branch: true,
            filter,
            branch,
            start: cx.new(|cx| InputState::new(window, cx).default_value("HEAD")),
            folder: cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("New folder name")
                    .default_value("parallel-work")
            }),
            parent,
            _subscriptions: subscriptions,
        }
    }
    pub fn cancel(&mut self) {
        self.cancellation.cancel();
        self.task = None;
        self.pending = false;
        self.reviewing = false;
    }
    /// The shown form's first field: the filter in Manage, the branch field
    /// in Create.
    pub fn first_field(&self, cx: &App) -> FocusHandle {
        let field = if self.creating {
            &self.branch
        } else {
            &self.filter
        };
        field.read(cx).focus_handle(cx)
    }
    /// As the loading row goes, focus its Cancel holds moves to the first
    /// field below it: the filter in Manage, the branch field in Create.
    fn leave_loading_row(&self, window: &mut Window, cx: &mut App) {
        let field = self.first_field(cx);
        self.cancel_read.release_to(&field, window, cx);
    }
    /// Whether the app refuses the dialog's actions, and whether they look
    /// it: refused while its repository is no longer the one shown or a
    /// write runs, and dimmed with a write only once it looks busy
    /// (`workspace::BusyLook`), as everywhere else; they dimmed the moment
    /// any write started. Its own Create and Remove close the dialog before
    /// their review submits, so a write it sees is never its own.
    fn refusal(&self, cx: &App) -> (bool, bool) {
        self.owner.refusal(self.repo.path(), cx)
    }
    /// Whether the dialog may act now ([`Self::refusal`]).
    fn current(&self, cx: &App) -> bool {
        !self.refusal(cx).0
    }
    /// [`Self::refusal`], with the dialog's own read in progress.
    fn unavailable(&self, cx: &App) -> (bool, bool) {
        let (refused, dimmed) = self.refusal(cx);
        (self.pending || refused, self.pending || dimmed)
    }
    /// Shows Manage or Create from its tab. Focus the hidden form's first
    /// field held, as it does from the dialog's opening, moves to the shown
    /// form's first field: left on a field no frame draws, Tab started from
    /// nowhere and Enter reached no dialog action.
    pub fn switch_form(&mut self, creating: bool, window: &mut Window, cx: &mut Context<Self>) {
        let held = self.first_field(cx).contains_focused(window, cx);
        self.set_creating(creating, cx);
        if held {
            self.first_field(cx).focus(window, cx);
        }
    }
    pub fn set_creating(&mut self, creating: bool, cx: &mut Context<Self>) {
        if self.creating != creating {
            // A different workflow supersedes a pending review, including a
            // navigator removal that would otherwise open its confirmation.
            if self.reviewing {
                self.cancel();
            }
            self.creating = creating;
            self.show_first_choice();
            cx.notify();
        }
    }
    /// Shows Create for an existing branch, with its choices, or a new one.
    pub fn set_new_branch(&mut self, new_branch: bool, cx: &mut Context<Self>) {
        if self.new_branch != new_branch {
            self.new_branch = new_branch;
            self.show_first_choice();
        }
        self.error = None;
        cx.notify();
    }
    /// The branch choices' scroll stays with the manager while they are
    /// hidden, so they show again from their first choice rather than where
    /// a reveal or a wheel last left them.
    fn show_first_choice(&self) {
        self.choices.scroll().set_offset(Point::default());
    }
    fn read<T: Send + 'static>(
        &mut self,
        reviewing: bool,
        operation: impl FnOnce(GitRepository) -> anyhow::Result<T> + Send + 'static,
        receive: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cancel();
        self.pending = true;
        self.reviewing = reviewing;
        self.error = None;
        self.cancellation = Default::default();
        let cancellation = self.cancellation.clone();
        let repo = self.repo.clone();
        let response = self.reader.submit_read(move || {
            gitturtle_core::run_cancellable_inspection(cancellation, || operation(repo))
        });
        self.task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = response.await.unwrap_or_else(|_| Err(anyhow::anyhow!("Worktree read interrupted. Refresh to try again.")));
            let _ = this.update_in(cx, |this, window, cx| { this.pending = false; this.reviewing = false; this.leave_loading_row(window, cx); if !this.current(cx) { set_error_line(&mut this.error, "The repository context changed or an operation started. Reopen Worktrees when it finishes.", window, cx); } else { match result { Ok(value) => receive(this, value, window, cx), Err(error) => set_error_line(&mut this.error, format!("{error:#}"), window, cx) } } cx.notify(); });
        }));
        cx.notify();
    }
    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_target(None, window, cx);
    }
    pub fn refresh_target(
        &mut self,
        target: Option<(Worktree, Option<RemovalMode>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.details = None;
        self.read(
            target
                .as_ref()
                .is_some_and(|(_, removal)| removal.is_some()),
            |repo| Ok((repo.worktrees()?, repo.branches()?)),
            move |this, (trees, branches), window, cx| {
                this.trees = trees;
                this.branches = branches;
                if let Some((tree, removal)) = target {
                    // Inspect the captured row identity. A stale or removed target
                    // must never select a different tree for removal.
                    this.inspect(tree, removal, window, cx);
                    return;
                }
                let selected = this
                    .selected
                    .as_ref()
                    .and_then(|path| this.trees.iter().find(|tree| &tree.path == path))
                    .or_else(|| this.trees.first())
                    .cloned();
                if let Some(tree) = selected {
                    this.select(tree, window, cx);
                }
            },
            window,
            cx,
        );
    }
    pub fn select(&mut self, tree: Worktree, window: &mut Window, cx: &mut Context<Self>) {
        self.inspect(tree, None, window, cx);
    }
    pub fn inspect(
        &mut self,
        tree: Worktree,
        removal: Option<RemovalMode>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected = Some(tree.path.clone());
        self.details = None;
        self.read(
            removal.is_some(),
            move |repo| repo.worktree_details(&tree),
            move |this, details, window, cx| {
                this.details = Some(details);
                if let Some(mode) = removal {
                    this.confirm_removal(mode, window, cx);
                }
            },
            window,
            cx,
        );
    }
    fn choose_parent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let response = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose worktree parent folder".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let response = response.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match response {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            this.parent = path;
                        }
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(error)) => {
                        set_error_line(&mut this.error, error.to_string(), window, cx)
                    }
                    Err(_) => set_error_line(
                        &mut this.error,
                        "Folder picker was interrupted.",
                        window,
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub fn prepare_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending || !self.current(cx) {
            return;
        }
        let branch = self.branch.read(cx).value().trim().to_owned();
        let start = self.start.read(cx).value().trim().to_owned();
        let folder = self.folder.read(cx).value().to_string();
        if folder.is_empty()
            || PathBuf::from(&folder).components().count() != 1
            || !matches!(
                PathBuf::from(&folder).components().next(),
                Some(std::path::Component::Normal(_))
            )
        {
            set_error_line(
                &mut self.error,
                "Enter one new folder name; use Choose parent to select its location.",
                window,
                cx,
            );
            cx.notify();
            return;
        }
        let destination = self.parent.join(folder);
        let new_branch = self.new_branch;
        self.read(true, move |repo| repo.create_worktree_plan(&destination, &branch, new_branch, &start), |this, plan: CreateWorktreePlan, window, cx| {
            if this.owner.can_act_on(this.repo.path(), cx) {
                window.close_dialog(cx);
                this.owner.confirm_git_write(
                    GitWriteRequest {
                        repo: this.repo.path().to_path_buf(),
                        title: "Create worktree".into(),
                        body: format!("{} branch: {}\nCommit: {}\nDestination: {}\n\nGit will create and check out a linked worktree in this new folder. Configured checkout hooks and filters apply.\n\nThe original worktree and its staged/unstaged changes remain intact. Each worktree has its own GitTurtle commit draft. The branch and repository objects are shared.", if plan.new_branch { "New" } else { "Existing" }, plan.branch, plan.target_oid, plan.destination.display()),
                        ok_label: "Create worktree",
                        command: WriteCommand::Worktree(Arc::new(WorktreeCommand::Create(plan))),
                    },
                    window,
                    cx,
                );
            }
        }, window, cx);
    }
    pub fn remove(&mut self, mode: RemovalMode, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending || !self.current(cx) {
            return;
        }
        let Some(tree) = self
            .details
            .as_ref()
            .filter(|details| mode.blocked(details).is_none())
            .map(|details| details.tree.clone())
        else {
            return;
        };
        // Selection details can remain open while another tool changes the
        // target. Prepare a fresh review of this exact identity before asking
        // for confirmation; execution performs its own final stale check.
        self.inspect(tree, Some(mode), window, cx);
    }
    fn confirm_removal(&mut self, mode: RemovalMode, window: &mut Window, cx: &mut Context<Self>) {
        let Some(details) = self
            .details
            .clone()
            .filter(|details| mode.blocked(details).is_none())
        else {
            return;
        };
        if self.pending || !self.current(cx) {
            return;
        }
        window.close_dialog(cx);
        if mode == RemovalMode::Force {
            self.owner
                .confirm_force_worktree_removal(details, window, cx);
        } else {
            let identity = format!(
                "Folder: {}\nBranch: {}\nCommit: {}",
                details.tree.path.display(),
                details.tree.branch.as_deref().unwrap_or("Detached HEAD"),
                details.tree.oid
            );
            self.owner.confirm_git_write(
                GitWriteRequest {
                    repo: self.repo.path().to_path_buf(),
                    title: "Remove linked worktree".into(),
                    body: format!("{identity}\n\nGit will remove this clean worktree folder and its private worktree metadata. Removing a worktree does not delete branches or shared objects. Any branch remains available for another worktree.\n\nRemoval refuses if the worktree changes, is locked, becomes unavailable, has active Git state or index flags that hide changes, or contains tracked, untracked, or ignored changes. No force removal or metadata repair is attempted."),
                    ok_label: "Remove worktree",
                    command: WriteCommand::Worktree(Arc::new(WorktreeCommand::Remove(details))),
                },
                window,
                cx,
            );
        }
    }
}

/// The list's surface a focused worktree row's ring keeps before the next
/// row's border: rows stand apart by [`appearance::button_ring_room`] plus
/// this, 5 px at the default ring and at every text size, so the ring never
/// reads as touching its neighbour.
pub const ROW_RING_CLEARANCE: Pixels = px(2.);

/// One row of the managed worktree list. A selected row shows its selection
/// through the selected surface and its selected and toggled state, and keeps
/// the neutral border of every other row, so an accent outline around a row
/// always means keyboard focus: the focused row's ring, drawn once. Its name
/// starts inside its 1 px border at the field's padding, on the manager's
/// [`TEXT_INSET`], rather than centred as the kit centres a Button's label.
pub fn worktree_row(index: usize, text: String, selected: bool, p: appearance::Palette) -> Button {
    Button::new(("managed-worktree-row", index))
        .debug_selector(move || format!("managed-worktree-row-{index}"))
        .ghost()
        .w_full()
        .h_auto()
        .min_h(appearance::ui_size(36.))
        .pl(appearance::FIELD_TEXT_PADDING)
        .pr_3()
        .py_2()
        .child(row_text(
            format!("managed-worktree-row-text-{index}"),
            text.clone(),
        ))
        .accessibility_label(text)
        .selected(selected)
        .toggled(selected)
        .border_1()
        .border_color(rgb(p.border))
        .when(selected, |row| {
            row.bg(rgb(p.selected))
                .hover(|row| row.bg(rgb(p.row_hover(true))))
        })
}

impl Render for WorktreeManager {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let (unavailable, dimmed) = self.unavailable(cx);
        let refusing = |control: Button, key: &'static str, refused: bool, dims: bool| {
            refusing(
                control,
                || key.into(),
                unavailable || refused,
                dimmed || dims,
            )
        };
        let query = self.filter.read(cx).value().trim().to_lowercase();
        let trees: Vec<_> = self
            .trees
            .iter()
            .filter(|tree| {
                tree.path.to_string_lossy().to_lowercase().contains(&query)
                    || tree
                        .branch
                        .as_ref()
                        .is_some_and(|branch| branch.to_lowercase().contains(&query))
            })
            .take(101)
            .cloned()
            .collect();
        let branch_query = self.branch.read(cx).value().trim().to_lowercase();
        let choices: Vec<_> = self
            .branches
            .iter()
            .filter(|branch| !branch.remote && branch.name.to_lowercase().contains(&branch_query))
            .take(12)
            .cloned()
            .collect();
        // The content, its list of worktrees and its list of branch choices
        // scroll, so each clips to its bounds on both axes and keeps the
        // focus ring's room inside: the content around its controls, giving
        // the sides back through its margin and the top and bottom through
        // the dialog, and each list around its rows, giving it all back
        // through its margin. The content counts each child's box in what it
        // can scroll, so each list borrows through a wrapper that shrinks as
        // the list did. No control moves. The worktree rows stand apart by
        // the ring's room and `ROW_RING_CLEARANCE` more, so a focused row's
        // ring keeps some of the list's surface before the next row's border.
        // The list's wrapper shrinks no shorter than two whole rows, or the
        // one a single worktree takes, so in a short window, or a narrow one
        // where the details below wrap, the content scrolls rather than
        // squeeze the list: at 13 pt in a 461 × 490 half tile it kept one of
        // two worktrees, too short a track for a scrollbar's thumb to move
        // in. A list with no worktree keeps its whole explanation: at 18 pt
        // in the half tile, with a worktree's details shown, a filter that
        // matched nothing left "No worktrees match this filter" in a list
        // 6 px tall. Past its height the list cues the rest with its
        // scrollbar, and the content, beside it in the dialog's side
        // padding, cues its own. Create's branch choices keep two whole
        // choices, or the one there is, or their whole explanation, the
        // same way, and cue theirs: in the half tile the content squeezed
        // them to nothing, so a choice Tab moved onto showed nowhere.
        let room = appearance::button_ring_room(cx);
        let row = appearance::ui_size(36.);
        let floor_rows = trees.len().clamp(1, 2) as f32;
        let rows_floor = row * floor_rows + (room + ROW_RING_CLEARANCE) * (floor_rows - 1.);
        let floor_choices = choices.len().clamp(1, 2) as f32;
        let choices_floor = appearance::ui_size(28.) * floor_choices
            + rems(0.25).to_pixels(window.rem_size()) * (floor_choices - 1.);
        // A control the keyboard moves focus onto scrolls into view in this
        // frame with its ring: the list shows the row, and the content the
        // whole list, or the control, as the Reflog's do. Each control
        // reports where it lies to the content; the selected worktree's
        // details, below the list, once stayed below the content's fold, as
        // did every control of Create's form. Create's branch choices reveal
        // a choice as the worktree list reveals a row, and the content shows
        // the choices' list.
        self.rows.reveal(window, cx);
        self.choices.reveal(window, cx);
        self.content.reveal(window, cx);
        let rows: Vec<_> = (0..trees.len().min(100))
            .map(|index| self.rows.focus(("managed-worktree-row", index), cx))
            .collect();
        let reveal = self.rows.items(rows.clone(), room);
        // Each list's own box keeps the ring's room around its rows and is
        // what its group reads, its cue drawn over it (`tags::Cued`), so the
        // reveal keeps no room of its own.
        let show_list = self.content.group(rows.clone(), Pixels::ZERO);
        let tabs = [
            "worktree-browse-tab",
            "worktree-create-tab",
            "refresh-worktrees",
        ]
        .map(|id| self.content.focus(id, cx));
        let filter = self.filter.read(cx).focus_handle(cx);
        let actions = [
            "open-managed-worktree",
            "reveal-managed-worktree",
            "edit-managed-worktree",
            "remove-managed-worktree",
            "force-remove-managed-worktree",
        ]
        .map(|id| self.content.focus(id, cx));
        let kinds = ["worktree-existing-branch", "worktree-new-branch"]
            .map(|id| self.content.focus(id, cx));
        let branch_field = self.branch.read(cx).focus_handle(cx);
        let start_field = self.start.read(cx).focus_handle(cx);
        let folder_field = self.folder.read(cx).focus_handle(cx);
        let [parent_action, review_action] = ["choose-worktree-parent", "review-create-worktree"]
            .map(|id| self.content.focus(id, cx));
        let choice_focus: Vec<_> = (0..choices.len())
            .map(|index| self.choices.focus(("worktree-branch-choice", index), cx))
            .collect();
        let reveal_choice = self.choices.items(choice_focus.clone(), room);
        let show_choices = self.content.group(choice_focus.clone(), Pixels::ZERO);
        let cue = ScrollCue::revealing(&self.rows, room);
        let choice_cue = ScrollCue::revealing(&self.choices, room);
        // As the dialog opens, the content scrolls the shown form's first
        // field into view with its ring: it follows the tabs' row, the
        // loading row and the error, and in Create the branch choice and its
        // label.
        if std::mem::take(&mut self.reveal_field) && self.first_field(cx).is_focused(window) {
            let field = 1
                + usize::from(self.pending)
                + usize::from(self.error.is_some())
                + if self.creating { 2 } else { 0 };
            self.content.scroll().scroll_to_item(field);
        }
        let content = native_accessibility::clips_children(div().on_children_prepainted(self.content.observe()).id("worktree-manager-content").debug_selector(|| "worktree-manager-content".into()).flex().flex_col().gap_3().max_h(px(570.) + room * 2.).min_h_0().p(room).mx(-room).overflow_y_scroll().track_scroll(self.content.scroll())
            .child(div().flex().flex_wrap().gap_2().on_children_prepainted(self.content.controls(tabs.iter().cloned().map(Some).collect(), room))
                .child(button("worktree-browse-tab", "Manage", "", !self.creating).track_focus(&tabs[0]).debug_selector(|| "worktree-browse-tab".to_string()).toggled(!self.creating).on_click(cx.listener(|this, _, window, cx| this.switch_form(false, window, cx))))
                .child(button("worktree-create-tab", "Create worktree…", "plus", self.creating).track_focus(&tabs[1]).debug_selector(|| "worktree-create-tab".to_string()).toggled(self.creating).on_click(cx.listener(|this, _, window, cx| this.switch_form(true, window, cx))))
                .child(button("refresh-worktrees", "Refresh", "refresh", false).track_focus(&tabs[2]).debug_selector(|| "refresh-worktrees".to_string()).disabled(self.pending).on_click(cx.listener(|this, _, window, cx| this.refresh(window, cx)))))
            .when(self.pending, |element| element.child(div().flex().gap_2().on_children_prepainted(self.content.controls(vec![None, Some(self.cancel_read.handle().clone())], room)).child(label("worktree-loading", "Reading worktree identities and content…").min_w_0().text_size(appearance::ui_text(12.))).child(button("cancel-worktree-read", "Cancel", "", false).track_focus(self.cancel_read.handle()).debug_selector(|| "cancel-worktree-read".to_string()).on_click(cx.listener(|this, _, window, cx| { this.cancel(); this.leave_loading_row(window, cx); cx.notify(); })))))
            .children(self.error.as_ref().map(|error| error_line("worktree-error", error, Some(appearance::ui_text(12.)), window, cx).ml(TEXT_INSET).text_color(rgb(p.warning))))
            .when(!self.creating, |element| element
                // Each first field stands in the ring's room, given back
                // through its margin, so revealing it shows its ring whole.
                .child(div().on_children_prepainted(self.content.control(filter, room)).py(room).my(-room).child(Input::new(&self.filter).aria_label("Filter worktrees by branch or path").cleanable(true)))
                // Past its height, as where a half tile leaves it one row,
                // the list cues the rest with its scrollbar, and a row Tab
                // moves onto scrolls into view with its ring.
                .child(div().debug_selector(|| "managed-worktree-entries".into()).on_children_prepainted(show_list).flex().flex_col().min_h_0().map(|entries| if trees.is_empty() { entries.flex_shrink_0() } else { entries.min_h(rows_floor) }).child(cue.list(div().on_children_prepainted(cue.observe(reveal)).id("managed-worktree-list").debug_selector(|| "managed-worktree-list".into()).max_h(px(190.) + room * 2.).p(room).m(-room).overflow_y_scroll().track_scroll(self.rows.scroll()).flex().flex_col().gap(room + ROW_RING_CLEARANCE).children(trees.iter().take(100).zip(rows).enumerate().map(|(index, (tree, focus))| {
                    let tree = tree.clone(); let selected = self.selected.as_ref() == Some(&tree.path); let text = format!("{} · {}{}{}", tree.branch.as_deref().unwrap_or("Detached HEAD"), tree.path.display(), if tree.locked { " · Locked" } else { "" }, if tree.prunable { " · Missing or stale" } else { "" });
                    worktree_row(index, text, selected, p).track_focus(&focus).on_click(cx.listener(move |this, _, window, cx| this.select(tree.clone(), window, cx)))
                })).when(trees.is_empty() && !self.pending, |element| element.child(div().py_3().ml(TEXT_INSET).child(empty_state::EmptyState::new("worktrees-empty", "No worktrees match this filter").block(cx)))), "managed-worktree-scrollbar").min_h_0()))
                .when(trees.len() > 100, |element| element.child(label("worktrees-match-limit", "Showing 100 matches. Narrow the filter to find another worktree.").text_size(appearance::ui_text(12.))))
                .when_some(self.details.as_ref(), |element, details| {
                    let details = details.clone(); let path = details.tree.path.clone(); let finder = path.clone(); let editor = path.clone();
                    element.child(div().flex().flex_col().gap_2()
                        .child(label("worktree-selected-identity", format!("{}{} · {}\n{}", details.tree.branch.as_deref().unwrap_or("Detached HEAD"), if details.main { " · Main worktree" } else if details.current { " · Current worktree" } else { "" }, short_oid(&details.tree.oid), details.tree.path.display())).text_size(appearance::ui_text(12.)))
                        .child(label("worktree-selected-status", if details.missing { "Folder missing or unavailable".into() } else { format!("{} · {}{}", counted(details.changed_files, "changed/untracked file", "changed/untracked files"), counted(details.ignored_files, "ignored file", "ignored files"), if details.removal_blocked.is_none() { " · Clean" } else { "" }) }).text_size(appearance::ui_text(12.)))
                        .when(details.force_removal_blocked.is_none(), |element| element.when_some(details.removal_blocked.as_ref(), |element, reason| element.child(label("worktree-removal-protection", reason.clone()).text_size(appearance::ui_text(12.)).text_color(rgb(p.muted)))))
                        .child(div().flex().flex_wrap().gap_2().on_children_prepainted(self.content.controls(actions.iter().cloned().map(Some).collect(), room))
                            .child(refusing(button("open-managed-worktree", "Open in GitTurtle", "", false).track_focus(&actions[0]), "open-managed-worktree", details.missing || details.current, details.missing || details.current).on_click(cx.listener(move |this, _, window, cx| { if this.owner.can_act_on(this.repo.path(), cx) { window.close_dialog(cx); this.owner.open_worktree(path.clone(), window, cx); } })))
                            .child(button("reveal-managed-worktree", if cfg!(target_os = "macos") { "Finder" } else { "Files" }, "", false).track_focus(&actions[1]).disabled(details.missing).on_click(move |_, _, cx| cx.reveal_path(&finder)))
                            .child(refusing(button("edit-managed-worktree", "Editor", "", false).track_focus(&actions[2]).debug_selector(|| "edit-managed-worktree".into()), "edit-managed-worktree", details.missing, details.missing).on_click(cx.listener(move |this, _, window, cx| { if this.unavailable(cx).0 { return; } this.owner.open_worktree_editor(editor.clone(), window, cx); })))
                            .child(button("remove-managed-worktree", "Remove worktree…", "", false).track_focus(&actions[3]).debug_selector(|| "remove-managed-worktree".to_string()).map(|remove| refusing(remove, "remove-managed-worktree", details.removal_blocked.is_some(), details.removal_blocked.is_some())).on_click(cx.listener(|this, _, window, cx| this.remove(RemovalMode::Ordinary, window, cx))))
                            .child(button("force-remove-managed-worktree", "Force remove worktree…", "", false).track_focus(&actions[4]).debug_selector(|| "force-remove-managed-worktree".to_string()).when(!dimmed && details.force_removal_blocked.is_none(), |button| button.text_color(rgb(p.removed))).map(|remove| refusing(remove, "force-remove-managed-worktree", details.force_removal_blocked.is_some(), details.force_removal_blocked.is_some())).on_click(cx.listener(|this, _, window, cx| this.remove(RemovalMode::Force, window, cx)))))
                        .when_some(details.force_removal_blocked.as_ref(), |element, reason| element.child(label("worktree-force-removal-protection", format!("Force removal unavailable: {reason}")).debug_selector(|| "worktree-force-removal-protection".into()).text_size(appearance::ui_text(12.)).text_color(rgb(p.muted)))))
                }))
            .when(self.creating, |element| element
                .child(div().flex().gap_2().on_children_prepainted(self.content.controls(kinds.iter().cloned().map(Some).collect(), room)).children([(false, "Existing branch", "worktree-existing-branch"), (true, "New branch", "worktree-new-branch")].into_iter().zip(kinds).map(|((new, name, selector), focus)| button(name, name, "", self.new_branch == new).track_focus(&focus).debug_selector(move || selector.to_string()).toggled(self.new_branch == new).disabled(self.pending).on_click(cx.listener(move |this, _, _, cx| this.set_new_branch(new, cx))))))
                .child(label("worktree-branch-label", if self.new_branch { "New branch name" } else { "Choose a local branch" }).text_size(appearance::ui_text(12.)))
                .child(div().on_children_prepainted(self.content.control(branch_field, room)).py(room).my(-room).child(Input::new(&self.branch).aria_label("Worktree branch name")))
                // A choice Tab moves onto scrolls into the list's view with
                // its ring, and the content shows the list.
                .when(!self.new_branch, |element| element.child(div().debug_selector(|| "worktree-branch-entries".into()).on_children_prepainted(show_choices).flex().flex_col().min_h_0().map(|entries| if choices.is_empty() { entries.flex_shrink_0() } else { entries.min_h(choices_floor) }).child(choice_cue.list(div().on_children_prepainted(choice_cue.observe(reveal_choice)).id("worktree-branch-choices").debug_selector(|| "worktree-branch-choices".into()).max_h(px(140.) + room * 2.).p(room).m(-room).overflow_y_scroll().track_scroll(self.choices.scroll()).flex().flex_col().gap_1().children(choices.iter().zip(choice_focus).enumerate().map(|(index, (branch, focus))| {
                    let name = branch.name.clone(); let occupied = self.trees.iter().any(|tree| tree.branch.as_deref() == Some(&name));
                    button(("worktree-branch-choice", index), format!("{}{}", name, if occupied { " · In use" } else { "" }), "", false).track_focus(&focus).debug_selector(move || format!("worktree-branch-choice-{index}")).disabled(occupied || self.pending).on_click(cx.listener(move |this, _, window, cx| { this.branch.update(cx, |input, cx| input.set_value(name.clone(), window, cx)); cx.notify(); }))
                })).when(choices.is_empty(), |element| element.child(label("worktree-branches-empty", "No local branch matches. Create a new branch or change the name.").text_size(appearance::ui_text(12.)))), "worktree-branch-choices-scrollbar").min_h_0())))
                .when(self.new_branch, |element| element.child(label("worktree-start-label", "Start from local branch, tag, or commit").text_size(appearance::ui_text(12.))).child(div().on_children_prepainted(self.content.control(start_field, room)).child(Input::new(&self.start).aria_label("New worktree starting revision"))))
                // The rest of the form, laid out as the content's own
                // children are, so that its controls report where they lie.
                .child(div().flex().flex_col().gap_3().on_children_prepainted(self.content.controls(vec![None, Some(parent_action.clone()), Some(folder_field), None, Some(review_action.clone())], room))
                    .child(label("worktree-parent", format!("Parent folder: {}", self.parent.display())).text_size(appearance::ui_text(12.)))
                    .child(button("choose-worktree-parent", "Choose parent folder…", "folder", false).track_focus(&parent_action).debug_selector(|| "choose-worktree-parent".to_string()).disabled(self.pending).on_click(cx.listener(|this, _, window, cx| this.choose_parent(window, cx))))
                    .child(Input::new(&self.folder).aria_label("New worktree folder name"))
                    .child(label("worktree-destination-rule", "Choose a new folder inside the parent. Existing folders and branches checked out elsewhere are protected. Review the resolved branch and destination before creating.").text_size(appearance::ui_text(12.)).text_color(rgb(p.muted)))
                    .child(refusing(button("review-create-worktree", "Review worktree…", "", false).track_focus(&review_action).debug_selector(|| "review-create-worktree".to_string()), "review-create-worktree", false, false).on_click(cx.listener(|this, _, window, cx| this.prepare_create(window, cx)))))));
        // The content's scrollbar stands in the dialog's side padding, beside
        // the content and its ring room, as the Reflog's does, and paints
        // only while the content overflows.
        div()
            .relative()
            .min_h_0()
            .flex()
            .flex_col()
            .child(content)
            .child(
                div()
                    .debug_selector(|| "worktree-manager-scrollbar".into())
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right(-gpui_kit::component::scroll::Scrollbar::width() - room)
                    .w(gpui_kit::component::scroll::Scrollbar::width())
                    .child(
                        gpui_kit::component::scroll::Scrollbar::vertical(self.content.scroll())
                            .id("worktree-manager-scrollbar")
                            .mode(gpui_kit::component::scroll::ScrollbarMode::Always)
                            .viewport_from_layout(),
                    ),
            )
    }
}
