//! Transient native branch and remote workflows. All Git preparation runs on
//! the serialized worker; confirmations retain the exact repository and plan.
use crate::*;
#[cfg(test)]
use focus_reveal::FocusReveal;
use gitturtle_core::{
    BranchCommand, BranchPlan, DeleteRemoteBranchPlan, RemoteConfig, WriteCommand,
};
pub(crate) use gitturtle_recovery_ui::branch_actions::{
    BranchActionsHost, BranchChoice, BranchChooser, BranchForm, BranchFormMode,
    BranchPreparationFailure, BranchPrepare, CHOICE_LIMIT, ChoicePurpose, DETACHED, ELSEWHERE,
    NOT_READ, NOT_READ_SUBJECT, NOT_READ_WAY_BACK, OCCUPIED_REMEDY, PREPARING, Prepared, READING,
    RemoteChoice, RemoteForm, RemoteManager, UNAVAILABLE, UNAVAILABLE_REASON, UNAVAILABLE_WAY_BACK,
    append_names, path_list, picker_item, short_reference, show_branch_chooser_dialog,
    show_branch_form, show_remote_form, show_remote_manager_dialog,
};
#[cfg(test)]
pub(crate) use gitturtle_recovery_ui::branch_actions::{PICKER_ITEMS, PICKER_LABEL, PickerItem};
use gpui_kit::component::{
    WindowExt,
    dialog::{Cancel, Confirm},
    menu::PopupMenu,
};
use gpui_kit::prelude::FluentBuilder;
use std::rc::Rc;

type PreparationFailure = BranchPreparationFailure;

#[derive(Clone)]
pub(super) struct AppBranchActionsHost(WeakEntity<GitTurtle>);

impl BranchActionsHost for AppBranchActionsHost {
    fn is_active_repository_idle(&self, path: Option<&std::path::Path>, cx: &App) -> bool {
        self.0.upgrade().is_some_and(|owner| {
            let this = owner.read(cx);
            this.path.as_deref() == path
                && this.page == AppPage::Repository
                && this.operation_busy.is_none()
        })
    }

    fn is_same_path(&self, path: Option<&std::path::Path>, cx: &App) -> bool {
        self.0
            .upgrade()
            .is_some_and(|owner| owner.read(cx).path.as_deref() == path)
    }

    fn open_branch_form(&self, mode: BranchFormMode, window: &mut Window, cx: &mut App) {
        if let Some(owner) = self.0.upgrade() {
            owner.update(cx, |this, cx| this.open_branch_form(mode, window, cx));
        }
    }

    fn open_contextual_branch(
        &self,
        name: String,
        confirm: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(owner) = self.0.upgrade() {
            owner.update(cx, |this, cx| {
                this.open_contextual_branch(name, confirm, window, cx);
            });
        }
    }

    fn prepare_integration(
        &self,
        reference: String,
        rebase: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(owner) = self.0.upgrade() {
            owner.update(cx, |this, cx| {
                this.prepare_integration(reference, rebase, window, cx);
            });
        }
    }

    fn prepare_upstream(
        &self,
        plan: Arc<BranchPlan>,
        reference: Option<String>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(owner) = self.0.upgrade() {
            owner.update(cx, |this, cx| {
                this.prepare_upstream(plan, reference, window, cx);
            });
        }
    }

    fn open_remote_form(
        &self,
        expected: Option<Arc<RemoteConfig>>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(owner) = self.0.upgrade() {
            owner.update(cx, |this, cx| this.open_remote_form(expected, window, cx));
        }
    }

    fn prepare_remote_remove(&self, config: Arc<RemoteConfig>, window: &mut Window, cx: &mut App) {
        if let Some(owner) = self.0.upgrade() {
            owner.update(cx, |this, cx| {
                this.prepare_remote_remove(config, window, cx);
            });
        }
    }

    fn read_branch_action_recovering(
        &self,
        path: Option<&std::path::Path>,
        prepare: BranchPrepare,
        on_failure: Option<BranchPreparationFailure>,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let Some(owner) = self.0.upgrade() else {
            return false;
        };
        owner.update(cx, |this, cx| {
            if this.path.as_deref() != path {
                return false;
            }
            this.read_branch_action_recovering(move |repo| prepare(&repo), on_failure, window, cx)
        })
    }
}

/// What the branch picker's text ([`PickerText`]) is made of, borrowed from
/// the window's state, so a frame compares it with what each kept text was
/// built from without building anything: the picker cloned the branch's
/// name and formatted its label, accessible name and tooltip in every
/// frame, only to draw the same text. The text is built again only when one
/// of these changes ([`GitTurtle::branch_picker`]); it holds every form the
/// bars draw ([`PickerForm`]), so a resize, a text size or the compact bar
/// builds nothing. These are everything [`PickerText::build`] reads: a
/// detached HEAD's commit decides the picker's edge, as
/// `RepositoryEdge::of` finds a detached HEAD exactly where no branch is
/// checked out and HEAD has a commit, and no other edge changes its text.
#[derive(PartialEq)]
struct PickerInputs<'a> {
    /// Whether the shown tab is marked, where the picker says so in place of
    /// a branch from before (`GitTurtle::header_status`).
    unavailable: bool,
    /// Whether the working status is not read yet, where the branch is the
    /// one the accepted snapshot found checked out, if any
    /// (`GitTurtle::working_status_unread`).
    reading: bool,
    /// Where the working status is not read and no read of it runs, what
    /// its last read failed with, which the picker says in place of a
    /// branch or a detached HEAD (`GitTurtle::working_status_not_read`).
    not_read: Option<Cow<'a, str>>,
    /// The branch checked out, if any.
    branch: Option<Cow<'a, str>>,
    /// HEAD's commit where no branch is checked out.
    detached: Option<Cow<'a, str>>,
    /// The word a switch chosen from the menu, or a tracking branch created
    /// from it, confirms with while it confirms
    /// ([`GitTurtle::picker_confirmation`]).
    done: Option<&'static str>,
}

impl PickerInputs<'_> {
    /// These inputs as a key a cache keeps, owning what they borrowed.
    fn owned(&self) -> PickerInputs<'static> {
        let text = |text: &Cow<str>| Cow::Owned(String::from(&**text));
        PickerInputs {
            unavailable: self.unavailable,
            reading: self.reading,
            not_read: self.not_read.as_ref().map(text),
            branch: self.branch.as_ref().map(text),
            detached: self.detached.as_ref().map(text),
            done: self.done,
        }
    }
}

/// The forms the bars draw the branch picker in, by the index of its label
/// in [`PickerText::labels`].
#[derive(Clone, Copy)]
enum PickerForm {
    /// The full action bar.
    Full,
    /// The compact bar's row.
    Compact,
    /// The compact bar's row where its repository edge has no room for its
    /// line (`empty_state::EdgeForm::glyph`).
    Narrow,
}

/// The branch picker's text, as [`PickerInputs`] make it, each string
/// shared, so a frame hands it to the picker without copying it.
struct PickerText {
    /// The label in each [`PickerForm`].
    labels: [SharedString; 3],
    /// The accessible name, the same in every form.
    name: SharedString,
    /// The tooltip, and in the [`PickerForm::Narrow`] form, where a detached
    /// HEAD's line leaves for the picker, which carries the line's advice
    /// after its name.
    tooltip: SharedString,
    narrow_tooltip: SharedString,
}

