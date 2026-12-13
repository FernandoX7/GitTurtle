//! Reusable branch and remote dialogs, choosers, forms, and action helpers.

use crate::host::{dialog_max_height, display_remote_url, short_oid, tab_leaves};
use crate::tags::DIALOG_FOOTER_GAP;
use gitturtle_core::{
    BranchCommand, BranchPlan, DeleteRemoteBranchPlan, GitRepository, RemoteConfig, WriteCommand,
};
use gitturtle_ui::{
    a11y::{self as native_accessibility, DrawnButton as _},
    appearance::{self, palette},
    controls::{button, edge_button, edge_row, ghost_pull, waiting_tooltip},
    counted,
    focus_reveal::{FocusReveal, Trigger},
    scroll_cue::{ScrollCue, dialog_footer},
};
use gpui_kit::{
    component::{
        Disableable as _, Icon, WindowExt,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
        menu::{PopupMenu, PopupMenuItem},
        scroll::{Scrollbar, ScrollbarMode},
    },
    prelude::FluentBuilder,
    *,
};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

pub const PREPARING: &str = "Preparing branch action…";
/// What the branch picker reads on a marked tab, in the mark's own word.
pub const UNAVAILABLE: &str = "Unavailable";
/// Why the branch picker, Fetch, Pull and Push refuse on a marked tab.
pub const UNAVAILABLE_REASON: &str = "Repository unavailable";
/// The way back from a marked tab, which the branch picker's tooltip names
/// after [`UNAVAILABLE_REASON`], in the words the mark's reason gives it.
pub const UNAVAILABLE_WAY_BACK: &str = "Refresh, or choose a repository with Open Repository";
/// What the branch picker reads while the working status is not read yet
/// and the accepted snapshot found no branch checked out.
pub const READING: &str = "Reading…";
/// What the branch picker reads where the working status is not read and
/// no read of it runs, as after a read that failed.
pub const NOT_READ: &str = "Not read";
/// What the branch picker's tooltip says there before the way back, where
/// no failure is known.
pub const NOT_READ_SUBJECT: &str = "Working tree not read";
/// The way back from a working status not read, which the branch picker's
/// tooltip names after the failure.
pub const NOT_READ_WAY_BACK: &str = "Refresh to read it again";
/// Why a branch dialog's action that changes the branch is unavailable for
/// a branch another worktree has checked out, before the way to it.
pub const ELSEWHERE: &str = "Checked out in another worktree.";
/// Why a remote branch's Merge into current… and Rebase current onto this…
/// are unavailable while HEAD is detached, and the way to them.
pub const DETACHED: &str = "HEAD is detached. Switch to a branch first.";
/// What a branch another worktree has checked out names as the way to it
/// in the branch picker's menu, after its reason.
pub const OCCUPIED_REMEDY: &str = "Open that worktree from Worktrees…";
pub const CHOICE_LIMIT: usize = 40;

pub type BranchPrepare = Box<dyn FnOnce(&GitRepository) -> anyhow::Result<Prepared> + Send>;
pub type BranchPreparationFailure = Box<dyn FnOnce(String, &mut Window, &mut App)>;

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// The label the branch picker last drew, for a test to read back.
    pub static PICKER_LABEL: std::cell::RefCell<Option<String>> =
        const { std::cell::RefCell::new(None) };
    /// Each item the branch picker's menu was last built with, in order
    /// ([`picker_item`]), for a test to walk every item it refuses.
    pub static PICKER_ITEMS: std::cell::RefCell<Vec<PickerItem>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// What a test reads of an item of the branch picker's menu
/// ([`PICKER_ITEMS`]).
#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Debug)]
pub struct PickerItem {
    /// The command it draws.
    pub label: String,
    /// The name assistive technology reads, where it says more.
    pub name: Option<String>,
    pub disabled: bool,
    /// Whether it states why it is refused, so the menu keys rest on it.
    pub reason_stated: bool,
    /// Whether it is a check item, and ticked.
    pub checked: Option<bool>,
}

#[cfg(any(test, feature = "test-support"))]
impl PickerItem {
    /// What a test reads of `item`, a command, as the branch picker's and
    /// the Git profile picker's menus note theirs; `None` for a label or a
    /// separator.
    pub fn of(item: &PopupMenuItem) -> Option<Self> {
        let (label, name, disabled, reason_stated, checked) = match item {
            PopupMenuItem::Item {
                label,
                disabled,
                checked,
                checkable,
                accessibility_label,
                reason_stated,
                ..
            } => (
                label.to_string(),
                accessibility_label,
                *disabled,
                *reason_stated,
                checkable.then_some(*checked),
            ),
            PopupMenuItem::ElementItem {
                name,
                disabled,
                checked,
                checkable,
                accessibility_label,
                reason_stated,
                ..
            } => (
                name.as_ref().map(ToString::to_string).unwrap_or_default(),
                accessibility_label,
                *disabled,
                *reason_stated,
                checkable.then_some(*checked),
            ),
            _ => return None,
        };
        Some(Self {
            label,
            name: name.as_ref().map(ToString::to_string),
            disabled,
            reason_stated,
            checked,
        })
    }
}

/// Adds `item` to the branch picker's `menu`, noting in a test build what
/// it says and whether it is refused with a reason ([`PICKER_ITEMS`]).
pub fn picker_item(menu: PopupMenu, item: PopupMenuItem) -> PopupMenu {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(noted) = PickerItem::of(&item) {
        PICKER_ITEMS.with(|items| items.borrow_mut().push(noted));
    }
    menu.item(item)
}

#[derive(Clone)]
pub enum ChoicePurpose {
    Track,
    Manage,
    Integrate { rebase: bool },
    Upstream(Arc<BranchPlan>),
}