impl PickerText {
    /// The picker's text for `inputs` in every form, built only when they
    /// change ([`PICKER_TEXTS`]).
    fn build(inputs: &PickerInputs) -> Self {
        #[cfg(test)]
        PICKER_TEXTS_BUILT.with(|built| built.set(built.get() + 1));
        if inputs.unavailable {
            let label = SharedString::from(UNAVAILABLE);
            let tooltip =
                SharedString::from(format!("{UNAVAILABLE_REASON} · {UNAVAILABLE_WAY_BACK}"));
            return Self {
                labels: [label.clone(), label.clone(), label],
                name: "Current branch unavailable".into(),
                narrow_tooltip: tooltip.clone(),
                tooltip,
            };
        }
        if let Some(failure) = inputs.not_read.as_deref() {
            // No status read and none being read, as after a read that
            // failed: the picker claims no branch and no detached HEAD,
            // saying the failure and the way back.
            let label = SharedString::from(NOT_READ);
            let tooltip = SharedString::from(format!("{failure} · {NOT_READ_WAY_BACK}"));
            return Self {
                labels: [label.clone(), label.clone(), label],
                name: format!("Current branch not read. {NOT_READ_WAY_BACK}").into(),
                narrow_tooltip: tooltip.clone(),
                tooltip,
            };
        }
        if inputs.reading && inputs.branch.is_none() {
            // The snapshot found no branch checked out, and no status read
            // yet says whether HEAD is detached: the picker claims neither.
            let label = SharedString::from(READING);
            let tooltip: SharedString = format!(
                "{} · Switch branch and repository actions",
                crate::workspace::READING_WORKING_TREE
            )
            .into();
            return Self {
                labels: [label.clone(), label.clone(), label],
                name: "Current branch not read yet. Switch or manage branches".into(),
                narrow_tooltip: tooltip.clone(),
                tooltip,
            };
        }
        let branch: SharedString =
            String::from(inputs.branch.as_deref().unwrap_or("Detached HEAD")).into();
        // Detached, HEAD is a commit, and the picker says which, as
        // "Detached HEAD at" its short ID. In the compact bar, whose line
        // then says only "Detached", its label is that ID, whole where
        // "Detached HEAD" would be cut, and where even that line has no
        // room the picker says "Detached" in its place: one commit glyph and
        // the word (`empty_state::RepositoryEdge::compact_branch`).
        let edge =
            (inputs.detached.as_deref()).map(|oid| crate::empty_state::RepositoryEdge::Detached {
                oid: oid.to_owned(),
            });
        let named: SharedString = match inputs.detached.as_deref() {
            Some(oid) => format!("Detached HEAD at {}", short_oid(oid)).into(),
            None => branch.clone(),
        };
        let label = |narrow| {
            (edge.as_ref())
                .and_then(|edge| edge.compact_branch(narrow))
                .map_or_else(|| branch.clone(), SharedString::from)
        };
        // Where the line leaves for the picker, which says its word, the
        // picker's tooltip carries the line's advice after its name.
        let advice = (edge.as_ref())
            .filter(|edge| edge.glyph().is_none())
            .map(|edge| edge.advice());
        let tooltip = |advice: Option<&str>| -> SharedString {
            match (inputs.done, advice) {
                (Some(done), _) => format!("{done} · {branch}"),
                (None, Some(advice)) => {
                    format!("{named} · {advice} · Switch branch and repository actions")
                }
                (None, None) => format!("{named} · Switch branch and repository actions"),
            }
            .into()
        };
        Self {
            labels: [branch.clone(), label(false), label(true)],
            name: format!("Current branch: {named}. Switch or manage branches").into(),
            tooltip: tooltip(None),
            narrow_tooltip: tooltip(advice),
        }
    }
}

/// The branch picker's text as drawn lately, by what it is made of.
type PickerTexts = std::cell::RefCell<crate::views::Measured<PickerInputs<'static>, PickerText>>;

thread_local! {
    /// The branch picker's text as drawn lately, by what it is made of
    /// ([`GitTurtle::branch_picker`]).
    static PICKER_TEXTS: PickerTexts = const { std::cell::RefCell::new(crate::views::Measured::new()) };
}

#[cfg(test)]
thread_local! {
    /// How many times the branch picker's text was built
    /// ([`PickerText::build`]), for a test.
    pub(crate) static PICKER_TEXTS_BUILT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[derive(Default)]
pub(super) struct State {
    generation: u64,
    task: Option<Task<()>>,
    /// Whether the running preparation's outcome is no longer wanted
    /// ([`GitTurtle::dismiss_branch_action`]).
    dismissed: bool,
    /// Whether Changes asked for the running preparation, which History
    /// shown again drops rather than wants again
    /// ([`GitTurtle::branch_action_asked_in_changes`]).
    asked_in_changes: bool,
    /// The list of the chooser or remote manager opened last, for tests.
    #[cfg(test)]
    list: Option<FocusReveal>,
    /// The search field of the chooser or remote manager opened last, for
    /// tests.
    #[cfg(test)]
    query: Option<Entity<InputState>>,
}

#[derive(Clone, Copy)]
enum MenuAction {
    ManageCurrent,
    ManageLocal,
    Track,
    Merge,
    Rebase,
    InteractiveRebase,
    Remotes,
    FetchPrune,
    FetchAll,
    FetchAllPrune,
    Tags,
    Worktrees,
    CompareRevisions,
    QuickFile,
    Activity,
    Reflog,
}

impl GitTurtle {
    pub(super) fn cancel_branch_action(&mut self) {
        self.branch_actions.generation = self.branch_actions.generation.wrapping_add(1);
        self.branch_actions.task = None;
        self.branch_actions.dismissed = false;
        if self.operation_busy == Some(PREPARING) {
            self.operation_busy = None;
        }
    }

    /// Drops what the running preparation brings while its read still ends,
    /// as Changes opens over the view that asked for it, or wants it again
    /// (`dismissed` false) as that view shows again
    /// ([`Self::dismiss_recovery_read`]).
    pub(super) fn dismiss_branch_action(&mut self, dismissed: bool) {
        self.branch_actions.dismissed = dismissed && self.branch_actions.task.is_some();
    }

    /// Whether the running preparation is one Changes asked for, as its
    /// branch picker's actions ask: History shown again drops it rather
    /// than want what it brings, which would open over History
    /// ([`Self::recovery_asked_in_changes`]).
    pub(super) fn branch_action_asked_in_changes(&self) -> bool {
        self.branch_actions.task.is_some() && self.branch_actions.asked_in_changes
    }

    /// The branch picker's control, without its menu
    /// ([`Self::render_branch_picker`]): its glyph, label, name and tooltip,
    /// which a test reads as the window writes them. `compact`, in the
    /// action bar's compact row, it is a 28 px control that gives up its
    /// width, truncating the branch name, before its row wraps, and at most
    /// `most` wide where given: the room the ahead and behind counts leave
    /// it (`GitTurtle::sync_fit`). `narrow` where the bar's repository edge
    /// has no room for its line (`empty_state::EdgeForm::glyph`).
    pub(crate) fn branch_picker(
        &self,
        compact: bool,
        narrow: bool,
        most: Option<Pixels>,
        cx: &mut Context<Self>,
    ) -> Button {
        let status = self.header_status();
        let unavailable = self.shown_tab_unavailable();
        let not_read = self.working_status_not_read();
        let inputs = PickerInputs {
            unavailable,
            reading: self.working_status_unread(),
            not_read: not_read.then(|| Cow::Borrowed(self.working_read_failure())),
            branch: status
                .and_then(|status| status.branch.as_deref())
                .or_else(|| self.unread_branch())
                .map(Cow::Borrowed),
            detached: status
                .filter(|status| status.branch.is_none())
                .and_then(|status| status.head.as_deref())
                .map(Cow::Borrowed),
            done: (!unavailable)
                .then(|| self.picker_confirmation(cx))
                .flatten(),
        };
        let form = match (compact, narrow) {
            (false, _) => PickerForm::Full,
            (true, false) => PickerForm::Compact,
            (true, true) => PickerForm::Narrow,
        };
        // The picker's text, built only when what it is made of changes
        // ([`PickerInputs`]), in every form the bars draw.
        let (label, name, tooltip) = PICKER_TEXTS.with_borrow_mut(|texts| {
            let text =
                texts.get_where(|kept| *kept == inputs, || inputs.owned(), PickerText::build);
            let tooltip = match form {
                PickerForm::Narrow => &text.narrow_tooltip,
                PickerForm::Full | PickerForm::Compact => &text.tooltip,
            };
            (
                text.labels[form as usize].clone(),
                text.name.clone(),
                tooltip.clone(),
            )
        });
        // Detached, HEAD is a commit: the picker draws the commit glyph in
        // both bars, where the full bar drew the branch glyph beside
        // "Detached HEAD" ([`PickerText::build`]).
        let symbol = if inputs.done.is_some() {
            "icons/check.svg"
        } else if inputs.detached.is_some() {
            "icons/commit.svg"
        } else {
            "icons/branch.svg"
        };
        #[cfg(test)]
        PICKER_LABEL.with(|drawn| drawn.replace(Some(label.to_string())));
        crate::views::note_control_icon(&"current-branch".into(), symbol);
        crate::views::note_control_tooltip(&"current-branch".into(), &tooltip);
        Button::new("current-branch")
            .debug_selector(|| "current-branch".into())
            .secondary()
            .h(crate::appearance::ui_size(if compact { 28. } else { 34. }))
            .when(compact, |button| button.flex_shrink(1.))
            .px_3()
            .max_w(most.map_or(px(280.), |most| most.min(px(280.))))
            .text_size(crate::appearance::ui_text(12.))
            .font_weight(FontWeight::MEDIUM)
            .label(label)
            .icon(Icon::default().path(symbol).size(px(16.)))
            .dropdown_caret(true)
            // Its menu opens until a write looks busy, offering none of the
            // items the write refuses; only then does the picker look
            // unavailable (`workspace::BusyLook`). It dimmed the moment any
            // write started, a quick Stage's too. A marked tab has no
            // branches to offer: its list would be the ones from before;
            // nor one whose status is not read and is not being read, whose
            // menu would claim a current branch, or none.
            .map(|picker| {
                workspace::refusing(
                    picker,
                    || "current-branch".into(),
                    false,
                    unavailable || not_read || self.operation_shown().is_some(),
                )
            })
            .accessibility_label(name)
            .tooltip(tooltip)
    }

    /// The word the branch picker confirms with while a switch chosen from
    /// its menu confirms, once the picker names the branch it switched to:
    /// the check takes the branch icon's place and the tooltip says
    /// Switched, while the label, the width and the name stay
    /// (`copy_feedback`). A tracking branch created and switched to
    /// confirms the same way, its tooltip saying Created. Each mark hashes
    /// what it confirms, so a frame that asks allocates nothing.
    fn picker_confirmation(&self, cx: &App) -> Option<&'static str> {
        let branch = (self.work_status.as_ref())
            .and_then(|status| status.branch.as_deref())
            .unwrap_or("Detached HEAD");
        [
            (
                workspace::confirmations::picker_created(&self.path, branch),
                workspace::confirmations::CREATE,
            ),
            (
                workspace::confirmations::picker(&self.path, branch),
                workspace::confirmations::SWITCH,
            ),
        ]
        .into_iter()
        .find_map(|(mark, action)| copy_feedback::confirmed(&mark, cx).then_some(action.done))
    }

    /// Replaces the existing picker ([`Self::branch_picker`]); its frequent
    /// switch actions remain first.
    pub(super) fn render_branch_picker(
        &self,
        compact: bool,
        narrow: bool,
        most: Option<Pixels>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let owner = cx.entity().downgrade();
        self.branch_picker(compact, narrow, most, cx)
            .app_menu(move |mut menu, _, cx| {
                let Some(view) = owner.upgrade() else {
                    return menu;
                };
                let this = view.read(cx);
                let path = this.path.clone();
                // Read as it opens: a write refuses every item but Activity
                // until its reload lands, and each item it refuses says why
                // in the room its command leaves, as every menu that follows
                // writes does (`native_accessibility::waiting_item`). They
                // once refused with nothing to say why.
                let wait = this.menu_wait();
                // The branch the picker names: while the status is not read
                // yet, the one the accepted snapshot found checked out. The
                // menu once offered it as a branch to switch to, with no
                // current branch and no settings for it.
                let current = this
                    .work_status
                    .as_ref()
                    .and_then(|status| status.branch.as_deref())
                    .or_else(|| this.unread_branch());
                let query = this.branch_name.read(cx).value().trim().to_lowercase();
                menu = menu
                    .label(if query.is_empty() {
                        "Switch branch".to_owned()
                    } else {
                        format!("Branches matching “{query}”")
                    })
                    .max_h(px(430.))
                    .scrollable(true);
                let find_owner = owner.clone();
                let find_path = path.clone();
                #[cfg(test)]
                PICKER_ITEMS.with(|items| items.borrow_mut().clear());
                menu = picker_item(
                    menu,
                    native_accessibility::waiting_item("Find or create a branch…", false, wait)
                        .on_click(move |_, window, cx| {
                            let _ = find_owner.update(cx, |this, cx| {
                                if this.path == find_path
                                    && this.page == AppPage::Repository
                                    && this.operation_busy.is_none()
                                {
                                    this.git_actions_open = true;
                                    this.branch_name.read(cx).focus_handle(cx).focus(window, cx);
                                    cx.notify();
                                }
                            });
                        }),
                )
                .separator();
                let candidates: Vec<_> = this
                    .branches
                    .iter()
                    .filter(|branch| {
                        !branch.remote
                            && Some(branch.name.as_str()) != current
                            && (query.is_empty() || branch.name.to_lowercase().contains(&query))
                    })
                    .take(CHOICE_LIMIT + 1)
                    .collect();
                // The current branch is ticked and cannot be switched to,
                // being the state already, and says so beside its name,
                // "Current branch", heard as "main, current branch", so the
                // menu keys rest on it (`native_accessibility::detailed_item`).
                // Ticked and refused with nothing to say why, it was passed
                // over, and a screen reader never heard which branch was
                // current.
                if let Some(current) = current {
                    menu = picker_item(
                        menu,
                        native_accessibility::detailed_item(current.to_owned(), "Current branch")
                            .checked(true),
                    );
                }
                for branch in candidates.iter().take(CHOICE_LIMIT) {
                    let name = branch.name.clone();
                    let occupied = this
                        .worktrees
                        .iter()
                        .any(|tree| tree.branch.as_deref() == Some(name.as_str()));
                    let owner = owner.clone();
                    let path = path.clone();
                    // A branch another worktree has checked out cannot be
                    // switched to here, and its row says so beside its name,
                    // "Another worktree", which no write's end changes; the
                    // menu keys rest on it, so its reason is heard
                    // (`native_accessibility::detailed_item`). Drawn as
                    // "<name> · another worktree", one disabled label, it
                    // was passed over, and a screen reader never reached it.
                    // Its name adds the way to that branch: the worktree
                    // that has it, which Worktrees… opens.
                    let item = if occupied {
                        native_accessibility::detailed_item(name.clone(), "Another worktree")
                            .accessibility_label(format!(
                                "{name}, another worktree. {OCCUPIED_REMEDY}"
                            ))
                    } else {
                        native_accessibility::waiting_item(name.clone(), false, wait)
                    };
                    // Choices beside the ticked current branch, announced as
                    // unticked check items.
                    menu = picker_item(
                        menu,
                        item.checked(false).on_click(move |_, window, cx| {
                            let _ = owner.update(cx, |this, cx| {
                                if this.path == path && this.page == AppPage::Repository {
                                    let origin =
                                        workspace::confirmations::picker(&this.path, &name);
                                    this.write_from(
                                        WriteCommand::Checkout {
                                            branch: name.clone(),
                                        },
                                        "Switching branch…",
                                        Some(origin.into()),
                                        window,
                                        cx,
                                    );
                                }
                            });
                        }),
                    );
                }
                if candidates.len() > CHOICE_LIMIT {
                    menu = menu.label("Showing 40 branches · Find to narrow the list");
                }
                if candidates.is_empty() {
                    menu = menu.label("No other matching local branches");
                }
                menu = menu.separator();
                if current.is_some() {
                    menu = add_menu_action(
                        menu,
                        "Current branch settings…",
                        MenuAction::ManageCurrent,
                        &owner,
                        &path,
                        wait,
                    );
                }
                menu = add_menu_action(
                    menu,
                    "Manage another branch…",
                    MenuAction::ManageLocal,
                    &owner,
                    &path,
                    wait,
                );
                menu = add_menu_action(
                    menu,
                    "Create from a remote branch…",
                    MenuAction::Track,
                    &owner,
                    &path,
                    wait,
                );
                // Whether an operation is in progress is the status read's
                // to say.
                if current.is_some()
                    && !this.working_status_unread()
                    && this.integration_state.is_none()
                {
                    menu = add_menu_action(
                        menu.separator(),
                        "Merge a branch…",
                        MenuAction::Merge,
                        &owner,
                        &path,
                        wait,
                    );
                    menu = add_menu_action(
                        menu,
                        "Rebase onto a branch…",
                        MenuAction::Rebase,
                        &owner,
                        &path,
                        wait,
                    );
                    menu = add_menu_action(
                        menu,
                        "Edit local commits…",
                        MenuAction::InteractiveRebase,
                        &owner,
                        &path,
                        wait,
                    );
                }
                menu = add_menu_action(
                    menu.separator(),
                    "Tags…",
                    MenuAction::Tags,
                    &owner,
                    &path,
                    wait,
                );
                menu = add_menu_action(
                    menu,
                    "GitTurtle activity…",
                    MenuAction::Activity,
                    &owner,
                    &path,
                    wait,
                );
                menu = add_menu_action(
                    menu,
                    "Compare revisions…",
                    MenuAction::CompareRevisions,
                    &owner,
                    &path,
                    wait,
                );
                menu = add_menu_action(
                    menu,
                    "Quick Open File…",
                    MenuAction::QuickFile,
                    &owner,
                    &path,
                    wait,
                );
                menu = add_menu_action(
                    menu,
                    "Worktrees…",
                    MenuAction::Worktrees,
                    &owner,
                    &path,
                    wait,
                );
                menu = add_menu_action(
                    menu,
                    "Local reflog & recovery…",
                    MenuAction::Reflog,
                    &owner,
                    &path,
                    wait,
                );
                if !this.remotes.is_empty() {
                    let remote_name = this.remote_name.read(cx).value().trim().to_owned();
                    let prune_label: SharedString = if remote_name.is_empty() {
                        "Fetch remote (prune)".into()
                    } else {
                        format!("Fetch {remote_name} (prune)").into()
                    };
                    menu = menu.separator();
                    let owner_prune = owner.clone();
                    let path_prune = path.clone();
                    menu = menu.item(
                        native_accessibility::waiting_item(prune_label, false, wait).on_click(
                            move |_, window, cx| {
                                let _ = owner_prune.update(cx, |this, cx| {
                                    if this.path == path_prune && this.page == AppPage::Repository {
                                        this.branch_menu_action(MenuAction::FetchPrune, window, cx);
                                    }
                                });
                            },
                        ),
                    );
                    menu = add_menu_action(
                        menu,
                        "Fetch all remotes",
                        MenuAction::FetchAll,
                        &owner,
                        &path,
                        wait,
                    );
                    menu = add_menu_action(
                        menu,
                        "Fetch all remotes (prune)",
                        MenuAction::FetchAllPrune,
                        &owner,
                        &path,
                        wait,
                    );
                }
                add_menu_action(
                    menu,
                    "Manage remotes…",
                    MenuAction::Remotes,
                    &owner,
                    &path,
                    wait,
                )
            })
            // A write's start or end builds the open menu again.
            .follows_writes(cx.entity().downgrade())
            .into_any_element()
    }

    fn branch_menu_action(
        &mut self,
        action: MenuAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            MenuAction::ManageCurrent => {
                if let Some(name) = (self.work_status.as_ref())
                    .and_then(|status| status.branch.as_deref())
                    .or_else(|| self.unread_branch())
                    .map(str::to_owned)
                {
                    self.open_contextual_branch(name, false, window, cx);
                }
            }
            MenuAction::ManageLocal => self.choose_branch(ChoicePurpose::Manage, window, cx),
            MenuAction::Track => self.choose_branch(ChoicePurpose::Track, window, cx),
            MenuAction::Merge => {
                self.choose_branch(ChoicePurpose::Integrate { rebase: false }, window, cx)
            }
            MenuAction::Rebase => {
                self.choose_branch(ChoicePurpose::Integrate { rebase: true }, window, cx)
            }
            MenuAction::InteractiveRebase => self.open_interactive_rebase(None, window, cx),
            MenuAction::Remotes => self.open_remote_manager(window, cx),
            MenuAction::FetchPrune => self.fetch_remote_with_prune(true, window, cx),
            MenuAction::FetchAll => self.fetch_all_remotes(false, window, cx),
            MenuAction::FetchAllPrune => self.fetch_all_remotes(true, window, cx),
            MenuAction::Tags => self.open_tags(window, cx),
            MenuAction::Activity => self.open_activity(window, cx),
            MenuAction::CompareRevisions => self.open_revision_comparison(window, cx),
            MenuAction::QuickFile => self.open_quick_file(window, cx),
            MenuAction::Worktrees => self.open_worktree_manager(window, cx),
            MenuAction::Reflog => {
                self.open_reflog_browser(window, cx);
            }
        }
    }

    pub(super) fn open_contextual_branch(
        &mut self,
        name: String,
        remote: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.read_branch_action(
            move |repo| {
                if remote {
                    let branch = repo
                        .branches()?
                        .into_iter()
                        .find(|branch| branch.remote && branch.name == name)
                        .ok_or_else(|| {
                            anyhow::anyhow!("This remote branch changed; refresh the branch list.")
                        })?;
                    Ok(Prepared::Remote {
                        reference: format!("refs/remotes/{}", branch.name),
                        oid: branch.oid,
                    })
                } else {
                    Ok(Prepared::Local(Arc::new(repo.branch_plan(&name)?)))
                }
            },
            window,
            cx,
        );
    }

    fn choose_branch(
        &mut self,
        purpose: ChoicePurpose,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.read_branch_action(
            move |repo| {
                let current = repo.status()?.branch;
                let choices = repo
                    .branches()?
                    .into_iter()
                    .filter(|branch| match &purpose {
                        ChoicePurpose::Track => branch.remote,
                        ChoicePurpose::Manage => !branch.remote,
                        ChoicePurpose::Integrate { .. } => {
                            branch.remote || Some(&branch.name) != current.as_ref()
                        }
                        ChoicePurpose::Upstream(selected) => {
                            branch.remote || branch.name != selected.name
                        }
                    })
                    .map(|branch| BranchChoice {
                        reference: format!(
                            "refs/{}/{}",
                            if branch.remote { "remotes" } else { "heads" },
                            branch.name
                        ),
                        search: branch.name.to_lowercase(),
                        name: branch.name,
                        oid: branch.oid,
                        remote: branch.remote,
                    })
                    .collect();
                Ok(Prepared::Choices {
                    purpose,
                    choices: Arc::new(choices),
                })
            },
            window,
            cx,
        );
    }

    /// Opens the remote manager, or with `remotes` false the branch
    /// manager's chooser, as the Branch menu does, and hands back the read
    /// that fills its list, for tests outside this module to await.
    #[cfg(test)]
    pub(crate) fn open_manager(
        &mut self,
        remotes: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Task<()>> {
        if remotes {
            self.open_remote_manager(window, cx);
        } else {
            self.choose_branch(ChoicePurpose::Manage, window, cx);
        }
        self.branch_actions.task.take()
    }

    fn open_remote_manager(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.read_branch_action(
            |repo| {
                Ok(Prepared::Remotes(Arc::new(
                    repo.remote_configs()?
                        .into_iter()
                        .map(|config| RemoteChoice {
                            search: config.name.to_lowercase(),
                            config: Arc::new(config),
                        })
                        .collect(),
                )))
            },
            window,
            cx,
        );
    }

    fn read_branch_action(
        &mut self,
        prepare: impl FnOnce(GitRepository) -> anyhow::Result<Prepared> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.read_branch_action_recovering(prepare, None, window, cx)
    }

    fn read_branch_action_recovering(
        &mut self,
        prepare: impl FnOnce(GitRepository) -> anyhow::Result<Prepared> + Send + 'static,
        on_failure: Option<PreparationFailure>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.operation_busy.is_some() || self.page != AppPage::Repository {
            return false;
        }
        let Some(repo) = self.repository.clone() else {
            return false;
        };
        let path = repo.path().to_owned();
        self.cancel_branch_action();
        let generation = self.branch_actions.generation;
        self.branch_actions.asked_in_changes = self.mode == WorkspaceMode::Working;
        self.operation_busy = Some(PREPARING);
        self.operation_error = None;
        let response = self.operations.submit_read(move || prepare(repo));
        self.branch_actions.task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = response.await.unwrap_or_else(|_| {
                Err(anyhow::anyhow!(
                    "Branch preparation was interrupted. Open the action again."
                ))
            });
            let _ = this.update_in(cx, |this, window, cx| {
                if this.branch_actions.generation != generation {
                    return;
                }
                // Ended, it no longer runs: Changes opened after it drops no
                // plan (`dismiss_branch_action`), as a recovery's end does.
                this.branch_actions.task = None;
                if this.operation_busy == Some(PREPARING) {
                    this.operation_busy = None;
                }
                this.read_deferred_working(window, cx);
                if this.path.as_ref() != Some(&path)
                    || this.page != AppPage::Repository
                    || this.branch_actions.dismissed
                {
                    cx.notify();
                    return;
                }
                match result {
                    Ok(prepared) => this.show_prepared_branch_action(prepared, window, cx),
                    Err(error) => {
                        if let Some(on_failure) = on_failure {
                            on_failure(format!("{error:#}"), window, cx);
                        } else {
                            this.operation_error = Some(crate::views::OperationFailure::of(&error));
                        }
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
        true
    }

    fn show_prepared_branch_action(
        &mut self,
        prepared: Prepared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match prepared {
            Prepared::Confirmation {
                title,
                explanation,
                action,
                command,
            } => self.confirm_git_write(title, explanation, action, command, window, cx),
            Prepared::Local(plan) => self.show_local_branch(plan, window, cx),
            Prepared::Rename(plan) => {
                self.open_branch_form(BranchFormMode::Rename(plan), window, cx)
            }
            Prepared::ForceDelete(plan) => self.confirm_branch_force_delete(plan, window, cx),
            Prepared::DeleteRemoteBranch(plan) => {
                self.confirm_remote_branch_delete(plan, window, cx)
            }
            Prepared::Remote { reference, oid } => {
                self.show_remote_branch(reference, oid, window, cx)
            }
            Prepared::Choices { purpose, choices } => {
                let host: Rc<dyn BranchActionsHost> =
                    Rc::new(AppBranchActionsHost(cx.entity().downgrade()));
                let path = self.path.clone();
                let title = purpose.title();
                let chooser =
                    cx.new(|cx| BranchChooser::new(host, path, purpose, choices, window, cx));
                #[cfg(test)]
                {
                    self.branch_actions.list = Some(chooser.read(cx).list.clone());
                    self.branch_actions.query = Some(chooser.read(cx).query.clone());
                }
                show_branch_chooser_dialog(title, chooser, window, cx);
            }
            Prepared::Remotes(remotes) => {
                let host: Rc<dyn BranchActionsHost> =
                    Rc::new(AppBranchActionsHost(cx.entity().downgrade()));
                let path = self.path.clone();
                let manager = cx.new(|cx| RemoteManager::new(host, path, remotes, window, cx));
                #[cfg(test)]
                {
                    self.branch_actions.list = Some(manager.read(cx).list.clone());
                    self.branch_actions.query = Some(manager.read(cx).query.clone());
                }
                show_remote_manager_dialog(manager, window, cx);
            }
        }
    }

    fn show_local_branch(
        &mut self,
        plan: Arc<BranchPlan>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let owner = cx.entity().downgrade();
        let path = self.path.clone();
        let current = plan.current_branch.as_deref() == Some(plan.name.as_str());
        let can_delete = plan.checked_out_in.is_empty() && plan.unmerged_commits == Some(0);
        let own_path = self.path.as_deref();
        let other_worktree = plan
            .checked_out_in
            .iter()
            .any(|tree| Some(tree.as_path()) != own_path);
        // Why each action that changes the branch is unavailable, and the
        // way to it: a branch another worktree has checked out is renamed
        // and tracked from there.
        let elsewhere = |change: &str| {
            other_worktree.then(|| format!("{ELSEWHERE} {change} from that worktree."))
        };
        let rename_refused = elsewhere("Rename it");
        let upstream_refused = elsewhere("Change its upstream");
        // With none set there is nothing to remove from any worktree.
        let clear_refused = plan
            .upstream
            .is_none()
            .then(|| "No upstream is set. Change upstream… sets one.".to_owned())
            .or_else(|| elsewhere("Remove its upstream"));
        let delete_refused = if !plan.checked_out_in.is_empty() {
            Some(format!(
                "Checked out in {}. Switch that worktree to another branch before deleting.",
                path_list(&plan.checked_out_in)
            ))
        } else if let Some(count) = plan.unmerged_commits.filter(|count| *count > 0) {
            Some(format!(
                "{} outside {}. Merge or preserve that work before deleting this branch.",
                crate::counted(count, "commit is", "commits are"),
                plan.merge_target
                    .as_ref()
                    .map_or("HEAD", |target| short_reference(&target.name))
            ))
        } else if can_delete {
            None
        } else {
            Some("No retained target is available to verify safe deletion. Create or select a branch that contains these commits first.".to_owned())
        };
        window.open_alert_dialog(cx, move |dialog, window, cx| {
            let p = palette(cx);
            let rename = Arc::clone(&plan);
            let upstream = Arc::clone(&plan);
            let clear_upstream = Arc::clone(&plan);
            let delete = Arc::clone(&plan);
            let force_delete = Arc::clone(&plan);
            let force_delete_refused = (!plan.checked_out_in.is_empty()).then(|| {
                format!(
                    "Checked out in {}. Switch that worktree to another branch before force deleting.",
                    path_list(&plan.checked_out_in)
                )
            });
            let show_force_delete = !can_delete;
            let source = format!("refs/heads/{}", plan.name);
            let mut actions = div().flex().flex_wrap().gap_2()
                .child(dialog_action("rename-branch", "Rename…", &owner, &path, rename_refused.clone(), move |this, window, cx| this.open_branch_form(BranchFormMode::Rename(Arc::clone(&rename)), window, cx)))
                .child(dialog_action("choose-upstream", "Change upstream…", &owner, &path, upstream_refused.clone(), move |this, window, cx| this.choose_branch(ChoicePurpose::Upstream(Arc::clone(&upstream)), window, cx)))
                .child(dialog_action("remove-upstream", "Remove upstream…", &owner, &path, clear_refused.clone(), move |this, window, cx| this.prepare_upstream(Arc::clone(&clear_upstream), None, window, cx)))
                .child(dialog_action("delete-branch", "Delete branch…", &owner, &path, delete_refused.clone(), move |this, window, cx| this.prepare_branch_delete(Arc::clone(&delete), window, cx)))
                .when(show_force_delete, |actions| {
                    actions.child(dialog_action(
                        "force-delete-branch",
                        "Force delete branch…",
                        &owner,
                        &path,
                        force_delete_refused.clone(),
                        move |this, window, cx| {
                            this.prepare_branch_force_delete(Arc::clone(&force_delete), window, cx)
                        },
                    ))
                });
            if !current && plan.current_branch.is_some() {
                let merge_source = source.clone();
                actions = actions.child(dialog_action("merge-selected-branch", "Merge into current…", &owner, &path, None, move |this, window, cx| this.prepare_integration(merge_source.clone(), false, window, cx)))
                    .child(dialog_action("rebase-selected-branch", "Rebase current onto this…", &owner, &path, None, move |this, window, cx| this.prepare_integration(source.clone(), true, window, cx)));
            }
            let deletion_note = if let Some(reason) = &delete_refused {
                format!("{reason}{}", if other_worktree { " Rename and upstream changes belong in that worktree." } else { "" })
            } else if let Some(target) = &plan.merge_target { format!("All commits are retained by {}.", short_reference(&target.name)) } else { "No retained target is available to verify safe deletion. Create or select a branch that contains these commits first.".into() };
            let metadata = format!("{}{} · {}", if current { "Current branch · " } else { "" }, short_oid(&plan.oid), plan.upstream.as_deref().map_or("No upstream".into(), |upstream| format!("Tracks {}", short_reference(upstream))));
            let content = div().flex().flex_col().gap_3()
                .child(div().text_size(crate::appearance::ui_text(12.)).text_color(rgb(p.muted)).child(metadata))
                .child(div().text_size(crate::appearance::ui_text(12.)).child(deletion_note))
                .child(actions);
            dialog.title(plan.name.clone()).width(appearance::dialog_width(px(560.), window)).max_h(appearance::dialog_max_height(window)).child(content)
                .footer(crate::tags::dialog_footer("Done", None))
        });
    }

    fn show_remote_branch(
        &mut self,
        reference: String,
        oid: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let owner = cx.entity().downgrade();
        let path = self.path.clone();
        // Merging or rebasing needs a branch to change: detached, each says
        // so and how to get one.
        let detached = self
            .work_status
            .as_ref()
            .and_then(|status| status.branch.as_ref())
            .is_none()
            .then(|| DETACHED.to_owned());
        let delete_target = self.split_remote_branch_ref(&reference);
        window.open_alert_dialog(cx, move |dialog, window, cx| {
            let p = palette(cx);
            let tracking_ref = reference.clone();
            let merge_ref = reference.clone();
            let rebase_ref = reference.clone();
            let delete_target = delete_target.clone();
            let actions = div()
                .flex()
                .flex_wrap()
                .gap_2()
                .child(dialog_action(
                    "track-remote-branch",
                    "Create local tracking branch…",
                    &owner,
                    &path,
                    None,
                    move |this, window, cx| {
                        this.open_branch_form(
                            BranchFormMode::Track(tracking_ref.clone()),
                            window,
                            cx,
                        )
                    },
                ))
                .child(dialog_action(
                    "merge-remote-branch",
                    "Merge into current…",
                    &owner,
                    &path,
                    detached.clone(),
                    move |this, window, cx| {
                        this.prepare_integration(merge_ref.clone(), false, window, cx)
                    },
                ))
                .child(dialog_action(
                    "rebase-remote-branch",
                    "Rebase current onto this…",
                    &owner,
                    &path,
                    detached.clone(),
                    move |this, window, cx| {
                        this.prepare_integration(rebase_ref.clone(), true, window, cx)
                    },
                ))
                .when_some(delete_target, |actions, (remote, branch)| {
                    actions.child(dialog_action(
                        "delete-remote-branch",
                        "Delete remote branch…",
                        &owner,
                        &path,
                        None,
                        move |this, window, cx| {
                            this.prepare_remote_branch_delete(
                                remote.clone(),
                                branch.clone(),
                                window,
                                cx,
                            )
                        },
                    ))
                });
            let content = div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .text_size(crate::appearance::ui_text(12.))
                        .text_color(rgb(p.muted))
                        .child(format!(
                            "Locally available remote branch · {}",
                            short_oid(&oid)
                        )),
                )
                .child(actions);
            dialog
                .title(short_reference(&reference).to_owned())
                .width(appearance::dialog_width(px(540.), window))
                .max_h(appearance::dialog_max_height(window))
                .child(content)
                .footer(crate::tags::dialog_footer("Done", None))
        });
    }

    fn open_branch_form(
        &mut self,
        mode: BranchFormMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let host: Rc<dyn BranchActionsHost> =
            Rc::new(AppBranchActionsHost(cx.entity().downgrade()));
        let path = self.path.clone();
        let initial = match &mode {
            BranchFormMode::Rename(plan) => plan.name.clone(),
            BranchFormMode::CreateAt(_) => String::new(),
            BranchFormMode::Track(reference) => {
                let branch = reference.strip_prefix("refs/remotes/").unwrap_or(reference);
                self.remotes
                    .iter()
                    .filter_map(|remote| {
                        branch
                            .strip_prefix(&format!("{}/", remote.name))
                            .map(|name| (remote.name.len(), name))
                    })
                    .max_by_key(|(length, _)| *length)
                    .map(|(_, name)| name.to_owned())
                    .unwrap_or_else(|| {
                        branch
                            .split_once('/')
                            .map_or(branch, |(_, name)| name)
                            .to_owned()
                    })
            }
        };
        let form = cx.new(|cx| BranchForm::new(host, path, mode, initial, window, cx));
        show_branch_form(form, window, cx);
    }

    fn prepare_branch_delete(
        &mut self,
        expected: Arc<BranchPlan>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.read_branch_action(move |repo| {
            let plan = repo.branch_plan(&expected.name)?;
            anyhow::ensure!(plan == *expected, "This branch changed; open its actions again.");
            anyhow::ensure!(plan.checked_out_in.is_empty() && plan.unmerged_commits == Some(0), "Switch away from this branch and preserve its unmerged commits before deleting it.");
            let target = plan.merge_target.as_ref().map_or("HEAD", |target| short_reference(&target.name));
            Ok(Prepared::Confirmation { title: format!("Delete local branch {}", plan.name),
                explanation: format!("Delete the local branch label {} at {}. Its commits are retained by {target}. Working files and remote branches remain available.", plan.name, short_oid(&plan.oid)),
                action: "Delete branch", command: WriteCommand::Branch(BranchCommand::Delete { plan }.into()) })
        }, window, cx);
    }

    fn prepare_branch_force_delete(
        &mut self,
        expected: Arc<BranchPlan>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.read_branch_action(move |repo| {
            let plan = repo.branch_plan(&expected.name)?;
            anyhow::ensure!(plan == *expected, "This branch changed; open its actions again.");
            anyhow::ensure!(
                plan.checked_out_in.is_empty(),
                "This branch is checked out in a worktree; switch that worktree to another branch before force deleting it."
            );
            Ok(Prepared::ForceDelete(Arc::new(plan)))
        }, window, cx);
    }

    pub(super) fn split_remote_branch_ref(&self, reference: &str) -> Option<(String, String)> {
        let stripped = reference.strip_prefix("refs/remotes/").unwrap_or(reference);
        if let Some((remote, branch)) = self
            .remotes
            .iter()
            .filter_map(|remote| {
                stripped
                    .strip_prefix(&format!("{}/", remote.name))
                    .filter(|branch| !branch.is_empty())
                    .map(|branch| (remote.name.len(), remote.name.clone(), branch.to_owned()))
            })
            .max_by_key(|(len, _, _)| *len)
            .map(|(_, remote, branch)| (remote, branch))
        {
            return Some((remote, branch));
        }
        stripped
            .split_once('/')
            .filter(|(remote, branch)| !remote.is_empty() && !branch.is_empty())
            .map(|(remote, branch)| (remote.to_owned(), branch.to_owned()))
    }

    pub(super) fn prepare_named_integration(
        &mut self,
        branch: String,
        rebase: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prepare_integration(format!("refs/heads/{branch}"), rebase, window, cx);
    }

    pub(super) fn open_create_branch_at(
        &mut self,
        start_point: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.operation_busy.is_some() || self.page != AppPage::Repository {
            return;
        }
        self.open_branch_form(BranchFormMode::CreateAt(start_point), window, cx);
    }

    pub(super) fn open_branch_rename_named(
        &mut self,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.read_branch_action(
            move |repo| Ok(Prepared::Rename(Arc::new(repo.branch_plan(&name)?))),
            window,
            cx,
        );
    }

    pub(super) fn open_branch_delete_named(
        &mut self,
        name: String,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.read_branch_action(
            move |repo| {
                let plan = repo.branch_plan(&name)?;
                anyhow::ensure!(
                    plan.checked_out_in.is_empty(),
                    "This branch is checked out in a worktree; switch that worktree to another branch before deleting it."
                );
                if force || plan.unmerged_commits != Some(0) {
                    Ok(Prepared::ForceDelete(Arc::new(plan)))
                } else {
                    let target = plan
                        .merge_target
                        .as_ref()
                        .map_or("HEAD", |target| short_reference(&target.name));
                    Ok(Prepared::Confirmation {
                        title: format!("Delete local branch {}", plan.name),
                        explanation: format!(
                            "Delete the local branch label {} at {}. Its commits are retained by {target}. Working files and remote branches remain available.",
                            plan.name,
                            short_oid(&plan.oid)
                        ),
                        action: "Delete branch",
                        command: WriteCommand::Branch(BranchCommand::Delete { plan }.into()),
                    })
                }
            },
            window,
            cx,
        );
    }

    pub(super) fn open_remote_branch_track_named(
        &mut self,
        reference: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let full = if reference.starts_with("refs/remotes/") {
            reference
        } else {
            format!("refs/remotes/{reference}")
        };
        self.open_branch_form(BranchFormMode::Track(full), window, cx);
    }

    pub(super) fn prepare_remote_branch_delete(
        &mut self,
        remote: String,
        remote_branch: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.read_branch_action(
            move |repo| {
                Ok(Prepared::DeleteRemoteBranch(Arc::new(
                    repo.delete_remote_branch_plan(&remote, &remote_branch)?,
                )))
            },
            window,
            cx,
        );
    }

    fn confirm_branch_force_delete(
        &mut self,
        plan: Arc<BranchPlan>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use std::{cell::Cell, rc::Rc};
        let owner = cx.entity().downgrade();
        let path = self.path.clone();
        let requested = Rc::new(Cell::new(false));
        let submitted = Rc::new(Cell::new(false));
        window.open_alert_dialog(cx, move |dialog, window, cx| {
            let p = palette(cx);
            let owner = owner.clone();
            let path = path.clone();
            let plan = Arc::clone(&plan);
            let requested = requested.clone();
            let request_click = requested.clone();
            let submitted = submitted.clone();
            let copy_oid = plan.oid.clone();
            let oid_mark = copy_feedback::Mark::new("copy-force-delete-oid", plan.oid.as_str());
            let unmerged_summary = match plan.unmerged_commits {
                Some(count) if count > 0 => format!(
                    "{} not reachable from {} (for example, after a squash merge or unpushed local work).",
                    crate::counted(count, "commit is", "commits are"),
                    plan.merge_target
                        .as_ref()
                        .map_or("HEAD", |target| short_reference(&target.name))
                ),
                Some(0) => "All commits are already reachable from its merge target.".into(),
                _ => "No merge target is available to verify reachability.".into(),
            };
            let content = div()
                .flex()
                .flex_col()
                .gap_3()
                .text_size(crate::appearance::ui_text(12.))
                .child(
                    div()
                        .p_3()
                        .rounded_lg()
                        .border_1()
                        .border_color(rgb(p.warning))
                        .bg(rgb(p.panel))
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            native_accessibility::text(
                                "force-delete-warning",
                                format!("Force delete '{}' (git branch -D)", plan.name),
                            )
                            .font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(native_accessibility::text(
                            "force-delete-unmerged",
                            unmerged_summary,
                        ))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .child(
                                    native_accessibility::text(
                                        "force-delete-tip-oid",
                                        format!("Tip commit · {}", short_oid(&plan.oid)),
                                    )
                                    .min_w_0()
                                    .text_size(crate::appearance::ui_text(11.))
                                    .text_color(rgb(p.muted)),
                                )
                                .child(
                                    copy_feedback::copy_button(oid_mark.clone(), "Copy SHA", "", cx)
                                        .on_click(move |_, window, cx| {
                                            copy_feedback::copy(
                                                window,
                                                cx,
                                                Some(oid_mark.clone()),
                                                "tip SHA",
                                                copy_oid.clone(),
                                            );
                                        }),
                                ),
                        ),
                )
                .child(
                    native_accessibility::text(
                        "force-delete-reflog-note",
                        "Commits remain recoverable via Git reflog until garbage collection. Working files and remote branches are unchanged.",
                    )
                    .text_color(rgb(p.muted)),
                );
            let submit_owner = owner.clone();
            let submit_path = path.clone();
            let submit_plan = Arc::clone(&plan);
            let request_key = request_click.clone();
            dialog
                .kind(DialogKind::Alert)
                .title(native_accessibility::dialog_title(
                    "force-delete-branch-title",
                    format!("Force delete local branch {}?", plan.name),
                ))
                .width(appearance::dialog_width(px(580.), window))
                .max_h(appearance::dialog_max_height(window))
                .child(content)
                .footer(
                    gpui_kit::component::dialog::DialogFooter::new()
                        .child(
                            crate::tags::dialog_cancel("cancel-force-delete-branch", "Cancel")
                                .debug_selector(|| "cancel-force-delete-branch".into())
                                .on_action(|_: &Confirm, window, cx| {
                                    window.dispatch_action(Box::new(Cancel), cx);
                                })
                                .on_click(|_, window, cx| {
                                    window.dispatch_action(Box::new(Cancel), cx);
                                }),
                        )
                        .child(crate::workspace::dialog_refusing(
                            owner,
                            path,
                            move |refused, dimmed| {
                                let req_key = request_key.clone();
                                let req_click = request_click;
                                button(
                                    "confirm-force-delete-branch",
                                    "Force delete branch",
                                    "",
                                    false,
                                )
                                .danger()
                                .debug_selector(|| "confirm-force-delete-branch".into())
                                .map(|btn| {
                                    crate::workspace::refusing(
                                        btn,
                                        || "confirm-force-delete-branch".into(),
                                        refused,
                                        dimmed,
                                    )
                                })
                                .on_action(move |_: &Confirm, _, cx| {
                                    if !refused {
                                        req_key.set(true);
                                        cx.propagate();
                                    }
                                })
                                .on_click(move |_, window, cx| {
                                    if !refused {
                                        req_click.set(true);
                                        window.dispatch_action(
                                            Box::new(Confirm { secondary: false }),
                                            cx,
                                        );
                                    }
                                })
                                .into_any_element()
                            },
                        )),
                )
                .on_ok(move |_, window, cx| {
                    if !requested.replace(false) || submitted.get() {
                        return false;
                    }
                    submitted.set(true);
                    let _ = submit_owner.update(cx, |this, cx| {
                        if this.path == submit_path
                            && this.page == AppPage::Repository
                            && this.operation_busy.is_none()
                        {
                            this.write(
                                WriteCommand::Branch(
                                    BranchCommand::ForceDelete {
                                        plan: (*submit_plan).clone(),
                                    }
                                    .into(),
                                ),
                                "Force deleting branch…",
                                window,
                                cx,
                            );
                        }
                    });
                    true
                })
        });
    }

    fn confirm_remote_branch_delete(
        &mut self,
        plan: Arc<DeleteRemoteBranchPlan>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use std::{cell::Cell, rc::Rc};
        let owner = cx.entity().downgrade();
        let path = self.path.clone();
        let requested = Rc::new(Cell::new(false));
        let submitted = Rc::new(Cell::new(false));
        window.open_alert_dialog(cx, move |dialog, window, cx| {
            let p = palette(cx);
            let owner = owner.clone();
            let path = path.clone();
            let plan = Arc::clone(&plan);
            let requested = requested.clone();
            let request_click = requested.clone();
            let submitted = submitted.clone();
            let display_url = crate::workspace::display_remote_url(&plan.remote_url);
            let content = div()
                .flex()
                .flex_col()
                .gap_3()
                .text_size(crate::appearance::ui_text(12.))
                .child(
                    div()
                        .p_3()
                        .rounded_lg()
                        .border_1()
                        .border_color(rgb(p.warning))
                        .bg(rgb(p.panel))
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            native_accessibility::text(
                                "delete-remote-branch-target",
                                format!("{}/{}", plan.remote, plan.remote_branch),
                            )
                            .font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(
                            native_accessibility::text(
                                "delete-remote-branch-url",
                                format!("Destination · {display_url}"),
                            )
                            .text_size(crate::appearance::ui_text(11.))
                            .text_color(rgb(p.muted)),
                        )
                        .child(
                            native_accessibility::text(
                                "delete-remote-branch-lease",
                                format!("Expected remote tip · {}", plan.expected_remote_oid),
                            )
                            .text_size(crate::appearance::ui_text(11.))
                            .text_color(rgb(p.muted)),
                        ),
                )
                .child(
                    native_accessibility::text(
                        "delete-remote-branch-note",
                        "This explicit network action deletes the branch on the remote only if it still points to the reviewed commit (exact lease). Local branches and working files are unchanged.",
                    )
                    .text_color(rgb(p.muted)),
                );
            let submit_owner = owner.clone();
            let submit_path = path.clone();
            let submit_plan = Arc::clone(&plan);
            let request_key = request_click.clone();
            dialog
                .kind(DialogKind::Alert)
                .title(native_accessibility::dialog_title(
                    "delete-remote-branch-title",
                    format!("Delete remote branch {}/{}?", plan.remote, plan.remote_branch),
                ))
                .width(appearance::dialog_width(px(580.), window))
                .max_h(appearance::dialog_max_height(window))
                .child(content)
                .footer(
                    gpui_kit::component::dialog::DialogFooter::new()
                        .child(
                            crate::tags::dialog_cancel("cancel-delete-remote-branch", "Cancel")
                                .debug_selector(|| "cancel-delete-remote-branch".into())
                                .on_action(|_: &Confirm, window, cx| {
                                    window.dispatch_action(Box::new(Cancel), cx);
                                })
                                .on_click(|_, window, cx| {
                                    window.dispatch_action(Box::new(Cancel), cx);
                                }),
                        )
                        .child(crate::workspace::dialog_refusing(
                            owner,
                            path,
                            move |refused, dimmed| {
                                let req_key = request_key.clone();
                                let req_click = request_click;
                                button(
                                    "confirm-delete-remote-branch",
                                    "Delete remote branch",
                                    "",
                                    false,
                                )
                                .danger()
                                .debug_selector(|| "confirm-delete-remote-branch".into())
                                .map(|btn| {
                                    crate::workspace::refusing(
                                        btn,
                                        || "confirm-delete-remote-branch".into(),
                                        refused,
                                        dimmed,
                                    )
                                })
                                .on_action(move |_: &Confirm, _, cx| {
                                    if !refused {
                                        req_key.set(true);
                                        cx.propagate();
                                    }
                                })
                                .on_click(move |_, window, cx| {
                                    if !refused {
                                        req_click.set(true);
                                        window.dispatch_action(
                                            Box::new(Confirm { secondary: false }),
                                            cx,
                                        );
                                    }
                                })
                                .into_any_element()
                            },
                        )),
                )
                .on_ok(move |_, window, cx| {
                    if !requested.replace(false) || submitted.get() {
                        return false;
                    }
                    submitted.set(true);
                    let _ = submit_owner.update(cx, |this, cx| {
                        if this.path == submit_path
                            && this.page == AppPage::Repository
                            && this.operation_busy.is_none()
                        {
                            this.write(
                                WriteCommand::Branch(
                                    BranchCommand::DeleteRemote {
                                        plan: (*submit_plan).clone(),
                                    }
                                    .into(),
                                ),
                                "Deleting remote branch…",
                                window,
                                cx,
                            );
                        }
                    });
                    true
                })
        });
    }

    fn prepare_upstream(
        &mut self,
        expected: Arc<BranchPlan>,
        upstream: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.read_branch_action(move |repo| {
            let plan = repo.upstream_plan(&expected.name, upstream.as_deref())?;
            anyhow::ensure!(plan.branch == *expected, "This branch changed; review its tracking relationship again.");
            let (title, explanation, action) = if let Some(reference) = &plan.upstream_ref {
                (format!("Set upstream for {}", plan.branch.name), format!("Track {} from local branch {}. Ahead/behind counts and future pull defaults will use this relationship. This updates local configuration and does not fetch or push.", short_reference(reference), plan.branch.name), "Set upstream")
            } else {
                (format!("Remove upstream from {}", plan.branch.name), format!("Remove {} as the upstream for {}. Future pulls need an explicit destination. The branch and its commits stay in place.", plan.branch.upstream.as_deref().map_or("the current target", short_reference), plan.branch.name), "Remove upstream")
            };
            Ok(Prepared::Confirmation { title, explanation, action, command: WriteCommand::Branch(BranchCommand::SetUpstream { plan }.into()) })
        }, window, cx);
    }

    pub(super) fn open_remote_form(
        &mut self,
        expected: Option<Arc<RemoteConfig>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let host: Rc<dyn BranchActionsHost> =
            Rc::new(AppBranchActionsHost(cx.entity().downgrade()));
        let path = self.path.clone();
        let form = cx.new(|cx| RemoteForm::new(host, path, expected, window, cx));
        show_remote_form(form, window, cx);
    }

    fn prepare_remote_remove(
        &mut self,
        expected: Arc<RemoteConfig>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.read_branch_action(move |repo| {
            let current = repo.remote_configs()?.into_iter().find(|remote| remote.name == expected.name)
                .ok_or_else(|| anyhow::anyhow!("This remote no longer exists; refresh the remote list."))?;
            anyhow::ensure!(current == *expected, "The remote or its tracking references changed; review it again.");
            let mut explanation = format!("Remove local configuration for {}. The remote server is unchanged.\n\n{} will be disconnected; {} will be removed. Local branches and working files stay in place.", current.name, crate::counted(current.upstream_branches.len(), "upstream relationship", "upstream relationships"), crate::counted(current.tracking_refs.len(), "unshared remote-tracking reference", "unshared remote-tracking references"));
            append_names(&mut explanation, "Upstream branches", current.upstream_branches.iter().map(String::as_str));
            append_names(&mut explanation, "Remote-tracking references", current.tracking_refs.iter().map(|reference| short_reference(&reference.name)));
            Ok(Prepared::Confirmation { title: format!("Remove remote {}", current.name), explanation, action: "Remove remote", command: WriteCommand::Branch(BranchCommand::RemoveRemote { expected: current }.into()) })
        }, window, cx);
    }
}

/// The branch picker's `action`, refused while `wait` holds why, a write
/// running or its reload yet to land as the menu was built: each action but
/// Activity refuses until then, saying why in the room its command leaves
/// (`native_accessibility::waiting_item`).
fn add_menu_action(
    mut menu: PopupMenu,
    label: &'static str,
    action: MenuAction,
    owner: &WeakEntity<GitTurtle>,
    path: &Option<PathBuf>,
    wait: Option<native_accessibility::MenuWait>,
) -> PopupMenu {
    let owner = owner.clone();
    let path = path.clone();
    let wait = wait.filter(|_| !matches!(action, MenuAction::Activity));
    menu = picker_item(
        menu,
        native_accessibility::waiting_item(label, false, wait).on_click(move |_, window, cx| {
            let _ = owner.update(cx, |this, cx| {
                if this.path == path && this.page == AppPage::Repository {
                    this.branch_menu_action(action, window, cx);
                }
            });
        }),
    );
    menu
}

fn dialog_action(
    id: &'static str,
    label: &'static str,
    owner: &WeakEntity<GitTurtle>,
    path: &Option<PathBuf>,
    refused: Option<String>,
    action: impl Fn(&mut GitTurtle, &mut Window, &mut Context<GitTurtle>) + 'static,
) -> impl IntoElement {
    let host: Rc<dyn BranchActionsHost> = Rc::new(AppBranchActionsHost(owner.clone()));
    let owner = owner.clone();
    gitturtle_recovery_ui::branch_actions::dialog_action(
        id,
        label,
        &host,
        path,
        refused,
        move |window, cx| {
            let _ = owner.update(cx, |this, cx| action(this, window, cx));
        },
    )
}

/// Opens Add remote with its push URLs and fetch refspecs shown and returns
/// its three line lists, for the prose fields' Tab regression in
/// `views::tests`.
#[cfg(test)]
pub(crate) fn open_remote_lists(
    app: &mut GitTurtle,
    window: &mut Window,
    cx: &mut Context<GitTurtle>,
) -> [(&'static str, Entity<TextareaState>); 3] {
    let host: Rc<dyn BranchActionsHost> = Rc::new(AppBranchActionsHost(cx.entity().downgrade()));
    let path = app.path.clone();
    let form = cx.new(|cx| {
        let mut form = RemoteForm::new(host, path, None, window, cx);
        form.inherit_push = false;
        form.advanced = true;
        form.store_refs = true;
        form
    });
    show_remote_form(form.clone(), window, cx);
    let form = form.read(cx);
    [
        ("the fetch URLs", form.fetch.clone()),
        ("the push URLs", form.push.clone()),
        ("the fetch refspecs", form.rules.clone()),
    ]
}

#[cfg(test)]
pub(crate) mod tests;