impl ChoicePurpose {
    pub fn title(&self) -> String {
        match self {
            Self::Track => "Create a tracking branch".into(),
            Self::Manage => "Manage a local branch".into(),
            Self::Integrate { rebase: false } => "Choose a branch to merge".into(),
            Self::Integrate { rebase: true } => "Choose a new base".into(),
            Self::Upstream(branch) => format!("Upstream for {}", branch.name),
        }
    }
}

pub struct BranchChoice {
    pub name: String,
    pub reference: String,
    pub oid: String,
    pub remote: bool,
    pub search: String,
}

pub struct RemoteChoice {
    pub config: Arc<RemoteConfig>,
    pub search: String,
}

pub enum Prepared {
    Choices {
        purpose: ChoicePurpose,
        choices: Arc<Vec<BranchChoice>>,
    },
    Local(Arc<BranchPlan>),
    Rename(Arc<BranchPlan>),
    ForceDelete(Arc<BranchPlan>),
    DeleteRemoteBranch(Arc<DeleteRemoteBranchPlan>),
    Remote {
        reference: String,
        oid: String,
    },
    Remotes(Arc<Vec<RemoteChoice>>),
    Confirmation {
        title: String,
        explanation: String,
        action: &'static str,
        command: WriteCommand,
    },
}

#[derive(Clone)]
pub enum BranchFormMode {
    Rename(Arc<BranchPlan>),
    Track(String),
    CreateAt(String),
}

/// Host callback boundary for branch and remote UI components (`BranchChooser`,
/// `BranchForm`, `RemoteManager`, `RemoteForm`).
pub trait BranchActionsHost: 'static {
    fn is_active_repository_idle(&self, path: Option<&Path>, cx: &App) -> bool;
    fn is_same_path(&self, path: Option<&Path>, cx: &App) -> bool;
    fn open_branch_form(&self, mode: BranchFormMode, window: &mut Window, cx: &mut App);
    fn open_contextual_branch(
        &self,
        name: String,
        confirm: bool,
        window: &mut Window,
        cx: &mut App,
    );
    fn prepare_integration(
        &self,
        reference: String,
        rebase: bool,
        window: &mut Window,
        cx: &mut App,
    );
    fn prepare_upstream(
        &self,
        plan: Arc<BranchPlan>,
        reference: Option<String>,
        window: &mut Window,
        cx: &mut App,
    );
    fn open_remote_form(
        &self,
        expected: Option<Arc<RemoteConfig>>,
        window: &mut Window,
        cx: &mut App,
    );
    fn prepare_remote_remove(&self, config: Arc<RemoteConfig>, window: &mut Window, cx: &mut App);
    fn read_branch_action_recovering(
        &self,
        path: Option<&Path>,
        prepare: BranchPrepare,
        on_failure: Option<BranchPreparationFailure>,
        window: &mut Window,
        cx: &mut App,
    ) -> bool;
}

/// Puts focus on the search field of a dialog that has just opened.
pub fn focus_opened_search(search: &FocusHandle, window: &mut Window, cx: &mut App) {
    search.focus(window, cx);
    window.refresh();
}

/// A branch dialog's action `label`, unavailable while `refused` holds why.
pub fn dialog_action(
    id: &'static str,
    label: &'static str,
    host: &Rc<dyn BranchActionsHost>,
    path: &Option<PathBuf>,
    refused: Option<String>,
    action: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let host = Rc::clone(host);
    let path = path.clone();
    button(id, label, "", false)
        .debug_selector(move || id.into())
        .secondary()
        .disabled(refused.is_some())
        .when_some(refused, |action, reason| {
            let action = Described(action).aria_description(reason.clone()).0;
            waiting_tooltip(action, id, reason)
        })
        .on_click(move |_, window, cx| {
            if host.is_active_repository_idle(path.as_deref(), cx) {
                window.close_dialog(cx);
                action(window, cx);
            }
        })
        .node_recorded()
        .into_any_element()
}

/// A kit Button lent GPUI's stateful element methods for its accessible
/// description.
pub struct Described(pub Button);

impl InteractiveElement for Described {
    fn interactivity(&mut self) -> &mut gpui::Interactivity {
        self.0.interactivity()
    }
}

impl StatefulInteractiveElement for Described {}

pub fn short_reference(reference: &str) -> &str {
    reference
        .strip_prefix("refs/heads/")
        .or_else(|| reference.strip_prefix("refs/remotes/"))
        .unwrap_or(reference)
}

pub fn path_list(paths: &[PathBuf]) -> String {
    paths
        .iter()
        .map(|path| path.display().to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn append_names<'a>(text: &mut String, label: &str, names: impl Iterator<Item = &'a str>) {
    let names: Vec<_> = names.collect();
    if names.is_empty() {
        return;
    }
    text.push_str(&format!(
        "\n\n{label}:\n{}",
        names
            .iter()
            .take(12)
            .copied()
            .collect::<Vec<_>>()
            .join("\n")
    ));
    if names.len() > 12 {
        text.push_str(&format!("\n…and {} more", names.len() - 12));
    }
}

pub fn field_label(label: &'static str, cx: &App) -> AnyElement {
    div()
        .text_size(appearance::ui_text(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(palette(cx).text))
        .child(label)
        .into_any_element()
}

pub fn input_lines(value: &str) -> Vec<String> {
    value
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(str::to_owned)
        .collect()
}

pub fn show_branch_chooser_dialog(
    title: String,
    chooser: Entity<BranchChooser>,
    window: &mut Window,
    cx: &mut App,
) {
    let search = chooser.read(cx).query.read(cx).focus_handle(cx);
    window.open_alert_dialog(cx, move |dialog, window, cx| {
        let chooser_ok = chooser.clone();
        let shown = chooser.clone();
        dialog
            .title(title.clone())
            .width(appearance::dialog_width(px(540.), window))
            .max_h(dialog_max_height(window))
            .gap(DIALOG_FOOTER_GAP - appearance::button_ring_room(cx))
            .content(move |content, _, _| content.min_h_0().child(shown.clone()))
            .footer(dialog_footer("Use first match", Some("Cancel")))
            .on_ok(move |_, window, cx| {
                chooser_ok.update(cx, |chooser, cx| chooser.activate_first(window, cx));
                false
            })
    });
    focus_opened_search(&search, window, cx);
}

pub fn show_remote_manager_dialog(
    manager: Entity<RemoteManager>,
    window: &mut Window,
    cx: &mut App,
) {
    let search = manager.read(cx).query.read(cx).focus_handle(cx);
    window.open_alert_dialog(cx, move |dialog, window, cx| {
        let room = appearance::button_ring_room(cx);
        dialog
            .title(native_accessibility::dialog_title("remotes-title", "Remotes").mb(-room))
            .width(appearance::dialog_width(px(580.), window))
            .max_h(dialog_max_height(window))
            .gap(DIALOG_FOOTER_GAP - room)
            .child(manager.clone())
            .footer(dialog_footer("Done", None))
    });
    focus_opened_search(&search, window, cx);
}

pub fn show_branch_form(form: Entity<BranchForm>, window: &mut Window, cx: &mut App) {
    form.update(cx, |form, _| form.opened += 1);
    let title = match &form.read(cx).mode {
        BranchFormMode::Rename(_) => "Rename branch",
        BranchFormMode::Track(_) => "Create tracking branch",
        BranchFormMode::CreateAt(_) => "Create branch",
    };
    window.open_alert_dialog(cx, move |dialog, window, _| {
        let submit = form.clone();
        dialog
            .title(title)
            .width(appearance::dialog_width(px(520.), window))
            .max_h(dialog_max_height(window))
            .child(form.clone())
            .footer(dialog_footer("Review action", Some("Cancel")))
            .on_ok(move |_, window, cx| submit.update(cx, |form, cx| form.submit(window, cx)))
    });
}

pub fn show_remote_form(form: Entity<RemoteForm>, window: &mut Window, cx: &mut App) {
    form.update(cx, |form, _| form.opened += 1);
    let title = form
        .read(cx)
        .expected
        .as_ref()
        .map_or("Add remote".into(), |remote| {
            format!("Edit {}", remote.name)
        });
    window.open_alert_dialog(cx, move |dialog, window, cx| {
        let submit = form.clone();
        let shown = form.clone();
        dialog
            .title(title.clone())
            .width(appearance::dialog_width(px(580.), window))
            .max_h(dialog_max_height(window))
            .gap(DIALOG_FOOTER_GAP - appearance::button_ring_room(cx))
            .content(move |content, _, _| content.min_h_0().child(shown.clone()))
            .footer(dialog_footer("Review settings", Some("Cancel")))
            .on_ok(move |_, window, cx| submit.update(cx, |form, cx| form.submit(window, cx)))
    });
}

pub struct BranchChooser {
    host: Rc<dyn BranchActionsHost>,
    path: Option<PathBuf>,
    purpose: ChoicePurpose,
    choices: Arc<Vec<BranchChoice>>,
    pub query: Entity<InputState>,
    /// The list's scroll, which reveals the row Tab moves onto.
    pub list: FocusReveal,
    /// The content's scroll, which shows the list when a row takes focus.
    content: FocusReveal,
    _subscription: Subscription,
}

impl BranchChooser {
    pub fn new(
        host: Rc<dyn BranchActionsHost>,
        path: Option<PathBuf>,
        purpose: ChoicePurpose,
        choices: Arc<Vec<BranchChoice>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Find a branch"));
        let subscription = cx.subscribe(&query, |this, _, event: &InputEvent, cx| {
            if let InputEvent::Change = event {
                this.list.scroll().set_offset(Point::default());
                cx.notify();
            }
        });
        Self {
            host,
            path,
            purpose,
            choices,
            query,
            list: FocusReveal::new(Trigger::Keyboard),
            content: FocusReveal::new(Trigger::Keyboard),
            _subscription: subscription,
        }
    }

    fn matching(&self, cx: &App) -> Vec<usize> {
        let query = self.query.read(cx).value().trim().to_lowercase();
        self.choices
            .iter()
            .enumerate()
            .filter(|(_, choice)| query.is_empty() || choice.search.contains(&query))
            .take(CHOICE_LIMIT + 1)
            .map(|(index, _)| index)
            .collect()
    }

    pub fn activate_first(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self.matching(cx).first().copied() {
            self.activate(index, window, cx);
        }
    }

    fn activate(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(choice) = self.choices.get(index) else {
            return;
        };
        let reference = choice.reference.clone();
        let name = choice.name.clone();
        let purpose = self.purpose.clone();
        if !self
            .host
            .is_active_repository_idle(self.path.as_deref(), cx)
        {
            return;
        }
        window.close_dialog(cx);
        match purpose {
            ChoicePurpose::Track => {
                self.host
                    .open_branch_form(BranchFormMode::Track(reference), window, cx);
            }
            ChoicePurpose::Manage => {
                self.host.open_contextual_branch(name, false, window, cx);
            }
            ChoicePurpose::Integrate { rebase } => {
                self.host.prepare_integration(reference, rebase, window, cx);
            }
            ChoicePurpose::Upstream(plan) => {
                self.host
                    .prepare_upstream(plan, Some(reference), window, cx);
            }
        }
    }
}

impl Render for BranchChooser {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.list.reveal(window, cx);
        self.content.reveal(window, cx);
        let p = palette(cx);
        let matching = self.matching(cx);
        let detail = match &self.purpose {
            ChoicePurpose::Track => {
                "Choose a locally available remote branch. A new local branch will track it."
            }
            ChoicePurpose::Manage => {
                "Choose a branch to rename, delete safely, or configure its upstream."
            }
            ChoicePurpose::Integrate { rebase: false } => {
                "The selected branch will be merged into the current branch. Review both tips before proceeding."
            }
            ChoicePurpose::Integrate { rebase: true } => {
                "The current branch's commits will be replayed onto the selected branch. Review the history change before proceeding."
            }
            ChoicePurpose::Upstream(_) => {
                "Choose the local or remote branch used for tracking and ahead/behind counts."
            }
        };
        let room = appearance::button_ring_room(cx);
        let rows: Vec<_> = matching
            .iter()
            .take(CHOICE_LIMIT)
            .map(|&index| (index, self.list.focus(("branch-choice", index), cx)))
            .collect();
        let reveal = self
            .list
            .items(rows.iter().map(|(_, focus)| focus.clone()).collect(), room);
        let shown = matching.len().min(CHOICE_LIMIT).clamp(1, 2) as f32;
        let floor = appearance::ui_size(34.) * shown
            + rems(0.25).to_pixels(window.rem_size()) * (shown - 1.);
        let cue = ScrollCue::revealing(&self.list, room);
        let query = self.query.read(cx).focus_handle(cx);
        let show_list = self.content.group(
            rows.iter().map(|(_, focus)| focus.clone()).collect(),
            Pixels::ZERO,
        );
        let content = div()
            .on_children_prepainted(self.content.observe())
            .id("branch-chooser-content")
            .debug_selector(|| "branch-chooser-content".into())
            .flex()
            .flex_col()
            .gap_3()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(self.content.scroll())
            .px(room)
            .mx(-room)
            .pb(room)
            .child(
                div()
                    .debug_selector(|| "branch-chooser-detail".into())
                    .text_size(appearance::ui_text(12.))
                    .text_color(rgb(p.muted))
                    .child(detail),
            )
            .child(
                div()
                    .on_children_prepainted(self.content.control(query, room))
                    .py(room)
                    .my(-room)
                    .child(
                        Input::new(&self.query)
                            .cleanable(true)
                            .prefix(Icon::default().path("icons/search.svg").size(px(14.))),
                    ),
            )
            .child(
                div()
                    .on_children_prepainted(show_list)
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .map(|entries| {
                        if matching.is_empty() {
                            entries.flex_shrink_0()
                        } else {
                            entries.min_h(floor)
                        }
                    })
                    .child(
                        cue.list(
                            div()
                                .on_children_prepainted(cue.observe(reveal))
                                .id("branch-chooser-list")
                                .debug_selector(|| "branch-chooser-list".into())
                                .max_h(px(330.) + room * 2.)
                                .min_h_0()
                                .p(room)
                                .m(-room)
                                .overflow_y_scroll()
                                .track_scroll(self.list.scroll())
                                .flex()
                                .flex_col()
                                .gap_1()
                                .children(rows.into_iter().map(|(index, focus)| {
                                    let choice = &self.choices[index];
                                    Button::new(("branch-choice", index))
                                        .track_focus(&focus)
                                        .debug_selector(move || format!("branch-choice-{index}"))
                                        .ghost()
                                        .w_full()
                                        .h(appearance::ui_size(34.))
                                        .text_size(appearance::ui_text(12.))
                                        .accessibility_label(choice.name.clone())
                                        .child(
                                            div()
                                                .w_full()
                                                .min_w_0()
                                                .flex()
                                                .items_center()
                                                .justify_start()
                                                .gap_2()
                                                .child(
                                                    Icon::default()
                                                        .path(if choice.remote {
                                                            "icons/remote.svg"
                                                        } else {
                                                            "icons/branch.svg"
                                                        })
                                                        .size(px(14.)),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .truncate()
                                                        .child(choice.name.clone()),
                                                ),
                                        )
                                        .tooltip(format!(
                                            "{} · {}",
                                            choice.reference,
                                            short_oid(&choice.oid)
                                        ))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.activate(index, window, cx);
                                        }))
                                }))
                                .when(matching.is_empty(), |element| {
                                    element.child(
                                        div()
                                            .p_3()
                                            .text_size(appearance::ui_text(12.))
                                            .text_color(rgb(p.muted))
                                            .child(if self.choices.is_empty() {
                                                "No branches are available for this action. Fetch explicitly to update remote branches."
                                            } else {
                                                "No branches match this search."
                                            }),
                                    )
                                }),
                            "branch-chooser-scrollbar",
                        )
                        .min_h_0(),
                    ),
            )
            .when(matching.len() > CHOICE_LIMIT, |element| {
                element.child(
                    div()
                        .text_size(appearance::ui_text(11.))
                        .text_color(rgb(p.muted))
                        .child("Showing 40 matches. Narrow the search to find another branch."),
                )
            });
        div()
            .relative()
            .min_h_0()
            .flex()
            .flex_col()
            .child(native_accessibility::clips_children(content))
            .child(
                div()
                    .debug_selector(|| "branch-chooser-content-scrollbar".into())
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right(-Scrollbar::width() - room)
                    .w(Scrollbar::width())
                    .child(
                        Scrollbar::vertical(self.content.scroll())
                            .id("branch-chooser-content-scrollbar")
                            .mode(ScrollbarMode::Always)
                            .viewport_from_layout(),
                    ),
            )
    }
}

pub struct BranchForm {
    host: Rc<dyn BranchActionsHost>,
    path: Option<PathBuf>,
    pub mode: BranchFormMode,
    pub name: Entity<InputState>,
    pub checkout: bool,
    pub error: Option<String>,
    /// How often the form has been shown.
    pub opened: usize,
    /// How often the open form has refused its review in place.
    pub refusals: usize,
    _subscription: Subscription,
}

impl BranchForm {
    pub fn new(
        host: Rc<dyn BranchActionsHost>,
        path: Option<PathBuf>,
        mode: BranchFormMode,
        initial: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(initial)
                .placeholder("feature/my-change")
        });
        let subscription = cx.subscribe_in(&name, window, |this, _, event, _, cx| {
            if let InputEvent::Change = event {
                this.error = None;
                cx.notify();
            }
        });
        Self {
            host,
            path,
            mode,
            name,
            checkout: true,
            error: None,
            opened: 0,
            refusals: 0,
            _subscription: subscription,
        }
    }

    fn refuse(&mut self, error: &str, cx: &mut Context<Self>) {
        self.refusals = self.refusals.wrapping_add(1);
        self.error = Some(error.into());
        cx.notify();
    }

    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let name = self.name.read(cx).value().trim().to_owned();
        if name.is_empty() {
            self.refuse("Enter a branch name.", cx);
            return false;
        }
        let mode = self.mode.clone();
        let checkout = self.checkout;
        let form = cx.entity();
        let recover: BranchPreparationFailure = Box::new(move |message, window, cx| {
            form.update(cx, |form, cx| {
                form.error = Some(message);
                cx.notify();
            });
            show_branch_form(form, window, cx);
        });
        let accepted = self.host.is_same_path(self.path.as_deref(), cx)
            && self.host.read_branch_action_recovering(
                self.path.as_deref(),
                Box::new(move |repo| match mode {
                    BranchFormMode::Rename(expected) => {
                        let plan = repo.rename_branch_plan(expected.as_ref(), &name)?;
                        let explanation = format!(
                            "Rename the local branch {} at {} to {name}. Its commit history and tracking configuration move to the new name.{}",
                            plan.name,
                            short_oid(&plan.oid),
                            if plan.current_branch.as_deref() == Some(plan.name.as_str()) {
                                " This is the current branch."
                            } else {
                                ""
                            }
                        );
                        Ok(Prepared::Confirmation {
                            title: format!("Rename {} to {name}", plan.name),
                            explanation,
                            action: "Rename branch",
                            command: WriteCommand::Branch(
                                BranchCommand::Rename {
                                    plan,
                                    new_name: name,
                                }
                                .into(),
                            ),
                        })
                    }
                    BranchFormMode::Track(reference) => {
                        let plan = repo.tracking_branch_plan(&name, &reference, checkout)?;
                        let explanation = format!(
                            "Create local branch {name} at {} and track {}.{} The locally available remote tip is used; this action does not fetch.",
                            short_oid(&plan.remote_oid),
                            short_reference(&reference),
                            if checkout {
                                " Git will also switch this worktree to the new branch and preserve unrelated work."
                            } else {
                                " The current branch stays selected."
                            }
                        );
                        Ok(Prepared::Confirmation {
                            title: format!("Create tracking branch {name}"),
                            explanation,
                            action: if checkout {
                                "Create and switch"
                            } else {
                                "Create branch"
                            },
                            command: WriteCommand::Branch(
                                BranchCommand::CreateTracking { plan }.into(),
                            ),
                        })
                    }
                    BranchFormMode::CreateAt(start_point) => {
                        let resolved = repo.resolve_revision(&start_point)?;
                        let explanation = format!(
                            "Create and switch to local branch {name} starting at {}. Existing commits and unrelated working changes stay intact.",
                            short_oid(&resolved)
                        );
                        Ok(Prepared::Confirmation {
                            title: format!("Create branch {name}"),
                            explanation,
                            action: "Create and switch",
                            command: WriteCommand::CreateBranch {
                                name,
                                start_point: Some(resolved),
                            },
                        })
                    }
                }),
                Some(recover),
                window,
                cx,
            );
        if !accepted {
            self.refuse(
                "The repository changed or another operation is running. Close this dialog and open the action again.",
                cx,
            );
        }
        accepted
    }
}

impl Render for BranchForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let target = match &self.mode {
            BranchFormMode::Rename(plan) => format!("{} · {}", plan.name, short_oid(&plan.oid)),
            BranchFormMode::Track(reference) => format!("Track {}", short_reference(reference)),
            BranchFormMode::CreateAt(start_point) => {
                format!("Start at {}", short_oid(start_point))
            }
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_size(appearance::ui_text(12.))
                    .text_color(rgb(p.muted))
                    .child(target),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(field_label("Local branch name", cx))
                    .child(Input::new(&self.name)),
            )
            .when(matches!(&self.mode, BranchFormMode::Track(_)), |element| {
                element.child(
                    Checkbox::new("checkout-new-tracking-branch")
                        .debug_selector(|| "checkout-new-tracking-branch".into())
                        .label("Switch to the new branch")
                        .checked(self.checkout)
                        .on_click(cx.listener(|this, checked, _, cx| {
                            this.checkout = *checked;
                            cx.notify();
                        })),
                )
            })
            .children(self.error.as_ref().map(|error| {
                native_accessibility::refusal_line(
                    "branch-form-error",
                    self.opened.wrapping_add(self.refusals),
                    error.clone(),
                    |line| {
                        line.text_size(appearance::ui_text(12.))
                            .text_color(rgb(p.warning))
                    },
                )
            }))
    }
}

pub struct RemoteManager {
    host: Rc<dyn BranchActionsHost>,
    path: Option<PathBuf>,
    remotes: Arc<Vec<RemoteChoice>>,
    pub query: Entity<InputState>,
    /// The list's scroll, which reveals the Edit… or Remove… Tab moves onto.
    pub list: FocusReveal,
    _subscription: Subscription,
}

impl RemoteManager {
    pub fn new(
        host: Rc<dyn BranchActionsHost>,
        path: Option<PathBuf>,
        remotes: Arc<Vec<RemoteChoice>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Find a remote"));
        let subscription = cx.subscribe(&query, |this, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.list.scroll().set_offset(Point::default());
                cx.notify();
            }
        });
        Self {
            host,
            path,
            remotes,
            query,
            list: FocusReveal::new(Trigger::Keyboard),
            _subscription: subscription,
        }
    }
}

impl Render for RemoteManager {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.list.reveal(window, cx);
        let p = palette(cx);
        let query = self.query.read(cx).value().trim().to_lowercase();
        let matches: Vec<_> = self
            .remotes
            .iter()
            .enumerate()
            .filter(|(_, remote)| query.is_empty() || remote.search.contains(&query))
            .take(CHOICE_LIMIT + 1)
            .collect();
        let room = appearance::button_ring_room(cx);
        let cue = ScrollCue::revealing(&self.list, Pixels::ZERO);
        let add_host = Rc::clone(&self.host);
        div()
            .flex()
            .flex_col()
            .gap_3()
            .py(room)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().child(Input::new(&self.query).cleanable(true)))
                    .child(dialog_action(
                        "add-remote",
                        "Add remote…",
                        &self.host,
                        &self.path,
                        None,
                        move |window, cx| add_host.open_remote_form(None, window, cx),
                    )),
            )
            .child(
                div()
                    .text_size(appearance::ui_text(12.))
                    .text_color(rgb(p.muted))
                    .child("Configure local destinations. Network activity starts only when you explicitly fetch, pull, or push."),
            )
            .child(
                cue.list(
                    div()
                        .on_children_prepainted(cue.observe(self.list.observe()))
                        .id("remote-manager-list")
                        .debug_selector(|| "remote-manager-list".into())
                        .max_h(px(360.))
                        .overflow_y_scroll()
                        .track_scroll(self.list.scroll())
                        .flex()
                        .flex_col()
                        .gap_2()
                        .children(matches.iter().take(CHOICE_LIMIT).map(|(index, choice)| {
                            let edit_focus = self.list.focus(("edit-remote", *index), cx);
                            let remove_focus = self.list.focus(("remove-remote", *index), cx);
                            let reveal = self.list.controls(
                                vec![None, Some(edit_focus.clone()), Some(remove_focus.clone())],
                                room,
                            );
                            let edit = Arc::clone(&choice.config);
                            let remove = Arc::clone(&choice.config);
                            let host = Rc::clone(&self.host);
                            let path = self.path.clone();
                            let remove_host = Rc::clone(&self.host);
                            let remove_path = self.path.clone();
                            let remote = &choice.config;
                            div()
                                .on_children_prepainted(reveal)
                                .id(("managed-remote", *index))
                                .debug_selector({
                                    let index = *index;
                                    move || format!("managed-remote-{index}")
                                })
                                .p_3()
                                .rounded(px(8.))
                                .border_1()
                                .border_color(rgb(p.border))
                                .flex()
                                .items_center()
                                .gap_3()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(
                                            div()
                                                .text_size(appearance::ui_text(13.))
                                                .font_weight(FontWeight::MEDIUM)
                                                .child(remote.name.clone()),
                                        )
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(appearance::ui_text(11.))
                                                .text_color(rgb(p.muted))
                                                .child(remote.urls.first().map_or(
                                                    "No fetch URL configured".into(),
                                                    |url| display_remote_url(url),
                                                )),
                                        )
                                        .child(
                                            div()
                                                .text_size(appearance::ui_text(11.))
                                                .text_color(rgb(p.muted))
                                                .child(format!(
                                                    "{} · {}",
                                                    counted(
                                                        remote.urls.len(),
                                                        "fetch URL",
                                                        "fetch URLs",
                                                    ),
                                                    counted(
                                                        remote.upstream_branches.len(),
                                                        "upstream branch",
                                                        "upstream branches",
                                                    ),
                                                )),
                                        ),
                                )
                                .child(
                                    button(("edit-remote", *index), "Edit…", "", false)
                                        .track_focus(&edit_focus)
                                        .debug_selector({
                                            let index = *index;
                                            move || format!("edit-remote-{index}")
                                        })
                                        .on_click(move |_, window, cx| {
                                            if host
                                                .is_active_repository_idle(path.as_deref(), cx)
                                            {
                                                window.close_dialog(cx);
                                                host.open_remote_form(
                                                    Some(Arc::clone(&edit)),
                                                    window,
                                                    cx,
                                                );
                                            }
                                        }),
                                )
                                .child(
                                    button(("remove-remote", *index), "Remove…", "", false)
                                        .track_focus(&remove_focus)
                                        .debug_selector({
                                            let index = *index;
                                            move || format!("remove-remote-{index}")
                                        })
                                        .on_click(move |_, window, cx| {
                                            if remove_host.is_active_repository_idle(
                                                remove_path.as_deref(),
                                                cx,
                                            ) {
                                                window.close_dialog(cx);
                                                remove_host.prepare_remote_remove(
                                                    Arc::clone(&remove),
                                                    window,
                                                    cx,
                                                );
                                            }
                                        }),
                                )
                        }))
                        .when(matches.is_empty(), |element| {
                            element.child(
                                div()
                                    .p_3()
                                    .text_size(appearance::ui_text(12.))
                                    .text_color(rgb(p.muted))
                                    .child(if self.remotes.is_empty() {
                                        "No remotes configured. Add a destination to fetch or publish your work."
                                    } else {
                                        "No remotes match this search."
                                    }),
                            )
                        }),
                    "remote-manager-scrollbar",
                ),
            )
            .when(matches.len() > CHOICE_LIMIT, |element| {
                element.child(
                    div()
                        .text_size(appearance::ui_text(11.))
                        .text_color(rgb(p.muted))
                        .child("Showing 40 matches. Narrow the search to find another remote."),
                )
            })
    }
}

pub struct RemoteForm {
    host: Rc<dyn BranchActionsHost>,
    path: Option<PathBuf>,
    pub expected: Option<Arc<RemoteConfig>>,
    pub name: Entity<InputState>,
    pub fetch: Entity<TextareaState>,
    pub push: Entity<TextareaState>,
    pub rules: Entity<TextareaState>,
    pub inherit_push: bool,
    pub store_refs: bool,
    pub advanced: bool,
    pub error: Option<String>,
    pub opened: usize,
    pub body: FocusReveal,
}

impl RemoteForm {
    pub fn new(
        host: Rc<dyn BranchActionsHost>,
        path: Option<PathBuf>,
        expected: Option<Arc<RemoteConfig>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = cx.new(|cx| {
            InputState::new(window, cx).default_value(
                expected
                    .as_ref()
                    .map_or("origin".into(), |remote| remote.name.clone()),
            )
        });
        let fetch = cx.new(|cx| {
            TextareaState::new(window, cx).placeholder(if expected.is_some() {
                "Leave blank to keep current fetch URLs"
            } else {
                "https://host/owner/repository.git"
            })
        });
        let push = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("One push URL per line; blank keeps current URLs")
        });
        let rules = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("Blank uses the standard branch mapping")
                .default_value(
                    expected
                        .as_ref()
                        .map_or(String::new(), |remote| remote.fetch_refspecs.join("\n")),
                )
        });
        let inherit_push = expected
            .as_ref()
            .is_none_or(|remote| remote.push_urls.is_empty());
        let store_refs = expected
            .as_ref()
            .is_none_or(|remote| !remote.fetch_refspecs.is_empty());
        Self {
            host,
            path,
            expected,
            name,
            fetch,
            push,
            rules,
            inherit_push,
            store_refs,
            advanced: false,
            error: None,
            opened: 0,
            body: FocusReveal::new(Trigger::Keyboard),
        }
    }

    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let name = self.name.read(cx).value().trim().to_owned();
        let fetch = input_lines(&self.fetch.read(cx).value());
        let push = input_lines(&self.push.read(cx).value());
        let rules = input_lines(&self.rules.read(cx).value());
        if name.is_empty() || (self.expected.is_none() && fetch.is_empty()) {
            self.error = Some("Enter a remote name and at least one fetch URL.".into());
            cx.notify();
            return false;
        }
        if !self.inherit_push
            && push.is_empty()
            && self
                .expected
                .as_ref()
                .is_none_or(|remote| remote.push_urls.is_empty())
        {
            self.error = Some("Enter a push URL or choose to use the fetch URLs.".into());
            cx.notify();
            return false;
        }
        let expected = self.expected.clone();
        let inherit_push = self.inherit_push;
        let store_refs = self.store_refs;
        let form = cx.entity();
        let recover: BranchPreparationFailure = Box::new(move |message, window, cx| {
            form.update(cx, |form, cx| {
                form.error = Some(message);
                cx.notify();
            });
            show_remote_form(form, window, cx);
        });
        let accepted = self.host.is_same_path(self.path.as_deref(), cx)
            && self.host.read_branch_action_recovering(
                self.path.as_deref(),
                Box::new(move |repo| {
                    if let Some(expected) = &expected {
                        let current = repo
                            .remote_configs()?
                            .into_iter()
                            .find(|remote| remote.name == expected.name)
                            .ok_or_else(|| {
                                anyhow::anyhow!(
                                    "This remote no longer exists; reopen remote settings."
                                )
                            })?;
                        anyhow::ensure!(
                            current == **expected,
                            "The remote changed; reopen its settings before editing it."
                        );
                    } else {
                        anyhow::ensure!(
                            !repo
                                .remote_configs()?
                                .iter()
                                .any(|remote| remote.name == name),
                            "A remote named '{name}' already exists."
                        );
                    }
                    let mut replacement = expected.as_ref().map_or_else(
                        || RemoteConfig::new(&name, fetch.first().cloned().unwrap_or_default()),
                        |remote| remote.as_ref().clone(),
                    );
                    if !fetch.is_empty() {
                        replacement.urls = fetch;
                    }
                    if inherit_push {
                        replacement.push_urls.clear();
                    } else if !push.is_empty() {
                        replacement.push_urls = push;
                    }
                    if !store_refs {
                        replacement.fetch_refspecs.clear();
                    } else if !rules.is_empty() {
                        replacement.fetch_refspecs = rules;
                    } else if replacement.fetch_refspecs.is_empty() {
                        replacement.fetch_refspecs = RemoteConfig::new(&name, "").fetch_refspecs;
                    }
                    let mut explanation = format!(
                        "{} the local configuration for {name}. Future fetch and push actions use these destinations. Saving these settings does not contact a server.",
                        if expected.is_some() { "Update" } else { "Add" }
                    );
                    let fetch_display: Vec<_> = replacement
                        .urls
                        .iter()
                        .map(|url| display_remote_url(url))
                        .collect();
                    append_names(
                        &mut explanation,
                        "Fetch URLs",
                        fetch_display.iter().map(String::as_str),
                    );
                    if replacement.push_urls.is_empty() {
                        explanation.push_str("\n\nPush uses the fetch URLs.");
                    } else {
                        let push_display: Vec<_> = replacement
                            .push_urls
                            .iter()
                            .map(|url| display_remote_url(url))
                            .collect();
                        append_names(
                            &mut explanation,
                            "Push URLs",
                            push_display.iter().map(String::as_str),
                        );
                    }
                    append_names(
                        &mut explanation,
                        "Fetch rules",
                        replacement.fetch_refspecs.iter().map(String::as_str),
                    );
                    if replacement.fetch_refspecs.is_empty() {
                        explanation.push_str(
                            "\n\nFetched branches will not be stored as remote-tracking references.",
                        );
                    }
                    let command = if let Some(expected) = expected {
                        BranchCommand::EditRemote {
                            expected: expected.as_ref().clone(),
                            replacement,
                        }
                    } else {
                        BranchCommand::AddRemote {
                            remote: replacement,
                        }
                    };
                    Ok(Prepared::Confirmation {
                        title: format!("Save remote {name}"),
                        explanation,
                        action: "Save remote",
                        command: WriteCommand::Branch(command.into()),
                    })
                }),
                Some(recover),
                window,
                cx,
            );
        if !accepted {
            self.error = Some(
                "The repository changed or another operation is running. Reopen remote settings when it finishes."
                    .into(),
            );
            cx.notify();
        }
        accepted
    }
}

impl Render for RemoteForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let room = appearance::button_ring_room(cx);
        let lead = ghost_pull(window) + room;
        self.body.reveal(window, cx);
        let [name, fetch, push, rules] = [
            self.name.read(cx).focus_handle(cx),
            self.fetch.read(cx).focus_handle(cx),
            self.push.read(cx).focus_handle(cx),
            self.rules.read(cx).focus_handle(cx),
        ];
        let [inherit, advanced, store] = [
            "remote-push-inherits-fetch",
            "remote-advanced-settings",
            "remote-store-tracking-refs",
        ]
        .map(|id| self.body.focus(id, cx));
        let mut controls = vec![Some(name)];
        if self.expected.is_some() {
            controls.push(None);
        }
        controls.extend([Some(fetch), Some(inherit.clone())]);
        if !self.inherit_push {
            controls.push(Some(push));
        }
        controls.push(Some(advanced.clone()));
        let mut rules_controls = vec![Some(store.clone())];
        if self.store_refs {
            rules_controls.push(Some(rules));
        }
        let cue = ScrollCue::revealing(&self.body, room);
        div()
            .flex()
            .flex_col()
            .min_h_0()
            .pb(room)
            .child(
                cue.list(
                    div()
                        .on_children_prepainted(cue.observe(self.body.observe()))
                        .id("remote-form")
                        .debug_selector(|| "remote-form".into())
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(self.body.scroll())
                        .p(room)
                        .m(-room)
                        .pl(lead)
                        .ml(-lead)
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_3()
                                .on_children_prepainted(self.body.controls(controls, room))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(field_label("Remote name", cx))
                                        .child(
                                            Input::new(&self.name)
                                                .disabled(self.expected.is_some()),
                                        ),
                                )
                                .children(self.expected.as_ref().map(|remote| {
                                    div()
                                        .text_size(appearance::ui_text(11.))
                                        .text_color(rgb(p.muted))
                                        .child(format!(
                                            "Current fetch: {}",
                                            remote
                                                .urls
                                                .iter()
                                                .map(|url| display_remote_url(url))
                                                .collect::<Vec<_>>()
                                                .join(" · ")
                                        ))
                                }))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(field_label(
                                            if self.expected.is_some() {
                                                "New fetch URLs"
                                            } else {
                                                "Fetch URLs"
                                            },
                                            cx,
                                        ))
                                        .child(tab_leaves(
                                            Textarea::new(&self.fetch)
                                                .h(appearance::ui_size(70.))
                                                .aria_label("Fetch URLs, one per line"),
                                        ))
                                        .child(
                                            div()
                                                .text_size(appearance::ui_text(11.))
                                                .text_color(rgb(p.muted))
                                                .child(if self.expected.is_some() {
                                                    "One URL per line. Leave blank to preserve the existing URLs."
                                                } else {
                                                    "One URL or local repository path per line."
                                                }),
                                        ),
                                )
                                .child(
                                    Checkbox::new("remote-push-inherits-fetch")
                                        .track_focus(&inherit)
                                        .label("Use fetch URLs for push")
                                        .checked(self.inherit_push)
                                        .on_click(cx.listener(|this, checked, _, cx| {
                                            this.inherit_push = *checked;
                                            cx.notify();
                                        })),
                                )
                                .when(!self.inherit_push, |element| {
                                    element.child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            .child(field_label("Push URLs", cx))
                                            .children(
                                                self.expected
                                                    .as_ref()
                                                    .filter(|remote| !remote.push_urls.is_empty())
                                                    .map(|remote| {
                                                        div()
                                                            .text_size(appearance::ui_text(11.))
                                                            .text_color(rgb(p.muted))
                                                            .child(format!(
                                                                "Current: {}",
                                                                remote
                                                                    .push_urls
                                                                    .iter()
                                                                    .map(|url| display_remote_url(url))
                                                                    .collect::<Vec<_>>()
                                                                    .join(" · ")
                                                            ))
                                                    }),
                                            )
                                            .child(tab_leaves(
                                                Textarea::new(&self.push)
                                                    .h(appearance::ui_size(70.))
                                                    .aria_label("Push URLs, one per line"),
                                            )),
                                    )
                                })
                                .child(
                                    edge_row(window).child(
                                        edge_button(
                                            "remote-advanced-settings",
                                            if self.advanced {
                                                "Hide fetch rules"
                                            } else {
                                                "Fetch rules…"
                                            },
                                        )
                                        .track_focus(&advanced)
                                        .debug_selector(|| "remote-advanced-settings".into())
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.advanced = !this.advanced;
                                            cx.notify();
                                        })),
                                    ),
                                )
                                .when(self.advanced, |element| {
                                    element.child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_2()
                                            .on_children_prepainted(
                                                self.body.controls(rules_controls, room),
                                            )
                                            .child(
                                                Checkbox::new("remote-store-tracking-refs")
                                                    .track_focus(&store)
                                                    .label("Store fetched branches as remote-tracking references")
                                                    .checked(self.store_refs)
                                                    .on_click(cx.listener(|this, checked, _, cx| {
                                                        this.store_refs = *checked;
                                                        cx.notify();
                                                    })),
                                            )
                                            .when(self.store_refs, |element| {
                                                element.child(tab_leaves(
                                                    Textarea::new(&self.rules)
                                                        .h(px(90.))
                                                        .aria_label("Git fetch refspecs, one per line"),
                                                ))
                                            })
                                            .child(
                                                div()
                                                    .text_size(appearance::ui_text(11.))
                                                    .text_color(rgb(p.muted))
                                                    .child("Advanced Git refspecs, one per line. The standard mapping tracks every remote branch under this remote's name."),
                                            ),
                                    )
                                })
                                .children(self.error.as_ref().map(|error| {
                                    native_accessibility::refusal_line(
                                        "remote-form-error",
                                        self.opened,
                                        error.clone(),
                                        |line| {
                                            line.text_size(appearance::ui_text(12.))
                                                .text_color(rgb(p.warning))
                                        },
                                    )
                                })),
                        ),
                    "remote-form-scrollbar",
                )
                .min_h_0(),
            )
    }
}
