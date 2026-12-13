//! Explicit, prepared recovery actions and a read-only stash inspector.

use crate::host::{
    FailureCallback, RecoveryHost, ReviewContent, ReviewWorker, ReviewingCallback,
    dialog_max_height, dialog_refusal, pause_review_content, preview_targets, short_oid,
    tab_leaves,
};
use crate::tags::alert_error_line;
use gitturtle_core::{
    Commit, CommitRecoveryPlan, FileChange, GitRepository, MAX_RECOVERY_MESSAGE_BYTES,
    OperationKind, RecoveryCommand, ResetMode, ResetPlan, StashEntry, StashPage, StashSnapshot,
    WriteCommand,
};
use gitturtle_diff_ui::{
    diff_view,
    editor_find::{self, PatchDecorations},
    text,
};
use gitturtle_prefs::CommitDraft;
use gitturtle_preview_ui::{
    gif_playback, image_compare, lfs_download, rich_preview, system_preview, types::ImageSide,
};
use gitturtle_ui::{
    a11y::{self as native_accessibility, LiveRegion as _, static_text},
    appearance::{self, palette},
    button_frame, compact_control_name, control_icon,
    controls::{button, refusing},
    copy_feedback, counted,
    empty_state::EmptyState,
    focus_reveal::{FocusReveal, Trigger},
    in_frame::in_frame,
    menu::AppContextMenu as _,
    operations::SerialExecutor,
    scroll_cue::{ScrollCue, dialog_cancel, dialog_dismiss_footer, dialog_footer},
    text_layout::line_widths,
};
use gpui_kit::{
    component::{
        Disableable, WindowExt as _,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        dialog::{AlertDialog, Cancel, Confirm, DialogEntrance, DialogKind},
        input::{EditorState, Input, InputState, Textarea, TextareaState},
        menu::{PopupMenu, PopupMenuItem},
        scroll::{Scrollbar, ScrollbarMode},
        tooltip::Tooltip,
    },
    prelude::FluentBuilder,
    *,
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

pub const PREPARING: &str = "Preparing recovery action…";

#[cfg(any(test, feature = "test-support"))]
pub const PAUSED_REFUSAL: &str =
    gitturtle_core::paused_recovery_refusal(Some(gitturtle_core::OperationKind::Merge));

#[cfg(any(test, feature = "test-support"))]
pub const PAUSE_ENDED: &str = "The merge has ended. Choose Review restore… to continue.";

pub type RefusedFor = Option<OperationKind>;

pub fn pause_ended_line(cause: RefusedFor, review: &str) -> SharedString {
    match cause {
        Some(operation) => format!(
            "The {} has ended. Choose {review} to continue.",
            operation.label().to_lowercase()
        ),
        None => format!("No conflicts remain. Choose {review} to continue."),
    }
    .into()
}

pub const REVIEW_AMEND: &str = "Review amend";
pub const REVIEW_STASH: &str = "Review stash";
pub const REVIEW_RESTORE: &str = "Review restore…";
pub(crate) const RESTORE_PREPARING: &str = "Preparing…";
pub(crate) const RESTORE_PREPARING_NAME: &str = "Review restore…, preparing the restoration";
pub(crate) const RESTORE_UNEXPLAINED: &str = "Git could not prepare this restoration.";

pub use gitturtle_ui::text_layout::first_line;

pub fn restore_said(answer: &str) -> SharedString {
    first_line(answer).map_or(
        SharedString::new_static(RESTORE_UNEXPLAINED),
        native_accessibility::bounded_accessible_text,
    )
}

pub const STASH_PAGE_SIZE: usize = 40;
const STASH_SEEK_SIZE: usize = 500;
const READING_LIST: &str = "Reading stashes…";
const READING_STASH: &str = "Reading saved changes…";
const NO_SAVED_STASHES: &str = "No saved stashes · Save one from the Actions menu in Changes";
pub(crate) const STASH_CONTENT_FLOOR: f32 = 120.;
const STACKED_SPARE_SHRINK: f32 = 1000.;

pub struct CommitTarget {
    pub oid: String,
    pub subject: String,
    pub parents: Vec<String>,
}

impl AsRef<str> for CommitTarget {
    fn as_ref(&self) -> &str {
        &self.oid
    }
}

pub fn commit_target(commit: &Commit) -> Arc<CommitTarget> {
    Arc::new(CommitTarget {
        oid: commit.oid.clone(),
        subject: commit.subject.clone(),
        parents: commit.parents.clone(),
    })
}

pub fn append_paths(explanation: &mut String, paths: &[PathBuf]) {
    explanation.push_str(&format!(
        "\n\n{}",
        counted(paths.len(), "affected path", "affected paths")
    ));
    for path in paths.iter().take(24) {
        explanation.push_str(&format!("\n{}", path.display()));
    }
    if paths.len() > 24 {
        explanation.push_str(&format!("\n… and {} more", paths.len() - 24));
    }
}

pub fn split_message(message: &str) -> CommitDraft {
    let (title, description) = message.split_once('\n').unwrap_or((message, ""));
    CommitDraft {
        title: title.to_owned(),
        description: description
            .strip_prefix('\n')
            .unwrap_or(description)
            .to_owned(),
    }
}

pub fn amended_message(original: &str, initial: &CommitDraft, draft: &CommitDraft) -> String {
    if draft == initial {
        original.to_owned()
    } else {
        draft.message()
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum SpokenRefresh {
    Pending,
    Quiet,
    Gone,
}

pub(crate) fn spoken_page(offset: usize, next_offset: Option<usize>, count: usize) -> String {
    match (offset, next_offset, count) {
        (_, _, 0) => "No saved stashes".to_owned(),
        (0, None, 1) => "1 saved stash".to_owned(),
        (0, None, count) => format!("{count} saved stashes"),
        (offset, _, 1) => format!("Saved stash {}", offset + 1),
        (offset, _, count) => format!("Saved stashes {} to {}", offset + 1, offset + count),
    }
}

pub fn stash_row_id(stash: &StashEntry) -> ElementId {
    use std::hash::{Hash, Hasher};
    let mut commit = std::hash::DefaultHasher::new();
    stash.oid.hash(&mut commit);
    ElementId::NamedInteger("saved-stash".into(), commit.finish())
}

pub(crate) fn stash_row_name(host: &Rc<dyn RecoveryHost>, stash: &StashEntry) -> String {
    format!(
        "{} · {} · {}",
        stash.name,
        host.short_date(stash.timestamp),
        short_oid(&stash.oid)
    )
}

pub fn list_key_selection(key: &str, selected: Option<usize>, count: usize) -> Option<usize> {
    if count == 0 {
        return None;
    }
    match key {
        "up" => Some(selected.unwrap_or(0).saturating_sub(1).min(count - 1)),
        "down" => Some(selected.map_or(0, |index| index.saturating_add(1).min(count - 1))),
        "home" => Some(0),
        "end" => Some(count - 1),
        _ => None,
    }
}

pub fn working_actions_trigger(compact: bool, tight: bool) -> Button {
    const NAME: &str = "Working changes and recovery actions";
    const DETAIL: &str = "Ignore selected untracked content, stashes, and last-commit actions";
    const TIGHT_DETAIL: &str = "Directories, Stage and Unstage for the selection, ignore, stashes, and last-commit actions";
    let control = if compact {
        compact_control_name(
            button("working-recovery-menu", "", "", false).child(
                div()
                    .debug_selector(|| "working-recovery-more".into())
                    .flex()
                    .child(control_icon("more")),
            ),
            "working-recovery-menu",
            NAME,
        )
        .tooltip(format!(
            "Actions · {}",
            if tight { TIGHT_DETAIL } else { DETAIL }
        ))
    } else {
        button("working-recovery-menu", "Actions", "", false)
            .accessibility_label(NAME)
            .tooltip(DETAIL)
            .dropdown_caret(true)
    };
    control.debug_selector(|| "working-recovery-menu".into())
}

pub fn commit_actions_trigger(labelled: bool) -> Button {
    const NAME: &str = "Selected commit actions";
    const DETAIL: &str = "Revert or cherry-pick this commit, or amend or undo the last commit";
    let control = if labelled {
        button("commit-recovery-menu", "Actions", "", false)
            .accessibility_label(NAME)
            .tooltip(DETAIL)
            .dropdown_caret(true)
    } else {
        compact_control_name(
            button("commit-recovery-menu", "", "", false).child(
                div()
                    .debug_selector(|| "commit-recovery-more".into())
                    .flex()
                    .child(control_icon("more")),
            ),
            "commit-recovery-menu",
            NAME,
        )
        .tooltip(format!("Actions · {DETAIL}"))
    };
    control.debug_selector(|| "commit-recovery-menu".into())
}

pub struct AmendFields {
    pub title: Entity<InputState>,
    pub description: Entity<TextareaState>,
    pub initial: CommitDraft,
}

impl AmendFields {
    pub fn message(&self, original: &str, cx: &App) -> String {
        let draft = CommitDraft {
            title: self.title.read(cx).value().to_string(),
            description: self.description.read(cx).value().to_string(),
        };
        amended_message(original, &self.initial, &draft)
    }
}

pub struct AmendForm {
    host: Rc<dyn RecoveryHost>,
    pub repository: Option<PathBuf>,
    pub plan: Arc<CommitRecoveryPlan>,
    pub fields: Option<AmendFields>,
    pub error: Option<String>,
    pub pause_ended: Option<RefusedFor>,
    pub opened: usize,
}

impl AmendForm {
    pub fn new(
        host: Rc<dyn RecoveryHost>,
        repository: Option<PathBuf>,
        plan: Arc<CommitRecoveryPlan>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let fields = (!plan.message_too_long).then(|| {
            let initial = split_message(&plan.target.message);
            let title =
                cx.new(|cx| InputState::new(window, cx).default_value(initial.title.clone()));
            let description = cx.new(|cx| {
                TextareaState::new(window, cx).default_value(initial.description.clone())
            });
            AmendFields {
                title,
                description,
                initial,
            }
        });
        Self {
            host,
            repository,
            plan,
            fields,
            error: None,
            pause_ended: None,
            opened: 0,
        }
    }

    pub fn message(&self, cx: &App) -> Option<String> {
        (self.fields.as_ref()).map(|fields| fields.message(&self.plan.target.message, cx))
    }

    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.pause_ended = None;
        let Some(fields) = &self.fields else {
            return true;
        };
        if fields.title.read(cx).value().trim().is_empty() {
            self.error = Some("Enter a commit title.".into());
            cx.notify();
            return false;
        }
        let message = fields.message(&self.plan.target.message, cx);
        let expected = Arc::clone(&self.plan);
        let form = cx.entity();
        let host = Rc::clone(&self.host);
        let failure: FailureCallback = Box::new(move |error, window, cx| {
            form.update(cx, |form, cx| {
                form.error = Some(error);
                cx.notify();
            });
            show_amend_dialog(form, window, cx);
        });
        host.amend_submit(
            self.repository.clone(),
            expected,
            message,
            failure,
            window,
            cx,
        )
    }
}

impl Render for AmendForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_size(appearance::ui_text(12.))
                    .text_color(rgb(p.muted))
                    .child(format!(
                        "{} · {} · {} staged paths",
                        self.plan.current.branch,
                        short_oid(&self.plan.target.oid),
                        self.plan.staged_paths.len()
                    )),
            )
            .map(|form| match &self.fields {
                Some(fields) => form
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child("Title")
                            .child(Input::new(&fields.title).aria_label("Amended commit title")),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child("Description · optional")
                            .child(tab_leaves(
                                Textarea::new(&fields.description)
                                    .h(px(170.))
                                    .aria_label("Amended commit description"),
                            )),
                    )
                    .child(
                        div()
                            .text_size(appearance::ui_text(11.))
                            .text_color(rgb(p.muted))
                            .child(
                                "The next step reviews the staged snapshot and the effect on history.",
                            ),
                    ),
                None => form.child(native_accessibility::text(
                    "amend-message-too-long",
                    format!(
                        "This commit's message is over {} KiB, too long to edit here",
                        MAX_RECOVERY_MESSAGE_BYTES / 1024
                    ),
                )),
            })
            .children(form_line(
                self.error.as_deref(),
                self.pause_ended,
                REVIEW_AMEND,
                self.opened,
                cx,
            ))
    }
}

pub fn build_amend_dialog(
    dialog: AlertDialog,
    form: Entity<AmendForm>,
    window: &mut Window,
    cx: &mut App,
) -> AlertDialog {
    let editable = form.read(cx).fields.is_some();
    let submit = form.clone();
    let dialog = dialog
        .title("Amend last commit")
        .width(appearance::dialog_width(px(580.), window))
        .max_h(dialog_max_height(window))
        .child(form);
    if editable {
        dialog
            .footer(dialog_footer(REVIEW_AMEND, Some("Cancel")))
            .on_ok(move |_, window, cx| submit.update(cx, |form, cx| form.submit(window, cx)))
    } else {
        dialog.footer(dialog_footer("Close", None))
    }
}

fn show_amend_dialog(form: Entity<AmendForm>, window: &mut Window, cx: &mut App) {
    form.update(cx, |form, _| form.opened += 1);
    window.open_alert_dialog(cx, move |dialog, window, cx| {
        build_amend_dialog(dialog, form.clone(), window, cx)
    });
}

pub struct ResetForm {
    pub plan: Arc<ResetPlan>,
    pub mode: ResetMode,
}

impl Render for ResetForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let mode_detail = match self.mode {
            ResetMode::Soft => {
                "Moves HEAD only. Keeps all staged index changes and working tree files intact."
            }
            ResetMode::Mixed => {
                "Moves HEAD and resets the index. Keeps your working tree changes as unstaged edits."
            }
            ResetMode::Hard => {
                "Moves HEAD, resets the index, and permanently discards uncommitted changes in tracked working files."
            }
        };
        let dirty_summary = if self.plan.dirty_staged == 0 && self.plan.dirty_unstaged == 0 {
            "Working tree has no tracked staged or unstaged edits.".to_owned()
        } else {
            format!(
                "Current working tree: {} staged, {} unstaged.",
                counted(self.plan.dirty_staged, "file", "files"),
                counted(self.plan.dirty_unstaged, "file", "files"),
            )
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .text_size(appearance::ui_text(12.))
            .text_color(rgb(p.text))
            .child(
                div()
                    .p_2p5()
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(p.border))
                    .bg(rgb(p.panel))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(format!(
                        "Branch {} · current HEAD {}",
                        gitturtle_core::strip_bidi_controls(&self.plan.current.branch),
                        short_oid(&self.plan.current.head)
                    ))
                    .child(format!(
                        "Target {} · {}",
                        short_oid(&self.plan.target.oid),
                        gitturtle_core::strip_bidi_controls(&self.plan.target.subject)
                    ))
                    .child(
                        div()
                            .text_size(appearance::ui_text(11.))
                            .text_color(rgb(p.muted))
                            .child(dirty_summary),
                    ),
            )
            .when(!self.plan.known_published_refs.is_empty(), |el| {
                el.child(
                    div()
                        .p_2p5()
                        .rounded_lg()
                        .border_1()
                        .border_color(rgb(p.warning))
                        .bg(rgb(p.panel))
                        .text_size(appearance::ui_text(11.))
                        .child(format!(
                            "Locally known remote references containing current HEAD: {}. Resetting will rewrite history relative to them.",
                            self.plan
                                .known_published_refs
                                .iter()
                                .map(|reference| {
                                    gitturtle_core::strip_bidi_controls(&reference.name)
                                        .into_owned()
                                })
                                .collect::<Vec<_>>()
                                .join(", ")
                        )),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .children(
                        [
                            (ResetMode::Soft, "reset-mode-soft", "Soft", "Reset mode: Soft"),
                            (ResetMode::Mixed, "reset-mode-mixed", "Mixed", "Reset mode: Mixed"),
                            (ResetMode::Hard, "reset-mode-hard", "Hard", "Reset mode: Hard"),
                        ]
                        .into_iter()
                        .map(|(mode, id, label, a11y)| {
                            button(id, label, "", self.mode == mode)
                                .debug_selector(move || id.into())
                                .accessibility_label(a11y)
                                .toggled(self.mode == mode)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.mode = mode;
                                    cx.notify();
                                }))
                        }),
                    ),
            )
            .child(
                div()
                    .text_size(appearance::ui_text(11.))
                    .text_color(if self.mode == ResetMode::Hard {
                        rgb(p.warning)
                    } else {
                        rgb(p.muted)
                    })
                    .child(mode_detail),
            )
    }
}

#[derive(Clone, Default)]
pub struct ResetDialogState {
    requested: Rc<Cell<bool>>,
    submitted: Rc<Cell<bool>>,
}

impl ResetDialogState {
    pub fn new() -> Self {
        Self::default()
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "Reset confirmation dialog receives plan, mode state, form entity, and host callbacks"
)]
pub fn build_reset_dialog(
    dialog: AlertDialog,
    host: Rc<dyn RecoveryHost>,
    repository: Option<PathBuf>,
    plan: Arc<ResetPlan>,
    form_view: Entity<ResetForm>,
    state: ResetDialogState,
    window: &mut Window,
    cx: &App,
) -> AlertDialog {
    let labels = appearance::labels(cx);
    let mode = form_view.read(cx).mode;
    let is_hard = mode == ResetMode::Hard;
    let requires_explicit = is_hard || !plan.known_published_refs.is_empty();
    let action_label = match mode {
        ResetMode::Soft => "Reset --soft",
        ResetMode::Mixed => "Reset --mixed",
        ResetMode::Hard => "Reset --hard",
    };
    let req = state.requested;
    let req_key = Rc::clone(&req);
    let req_ok = Rc::clone(&req);
    let submitted = state.submitted;
    let form_ok = form_view.clone();
    let plan_ok = Arc::clone(&plan);
    dialog
        .kind(DialogKind::Alert)
        .title(native_accessibility::dialog_title(
            "reset-branch-title",
            format!(
                "Reset {} to {}",
                plan.current.branch,
                short_oid(&plan.target.oid)
            ),
        ))
        .when(is_hard, |d| {
            d.child(
                div()
                    .p_2()
                    .mb_2()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(labels.warning))
                    .text_size(appearance::ui_text(11.))
                    .text_color(rgb(labels.warning))
                    .child(
                        "Hard reset permanently discards uncommitted tracked changes. Choose Soft or Mixed above to keep working files.",
                    ),
            )
        })
        .width(appearance::dialog_width(px(580.), window))
        .max_h(dialog_max_height(window))
        .child(form_view)
        .footer(
            div()
                .flex()
                .items_center()
                .justify_end()
                .gap_2()
                .child(
                    dialog_cancel("cancel-reset-branch", "Cancel")
                        .debug_selector(|| "cancel-reset-branch".into())
                        .on_action(|_: &Confirm, window, cx| {
                            window.dispatch_action(Box::new(Cancel), cx)
                        })
                        .on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(Cancel), cx)
                        }),
                )
                .child(
                    button("confirm-reset-branch", action_label, "", !is_hard)
                        .debug_selector(|| "confirm-reset-branch".into())
                        .when(is_hard, |btn| btn.danger())
                        .on_action(move |_: &Confirm, _, cx| {
                            req_key.set(true);
                            cx.propagate();
                        })
                        .on_click(move |_, window, cx| {
                            req.set(true);
                            window.dispatch_action(
                                Box::new(Confirm { secondary: false }),
                                cx,
                            );
                        }),
                ),
        )
        .on_ok(move |_, window, cx| {
            let mode = form_ok.read(cx).mode;
            if requires_explicit && !req_ok.replace(false) {
                return false;
            }
            req_ok.set(false);
            if submitted.replace(true) {
                return true;
            }
            if host.is_current_repository(repository.as_deref(), cx)
                && host.operation_busy(cx).is_none()
            {
                host.write_command(
                    WriteCommand::Recovery(
                        RecoveryCommand::Reset {
                            plan: (*plan_ok).clone(),
                            mode,
                        }
                        .into(),
                    ),
                    "Resetting branch…",
                    window,
                    cx,
                );
            }
            true
        })
}

pub struct StashForm {
    host: Rc<dyn RecoveryHost>,
    pub repository: Option<PathBuf>,
    pub selected_paths: Option<Vec<PathBuf>>,
    pub name: Entity<InputState>,
    pub include_untracked: bool,
    pub keep_index: bool,
    pub staged_only: bool,
    pub error: Option<String>,
    pub pause_ended: Option<RefusedFor>,
    pub opened: usize,
}

impl StashForm {
    pub fn new(
        host: Rc<dyn RecoveryHost>,
        repository: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new_with_paths(host, repository, None, window, cx)
    }

    pub fn new_with_paths(
        host: Rc<dyn RecoveryHost>,
        repository: Option<PathBuf>,
        selected_paths: Option<Vec<PathBuf>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = cx
            .new(|cx| InputState::new(window, cx).placeholder("WIP on current branch (optional)"));
        Self {
            host,
            repository,
            selected_paths,
            name,
            include_untracked: false,
            keep_index: false,
            staged_only: false,
            error: None,
            pause_ended: None,
            opened: 0,
        }
    }

    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.pause_ended = None;
        let name = self.name.read(cx).value().to_string();
        let include_untracked = self.include_untracked;
        let keep_index = self.keep_index;
        let staged_only = self.staged_only;
        let selected_paths = self.selected_paths.clone();
        let form = cx.entity();
        let host = Rc::clone(&self.host);
        let failure: FailureCallback = Box::new(move |error, window, cx| {
            form.update(cx, |form, cx| {
                form.error = Some(error);
                cx.notify();
            });
            show_stash_form_dialog(form, window, cx);
        });
        host.stash_submit(
            self.repository.clone(),
            name,
            include_untracked,
            keep_index,
            staged_only,
            selected_paths,
            failure,
            window,
            cx,
        )
    }
}

impl Render for StashForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let staged_disabled =
            self.include_untracked || self.keep_index || self.selected_paths.is_some();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_size(appearance::ui_text(12.))
                    .text_color(rgb(p.muted))
                    .child(match &self.selected_paths {
                        Some(paths) => format!(
                            "Pause {} in a stash snapshot while keeping other working files untouched.",
                            counted(paths.len(), "selected file", "selected files")
                        ),
                        None => "Pause the current work and keep a stash snapshot you can inspect before restoring.".to_owned(),
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child("Stash name (optional)")
                    .child(Input::new(&self.name).aria_label("Stash name")),
            )
            .child(
                Checkbox::new("stash-include-untracked")
                    .label("Include untracked files")
                    .checked(self.include_untracked)
                    .disabled(self.staged_only)
                    .on_click(cx.listener(|this, checked, _, cx| {
                        this.include_untracked = *checked;
                        if this.include_untracked {
                            this.staged_only = false;
                        }
                        cx.notify();
                    })),
            )
            .child(
                Checkbox::new("stash-keep-index")
                    .label("Keep staged changes (--keep-index)")
                    .checked(self.keep_index)
                    .disabled(self.staged_only)
                    .on_click(cx.listener(|this, checked, _, cx| {
                        this.keep_index = *checked;
                        if this.keep_index {
                            this.staged_only = false;
                        }
                        cx.notify();
                    })),
            )
            .when(self.selected_paths.is_none(), |col| {
                col.child(
                    Checkbox::new("stash-staged-only")
                        .label("Stash staged changes only (--staged)")
                        .checked(self.staged_only)
                        .disabled(staged_disabled)
                        .on_click(cx.listener(|this, checked, _, cx| {
                            this.staged_only = *checked;
                            if this.staged_only {
                                this.include_untracked = false;
                                this.keep_index = false;
                            }
                            cx.notify();
                        })),
                )
            })
            .children(form_line(
                self.error.as_deref(),
                self.pause_ended,
                REVIEW_STASH,
                self.opened,
                cx,
            ))
    }
}

pub fn build_stash_form_dialog(
    dialog: AlertDialog,
    form: Entity<StashForm>,
    window: &mut Window,
) -> AlertDialog {
    let submit = form.clone();
    dialog
        .title("Save changes to stash")
        .width(appearance::dialog_width(px(520.), window))
        .max_h(dialog_max_height(window))
        .child(form)
        .footer(dialog_footer("Review stash", Some("Cancel")))
        .on_ok(move |_, window, cx| submit.update(cx, |form, cx| form.submit(window, cx)))
}

fn show_stash_form_dialog(form: Entity<StashForm>, window: &mut Window, cx: &mut App) {
    form.update(cx, |form, _| form.opened += 1);
    window.open_alert_dialog(cx, move |dialog, window, _| {
        build_stash_form_dialog(dialog, form.clone(), window)
    });
}

pub fn refusal_ended(
    error: &mut Option<String>,
    ended: &mut Option<RefusedFor>,
    conflicts: bool,
) -> Option<RefusedFor> {
    let cause = error
        .as_deref()
        .and_then(gitturtle_core::paused_recovery_operation)
        .filter(|cause| cause.is_none() == conflicts)?;
    *error = None;
    *ended = Some(cause);
    Some(cause)
}

pub fn form_line(
    error: Option<&str>,
    pause_ended: Option<RefusedFor>,
    review: &str,
    opened: usize,
    cx: &App,
) -> Option<AnyElement> {
    match error {
        Some(error) => Some(native_accessibility::refusal_line(
            "recovery-form-error",
            opened,
            error.to_owned(),
            |line| {
                line.max_h(px(130.))
                    .overflow_y_scroll()
                    .text_size(appearance::ui_text(12.))
                    .text_color(rgb(palette(cx).warning))
            },
        )),
        None => pause_ended.map(|operation| {
            let line = pause_ended_line(operation, review);
            static_text(
                div()
                    .id("recovery-form-note")
                    .debug_selector(|| "recovery-form-note".into())
                    .role(Role::Status)
                    .aria_label(line.clone())
                    .polite()
                    .text_size(appearance::ui_text(12.))
                    .text_color(rgb(palette(cx).muted))
                    .child(line.clone()),
                line,
            )
            .into_any_element()
        }),
    }
}

pub fn form_error(error: &str, cx: &App) -> AnyElement {
    native_accessibility::clips_children(
        div()
            .id("recovery-form-error")
            .debug_selector(|| "recovery-form-error".into())
            .alert(error.to_owned())
            .max_h(px(130.))
            .overflow_y_scroll()
            .text_size(appearance::ui_text(12.))
            .text_color(rgb(palette(cx).warning))
            .child(error.to_owned()),
    )
    .into_any_element()
}

pub fn build_stashes_dialog(
    dialog: AlertDialog,
    browser: Entity<StashBrowser>,
    returning: bool,
    window: &mut Window,
) -> AlertDialog {
    dialog
        .when(returning, |dialog| dialog.entrance(DialogEntrance::None))
        .title(native_accessibility::dialog_title(
            "stashes-title",
            "Stashes",
        ))
        .width(appearance::dialog_width(px(1060.), window))
        .max_h(dialog_max_height(window))
        .footer(dialog_dismiss_footer("Close"))
        .content(move |content, _, _| content.min_h_0().child(browser.clone()))
}

pub type ReopenStashFn = Rc<dyn Fn(&mut Window, &mut App)>;

#[expect(
    clippy::too_many_arguments,
    reason = "Create-branch-from-stash dialog mirrors stash entry metadata and host callbacks"
)]
pub fn build_create_branch_from_stash_dialog(
    dialog: AlertDialog,
    host: Rc<dyn RecoveryHost>,
    repo: GitRepository,
    stash: StashEntry,
    branch_input: Entity<InputState>,
    error_slot: Rc<RefCell<Option<String>>>,
    reopen: ReopenStashFn,
    window: &mut Window,
    cx: &App,
) -> AlertDialog {
    let p = palette(cx);
    let labels = appearance::labels(cx);
    let repository = repo.path().to_owned();
    let submit_input = branch_input.clone();
    let submit_error = Rc::clone(&error_slot);
    let current_error = error_slot.borrow().clone();
    dialog
        .title("Create branch from stash")
        .width(appearance::dialog_width(px(480.), window))
        .max_h(dialog_max_height(window))
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_size(appearance::ui_text(12.))
                        .text_color(rgb(p.muted))
                        .child(format!(
                            "Create a new branch at the base commit of “{}” ({}), apply the stash, and drop it if it applies cleanly.",
                            stash.name,
                            short_oid(&stash.oid)
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child("Branch name")
                        .child(Input::new(&branch_input).aria_label("New branch name")),
                )
                .when_some(current_error, |col, err| {
                    col.child(
                        div()
                            .id("stash-branch-error")
                            .alert(err.clone())
                            .text_size(appearance::ui_text(11.))
                            .text_color(rgb(labels.warning))
                            .child(err),
                    )
                }),
        )
        .footer(dialog_footer("Create branch", Some("Cancel")))
        .on_cancel(move |_, window, cx| {
            reopen(window, cx);
            true
        })
        .on_ok(move |_, window, cx| {
            let branch = submit_input.read(cx).value().trim().to_owned();
            if branch.is_empty() {
                *submit_error.borrow_mut() = Some("Enter a branch name.".into());
                window.refresh();
                return false;
            }
            if !host.is_current_repository(Some(&repository), cx)
                || host.operation_busy(cx).is_some()
            {
                return true;
            }
            let Some(expected_gen) = host.recovery_generation_next(cx) else {
                return true;
            };
            let Some(executor) = host.operations(cx) else {
                return true;
            };
            let stash = stash.clone();
            let repo = repo.clone();
            let repository = repository.clone();
            let host = Rc::clone(&host);
            let response = executor.submit_read(move || repo.stash_branch_plan(&stash));
            window
                .spawn(cx, async move |cx| {
                let Ok(result) = response.await else {
                    return;
                };
                let _ = cx.update(|window, cx| {
                    if !host.is_current_repository(Some(&repository), cx)
                        || !host.recovery_generation_matches(expected_gen, cx)
                        || host.operation_busy(cx).is_some()
                    {
                        return;
                    }
                    match result {
                        Ok(plan) => {
                            host.write_command(
                                WriteCommand::Recovery(
                                    RecoveryCommand::BranchFromStash { plan, branch }.into(),
                                ),
                                "Creating branch from stash…",
                                window,
                                cx,
                            );
                        }
                        Err(err) => {
                            host.report_operation_error(&err, cx);
                        }
                    }
                });
            })
            .detach();
            true
        })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StashArea {
    Staged,
    Unstaged,
    Untracked,
}

impl StashArea {
    pub fn label(self) -> &'static str {
        match self {
            Self::Staged => "Staged",
            Self::Unstaged => "Unstaged",
            Self::Untracked => "Untracked",
        }
    }

    pub fn files(self, snapshot: &StashSnapshot) -> &[FileChange] {
        match self {
            Self::Staged => &snapshot.staged,
            Self::Unstaged => &snapshot.unstaged,
            Self::Untracked => &snapshot.untracked,
        }
    }
}

pub struct StashBrowser {
    host: Rc<dyn RecoveryHost>,
    pub repository: GitRepository,
    pub metadata: SerialExecutor,
    pub preview_worker: Box<dyn ReviewWorker>,
    pub generation: u64,
    preview_generation: u64,
    showing: system_preview::Showing,
    pub metadata_task: Option<Task<()>>,
    pub list_task: Option<Task<()>>,
    pub(crate) list_generation: u64,
    list_quiet: bool,
    pub(crate) read_owed: bool,
    pub(crate) spoken_refresh: Option<SpokenRefresh>,
    pub preview_task: Option<Task<()>>,
    pub page: Option<StashPage>,
    pub offset: usize,
    pub selected: Option<usize>,
    pub snapshot: Option<Arc<StashSnapshot>>,
    pub area: StashArea,
    pub selected_file: Option<usize>,
    pub content: Option<Arc<ReviewContent>>,
    pub text_mode: usize,
    pub editors: [Option<Entity<EditorState>>; 3],
    pub(crate) decoration: Option<PatchDecorations>,
    pub patch_view: Option<Entity<diff_view::DiffView>>,
    pub stash_scroll: UniformListScrollHandle,
    pub detail: FocusReveal,
    pub file_scroll: UniformListScrollHandle,
    pub stash_focus: FocusHandle,
    pub dialog_focus: Option<FocusHandle>,
    pub file_focus: FocusHandle,
    pub refresh_focus: FocusHandle,
    opening: bool,
    pub(crate) inspection_focus: FocusHandle,
    pub loading: Option<&'static str>,
    pub error: Option<String>,
    pub preview_error: Option<String>,
    lfs_failure_line: lfs_download::FailureLine,
    pub restore_index: bool,
    pub(crate) restoring: Option<(RestoreRequest, u64)>,
    pub restore_line: Option<String>,
    restore_alert: Option<copy_feedback::Alerted>,
    read_alert: Option<copy_feedback::Alerted>,
    pub pause_ended: Option<RefusedFor>,
    pub reveal_note: Rc<Cell<Option<NoteReveal>>>,
    pub note_lines: Rc<Cell<usize>>,
    restore_at: Rc<Cell<Option<Bounds<Pixels>>>>,
    messages_laid_out: LaidOutMessages,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum MessageLine {
    Row(usize),
    Title,
}

type LaidOutMessages = Rc<RefCell<HashMap<MessageLine, MessageLaidOut>>>;

struct MessageLaidOut {
    message: String,
    width: Pixels,
    size: Pixels,
    font: Font,
    scale: f32,
    cut: bool,
}

fn measure_message(
    laid_out: &LaidOutMessages,
    line: MessageLine,
    message: String,
    size: Pixels,
) -> impl FnOnce(Bounds<Pixels>, &mut Window, &mut App) + 'static {
    let recorded = Rc::clone(laid_out);
    move |room, window, _| {
        let width = room.size.width;
        let style = window.text_style();
        let font = style.font();
        let scale = window.scale_factor();
        let mut laid = recorded.borrow_mut();
        if laid.get(&line).is_some_and(|laid| {
            laid.width == width
                && laid.size == size
                && laid.font == font
                && laid.scale == scale
                && laid.message == message
        }) {
            return;
        }
        let run = style.to_run(message.len());
        let cut = window
            .text_system()
            .shape_line(message.clone().into(), size, &[run], None)
            .width()
            > width;
        laid.insert(
            line,
            MessageLaidOut {
                message,
                width,
                size,
                font,
                scale,
                cut,
            },
        );
    }
}

fn message_tooltip(
    laid_out: &LaidOutMessages,
    line: MessageLine,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let laid_out = Rc::clone(laid_out);
    move |window, cx| {
        let cut = laid_out
            .borrow()
            .get(&line)
            .filter(|laid| laid.cut)
            .map(|laid| laid.message.clone());
        match cut {
            Some(message) => Tooltip::new(message).build(window, cx),
            None => cx.new(|_| gpui::EmptyView).into(),
        }
    }
}

impl Drop for StashBrowser {
    fn drop(&mut self) {
        pause_review_content(self.content.as_deref());
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RestoreRequest {
    stash: String,
    restore_index: bool,
    generation: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoteReveal {
    Pressed(Option<WeakFocusHandle>),
    PauseEnded,
}

impl NoteReveal {
    fn due_in(next: &Cell<Option<Self>>, cause: Self) {
        let cause = match next.take() {
            Some(pressed @ Self::Pressed(_)) if cause == Self::PauseEnded => pressed,
            _ => cause,
        };
        next.set(Some(cause));
    }
}

fn stash_page(
    repo: &GitRepository,
    offset: usize,
    sought: Option<&str>,
) -> anyhow::Result<(usize, StashPage)> {
    let page = repo.stash_list(offset, STASH_PAGE_SIZE)?;
    let Some(sought) = sought else {
        return Ok((offset, page));
    };
    if page.entries.iter().any(|stash| stash.oid == sought) {
        return Ok((offset, page));
    }
    let mut from = 0;
    loop {
        let wide = repo.stash_list(from, STASH_SEEK_SIZE)?;
        if let Some(row) = wide.entries.iter().position(|stash| stash.oid == sought) {
            let holding = (from + row) / STASH_PAGE_SIZE * STASH_PAGE_SIZE;
            return Ok((holding, repo.stash_list(holding, STASH_PAGE_SIZE)?));
        }
        match wide.next_offset {
            Some(next) => from = next,
            None => return Ok((offset, page)),
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl StashBrowser {
    pub fn lands(browser: &Entity<Self>, cx: &mut VisualTestContext) {
        for _ in 0..2 {
            browser.read_with(cx, |browser, _| browser.metadata.drain());
            gitturtle_ui::test_support::draw(cx);
        }
        assert!(
            browser.read_with(cx, |browser, _| browser.reading().is_none()
                && browser.loading.is_none()),
            "the Stashes read lands"
        );
    }

    pub fn invoke_select_stash(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_stash(index, window, cx);
    }

    pub fn invoke_load_page(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.load_page(offset, window, cx);
    }

    pub fn invoke_restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.restore(window, cx);
    }

    pub fn invoke_drop_stash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.drop_stash(window, cx);
    }

    pub fn invoke_pop_stash_entry(
        &mut self,
        stash: StashEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pop_stash_entry(stash, window, cx);
    }

    pub fn invoke_create_branch_from_stash_entry(
        &mut self,
        stash: StashEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.create_branch_from_stash_entry(stash, window, cx);
    }

    pub fn invoke_refuse(
        &mut self,
        message: String,
        held: Option<WeakFocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.refuse(message, held, window, cx);
    }

    pub fn invoke_choose_area(&mut self, area: StashArea, cx: &mut Context<Self>) {
        self.choose_area(area, cx);
    }

    pub fn is_reading(&self) -> Option<&'static str> {
        self.reading()
    }

    pub fn is_preparing(&self, cx: &App) -> bool {
        self.preparing(cx)
    }

    pub fn current_files(&self) -> &[FileChange] {
        self.files()
    }

    pub fn preview_retained_bytes_for_test(&self) -> usize {
        self.preview_retained_bytes()
    }

    pub fn end_paused_refusal_for_test(&mut self, conflicts: bool, cx: &mut Context<Self>) -> bool {
        let ended = refusal_ended(&mut self.restore_line, &mut self.pause_ended, conflicts);
        if ended.is_some() {
            self.reveal_note_for(NoteReveal::PauseEnded);
            cx.notify();
            true
        } else {
            false
        }
    }
}

impl StashBrowser {
    pub fn new(
        host: Rc<dyn RecoveryHost>,
        repository: GitRepository,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let preview_worker = host.new_worker(cx);
        let mut this = Self {
            host,
            repository,
            metadata: SerialExecutor::new("stash-metadata"),
            preview_worker,
            generation: 0,
            preview_generation: 0,
            showing: system_preview::Showing::next(),
            metadata_task: None,
            list_task: None,
            list_generation: 0,
            list_quiet: false,
            read_owed: false,
            spoken_refresh: None,
            preview_task: None,
            page: None,
            offset: 0,
            selected: None,
            snapshot: None,
            area: StashArea::Staged,
            selected_file: None,
            content: None,
            text_mode: 0,
            editors: [None, None, None],
            decoration: None,
            patch_view: None,
            stash_scroll: UniformListScrollHandle::new(),
            detail: FocusReveal::new(Trigger::Keyboard),
            file_scroll: UniformListScrollHandle::new(),
            stash_focus: cx.focus_handle().tab_stop(true),
            dialog_focus: None,
            file_focus: cx.focus_handle().tab_stop(true),
            refresh_focus: cx.focus_handle(),
            opening: true,
            inspection_focus: cx.focus_handle(),
            loading: None,
            error: None,
            preview_error: None,
            lfs_failure_line: lfs_download::FailureLine::new("stash-lfs-failure", cx),
            restore_index: false,
            restoring: None,
            restore_line: None,
            restore_alert: None,
            read_alert: None,
            pause_ended: None,
            reveal_note: Default::default(),
            note_lines: Rc::new(Cell::new(2)),
            restore_at: Default::default(),
            messages_laid_out: Default::default(),
        };
        cx.on_release(|this, cx| this.cancel_restore(cx)).detach();
        this.load_page(0, window, cx);
        this
    }

    /// Notifies `StashBrowser` when an integration pause or conflict resolution ends.
    pub fn handle_pause_or_conflicts_ended(
        &mut self,
        conflicts: bool,
        cx: &mut Context<Self>,
    ) -> Option<RefusedFor> {
        let ended = refusal_ended(&mut self.restore_line, &mut self.pause_ended, conflicts)?;
        self.reveal_note_for(NoteReveal::PauseEnded);
        cx.notify();
        Some(ended)
    }

    fn is_current(&self, cx: &App) -> bool {
        self.host
            .is_current_repository(Some(self.repository.path()), cx)
    }

    fn opener(&self, cx: &App) -> system_preview::Opener {
        let ring = self.host.focus_ring(cx).unwrap_or_default();
        system_preview::Opener::new(self.host.preview_host(cx), self.showing)
            .revealed_by(self.detail.clone(), appearance::button_ring_room(cx))
            .ringed_by(ring)
    }

    pub(crate) fn clear_preview(&mut self) {
        pause_review_content(self.content.as_deref());
        self.preview_generation = self.preview_generation.wrapping_add(1);
        self.showing = system_preview::Showing::next();
        self.preview_worker.cancel();
        self.preview_task = None;
        self.content = None;
        self.editors = [None, None, None];
        self.decoration = None;
        self.patch_view = None;
        self.preview_error = None;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn preview_retained_bytes(&self) -> usize {
        self.content
            .as_ref()
            .map_or(0, |content| content.bytes().saturating_mul(4))
            + self
                .decoration
                .as_ref()
                .map_or(0, PatchDecorations::retained_bytes)
    }

    pub(crate) fn load_page(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_restore(cx);
        self.generation = self.generation.wrapping_add(1);
        self.metadata_task = None;
        self.clear_preview();
        self.release_inspection_focus(window, cx);
        self.snapshot = None;
        self.detail.scroll().set_offset(Point::default());
        let kept = self
            .selected
            .and_then(|index| self.page.as_ref()?.entries.get(index))
            .map(|stash| stash.oid.clone());
        self.selected = None;
        self.selected_file = None;
        self.loading = Some(READING_LIST);
        self.error = None;
        self.forget_restore_line(cx);
        self.forget_read_alert(cx);
        self.list_quiet = false;
        self.read_list(offset, kept, window, cx);
    }

    pub fn refresh_saved_stashes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.metadata_task.is_some() || self.list_task.is_some() {
            return;
        }
        self.spoken_refresh = Some(SpokenRefresh::Pending);
        if self.snapshot.is_none() || self.error.is_some() {
            self.load_page(self.offset, window, cx);
            return;
        }
        self.list_quiet = true;
        self.read_list(self.offset, None, window, cx);
    }

    pub fn read_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.metadata_task.is_some() || self.list_task.is_some() {
            self.read_owed = true;
            return;
        }
        self.read_owed = false;
        self.refresh_saved_stashes(window, cx);
        if self.spoken_refresh.is_some() {
            self.spoken_refresh = Some(SpokenRefresh::Quiet);
        }
    }

    fn pay_owed_read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_owed {
            cx.defer_in(window, |this, window, cx| {
                if this.read_owed {
                    this.read_again(window, cx);
                }
            });
        }
    }

    fn read_list(
        &mut self,
        offset: usize,
        kept: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.list_generation = self.list_generation.wrapping_add(1);
        let generation = self.list_generation;
        let repo = self.repository.clone();
        let sought = self
            .list_quiet
            .then(|| {
                self.snapshot
                    .as_ref()
                    .map(|snapshot| snapshot.stash.oid.clone())
            })
            .flatten();
        let response = self
            .metadata
            .submit_read(move || stash_page(&repo, offset, sought.as_deref()));
        self.list_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = response.await.unwrap_or_else(|_| {
                Err(anyhow::anyhow!(
                    "Stash listing was interrupted. Refresh to try again."
                ))
            });
            let _ = this.update_in(cx, |this, window, cx| {
                if this.list_generation != generation {
                    return;
                }
                this.list_task = None;
                this.pay_owed_read(window, cx);
                let quiet = std::mem::replace(&mut this.list_quiet, false);
                let opening = std::mem::take(&mut this.opening);
                this.loading = this.reading();
                if !this.is_current(cx) {
                    this.spoken_refresh = None;
                    this.read_alert = Some(alert_error_line(
                        &mut this.error,
                        "The repository changed. Close this inspector and open Stashes again.",
                        window,
                        cx,
                    ));
                    cx.notify();
                    return;
                }
                let asked = offset;
                match result {
                    Ok((offset, page)) if page.entries.is_empty() && offset > 0 => {
                        if quiet {
                            this.spoken_refresh = this.spoken_refresh.map(|_| SpokenRefresh::Gone);
                        }
                        this.load_page(0, window, cx);
                    }
                    Ok((offset, page)) => {
                        let chosen = this
                            .selected
                            .and_then(|index| this.page.as_ref()?.entries.get(index))
                            .cloned();
                        if offset != asked
                            && chosen.as_ref().is_some_and(|stash| {
                                !page.entries.iter().any(|entry| entry.oid == stash.oid)
                            })
                        {
                            let chosen = chosen.map(|stash| stash.oid);
                            this.read_list(asked, chosen, window, cx);
                            this.loading = this.reading();
                            cx.notify();
                            return;
                        }
                        let index = chosen
                            .as_ref()
                            .map(|stash| &stash.oid)
                            .or(kept.as_ref())
                            .and_then(|oid| {
                                page.entries.iter().position(|stash| stash.oid == *oid)
                            });
                        let unchanged = chosen.as_ref().is_some_and(|stash| {
                            index.is_some_and(|index| page.entries[index] == *stash)
                        });
                        if quiet
                            && let Some(index) = index
                            && let Some(snapshot) = this.snapshot.as_mut()
                            && snapshot.stash.oid == page.entries[index].oid
                        {
                            Arc::make_mut(snapshot).stash = page.entries[index].clone();
                            let in_view =
                                this.selected.is_some_and(|row| this.stash_row_in_view(row));
                            this.selected = Some(index);
                            this.page = Some(page);
                            this.offset = offset;
                            if in_view {
                                this.stash_scroll
                                    .scroll_to_item(index, ScrollStrategy::Nearest);
                            }
                            if this
                                .content
                                .as_deref()
                                .is_some_and(ReviewContent::has_changeable_lfs)
                                && let Some(file_index) = this.selected_file
                            {
                                this.select_file(file_index, window, cx);
                            }
                            this.say_refreshed(window, cx);
                            cx.notify();
                            return;
                        }
                        this.page = Some(page);
                        this.offset = offset;
                        match index {
                            Some(index) => {
                                this.stash_scroll
                                    .scroll_to_item(index, ScrollStrategy::Center);
                                if unchanged {
                                    this.selected = Some(index);
                                } else {
                                    this.selected = None;
                                    this.read_stash(index, window, cx);
                                }
                            }
                            None => {
                                if chosen.is_some() {
                                    this.spoken_refresh =
                                        this.spoken_refresh.map(|_| SpokenRefresh::Gone);
                                    this.select_none(window, cx);
                                }
                                this.stash_scroll.scroll_to_item(0, ScrollStrategy::Top);
                            }
                        }
                    }
                    Err(error) => {
                        this.spoken_refresh = None;
                        this.read_alert = Some(alert_error_line(
                            &mut this.error,
                            format!("{error:#}"),
                            window,
                            cx,
                        ));
                    }
                }
                if this.list_task.is_none() {
                    this.say_refreshed(window, cx);
                }
                if opening
                    && this
                        .page
                        .as_ref()
                        .is_some_and(|page| page.entries.is_empty())
                    && this.stash_focus.is_focused(window)
                {
                    window.focus(&this.refresh_focus, cx);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn say_refreshed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(spoken) = self
            .spoken_refresh
            .take()
            .filter(|spoken| *spoken != SpokenRefresh::Quiet)
        else {
            return;
        };
        let Some(page) = self.page.as_ref() else {
            return;
        };
        let text = if spoken == SpokenRefresh::Gone {
            "Saved stash no longer listed".to_owned()
        } else {
            let stashes = spoken_page(self.offset, page.next_offset, page.entries.len());
            match self.selected.and_then(|index| page.entries.get(index)) {
                Some(stash) => format!("{stashes}, {} selected", stash.selector),
                None => stashes,
            }
        };
        copy_feedback::announce(window, cx, text);
    }

    pub(crate) fn refresh_name(&self) -> SharedString {
        if self
            .page
            .as_ref()
            .is_some_and(|page| page.entries.is_empty())
        {
            format!("Refresh saved stashes. {NO_SAVED_STASHES}").into()
        } else {
            "Refresh saved stashes".into()
        }
    }

    pub(crate) fn stash_row_in_view(&self, row: usize) -> bool {
        let rows = self.page.as_ref().map_or(0, |page| page.entries.len());
        let state = self.stash_scroll.0.borrow();
        let Some(size) = state.last_item_size.filter(|_| rows > 0) else {
            return false;
        };
        let height = size.contents.height / rows as f32;
        let top = height * row as f32 + state.base_handle.offset().y;
        top < size.item.height && top + height > px(0.)
    }

    pub fn reading(&self) -> Option<&'static str> {
        if self.metadata_task.is_some() {
            Some(READING_STASH)
        } else if self.list_task.is_some() && !self.list_quiet {
            Some(READING_LIST)
        } else {
            None
        }
    }

    fn select_none(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_restore(cx);
        self.generation = self.generation.wrapping_add(1);
        self.metadata_task = None;
        self.clear_preview();
        self.release_inspection_focus(window, cx);
        self.snapshot = None;
        self.selected = None;
        self.selected_file = None;
        self.error = None;
        self.loading = self.reading();
        self.forget_restore_line(cx);
        self.forget_read_alert(cx);
    }

    fn release_inspection_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.snapshot.is_some() && self.inspection_focus.contains_focused(window, cx) {
            window.focus(&self.stash_focus, cx);
        }
    }

    pub fn select_stash(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .page
            .as_ref()
            .is_some_and(|page| index < page.entries.len())
        {
            window.focus(&self.stash_focus, cx);
            self.read_stash(index, window, cx);
        }
    }

    fn read_stash(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(stash) = self
            .page
            .as_ref()
            .and_then(|page| page.entries.get(index))
            .cloned()
        else {
            return;
        };
        if self.selected == Some(index) && self.error.is_none() {
            return;
        }
        self.cancel_restore(cx);
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        self.clear_preview();
        self.release_inspection_focus(window, cx);
        self.snapshot = None;
        self.detail.scroll().set_offset(Point::default());
        self.selected = Some(index);
        self.selected_file = None;
        self.loading = Some(READING_STASH);
        self.error = None;
        self.forget_restore_line(cx);
        self.forget_read_alert(cx);
        let repo = self.repository.clone();
        let response = self
            .metadata
            .submit_read(move || repo.stash_snapshot(&stash));
        self.metadata_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = response.await.unwrap_or_else(|_| {
                Err(anyhow::anyhow!(
                    "Stash inspection was interrupted. Select the stash again."
                ))
            });
            let _ = this.update_in(cx, |this, window, cx| {
                if this.generation != generation {
                    return;
                }
                this.metadata_task = None;
                this.pay_owed_read(window, cx);
                this.loading = this.reading();
                if !this.is_current(cx) {
                    this.read_alert = Some(alert_error_line(
                        &mut this.error,
                        "The repository changed. Open Stashes again.",
                        window,
                        cx,
                    ));
                    cx.notify();
                    return;
                }
                match result {
                    Ok(snapshot) => {
                        this.area = [StashArea::Staged, StashArea::Unstaged, StashArea::Untracked]
                            .into_iter()
                            .find(|area| !area.files(&snapshot).is_empty())
                            .unwrap_or(StashArea::Staged);
                        this.snapshot = Some(Arc::new(snapshot));
                        this.file_scroll.scroll_to_item(0, ScrollStrategy::Top);
                    }
                    Err(error) => {
                        this.read_alert = Some(alert_error_line(
                            &mut this.error,
                            format!("{error:#}"),
                            window,
                            cx,
                        ));
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(crate) fn choose_area(&mut self, area: StashArea, cx: &mut Context<Self>) {
        if self.area == area {
            return;
        }
        self.area = area;
        self.selected_file = None;
        self.clear_preview();
        self.file_scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    pub(crate) fn files(&self) -> &[FileChange] {
        self.snapshot
            .as_ref()
            .map_or(&[], |snapshot| self.area.files(snapshot))
    }

    pub fn select_file(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(file) = self.files().get(index).cloned() else {
            return;
        };
        window.focus(&self.file_focus, cx);
        self.clear_preview();
        self.selected_file = Some(index);
        let generation = self.preview_generation;
        let response = self
            .preview_worker
            .submit_preview(self.repository.clone(), file);
        self.preview_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = response.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.preview_generation != generation {
                    return;
                }
                this.preview_task = None;
                if !this.is_current(cx) {
                    this.preview_error = Some("The repository changed. Open Stashes again.".into());
                    cx.notify();
                    return;
                }
                match result {
                    Ok(Ok(content)) => {
                        this.content = Some(content);
                        this.ensure_editor(window, cx);
                    }
                    Ok(Err(error)) => this.preview_error = Some(format!("{error:#}")),
                    _ => {
                        this.preview_error =
                            Some("Preview was interrupted. Select the file again.".into())
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(crate) fn ensure_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.text_mode == 3 {
            return;
        }
        if self.editors[self.text_mode].is_some() {
            return;
        }
        let Some(ReviewContent::Text {
            patch,
            old,
            new,
            presentation,
            ..
        }) = self.content.as_deref()
        else {
            return;
        };
        let value = [patch, old, new][self.text_mode];
        let (editor, decoration) = text::editor_with_decorations(
            value,
            if self.text_mode == 0 { "diff" } else { "text" },
            (self.text_mode == 0).then_some(presentation.as_ref()),
            window,
            cx,
        );
        if self.text_mode == 0 {
            self.patch_view = Some(diff_view::new(editor.clone(), presentation, window, cx));
            self.decoration = decoration;
        }
        self.editors[self.text_mode] = Some(editor);
    }

    pub(crate) fn restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let stash = snapshot.stash.clone();
        let restore_index = self.restore_index;
        let repository = self.repository.path().to_owned();
        let request = RestoreRequest {
            stash: stash.oid.clone(),
            restore_index,
            generation: self.generation,
        };
        let browser = cx.entity().downgrade();
        let shown = browser.clone();
        let refused = request.clone();
        let held = window.focused(cx).map(|focus| focus.downgrade());
        let failure: FailureCallback = Box::new(move |message, window, cx| {
            if let Some(browser) = browser.upgrade().filter(|_| window.has_active_dialog(cx)) {
                browser.update(cx, |browser, cx| {
                    if browser.answered(&refused) {
                        browser.refuse(message, held, window, cx);
                    }
                });
            }
        });
        let asked = request.clone();
        let reviewing: ReviewingCallback = Box::new(move |window, cx| {
            let answers = shown
                .upgrade()
                .filter(|_| window.has_active_dialog(cx))
                .is_some_and(|browser| browser.update(cx, |browser, _| browser.answered(&asked)));
            if answers {
                window.close_dialog(cx);
            }
            answers
        });
        if let Some(read) = self.host.prepare_stash_restore(
            repository,
            stash,
            restore_index,
            false,
            failure,
            reviewing,
            window,
            cx,
        ) {
            self.restoring = Some((request, read));
            self.forget_restore_line(cx);
            cx.notify();
        }
    }

    fn answered(&mut self, request: &RestoreRequest) -> bool {
        let answers = self
            .restoring
            .as_ref()
            .is_some_and(|(asked, _)| asked == request)
            && self.generation == request.generation
            && self.restore_index == request.restore_index
            && self
                .snapshot
                .as_ref()
                .is_some_and(|snapshot| snapshot.stash.oid == request.stash);
        if answers {
            self.restoring = None;
        }
        answers
    }

    pub fn preparing(&self, cx: &App) -> bool {
        self.restoring
            .as_ref()
            .is_some_and(|(_, read)| self.host.recovery_preparation_active(*read, cx))
    }

    fn refusal(&self, cx: &App) -> (bool, bool) {
        let busy = self.reading().is_some();
        let (refused, dimmed) = dialog_refusal(&self.host, Some(self.repository.path()), cx);
        (busy || refused, busy || dimmed)
    }

    fn stacked_floor(room: Pixels, line: Pixels, window: &Window) -> Pixels {
        room + appearance::ui_size(28.) + window.rem_size() * 0.5 + line
    }

    pub(crate) fn stacked_list_minimum() -> Pixels {
        appearance::ui_size(38. + 58. + 36.) + px(4.)
    }

    pub(crate) fn review_restore(&self, focus: &FocusHandle, cx: &App) -> Button {
        let (refused, dimmed) = self.refusal(cx);
        let preparing = self.preparing(cx);
        let shown = preparing && dimmed;
        let cell = |text: &'static str, state: &'static str, visible: bool| {
            div()
                .row_start(1)
                .col_start(1)
                .flex()
                .justify_center()
                .when(!visible, |cell| cell.invisible())
                .when(visible, |cell| {
                    cell.debug_selector(move || format!("restore-saved-stash/{state}"))
                })
                .child(
                    div()
                        .min_w_0()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .line_height(relative(1.))
                        .child(text)
                        .children(appearance::text_probe(move || {
                            format!("restore-saved-stash/{state}/text")
                        })),
                )
        };
        let restore = button_frame("restore-saved-stash", "Review restore…", "", false)
            .primary()
            .child(
                div()
                    .grid()
                    .grid_cols(1)
                    .items_center()
                    .child(cell("Review restore…", "rest", !shown))
                    .child(cell(RESTORE_PREPARING, "preparing", shown)),
            )
            .accessibility_label(if preparing {
                RESTORE_PREPARING_NAME
            } else {
                "Review restore…"
            })
            .track_focus(focus)
            .debug_selector(|| "restore-saved-stash".into());
        refusing(restore, || "restore-saved-stash".into(), refused, dimmed)
    }

    pub(crate) fn cancel_restore(&mut self, cx: &mut App) {
        if let Some((_, read)) = self.restoring.take() {
            self.host.cancel_recovery_preparation(read, cx);
        }
    }

    pub(crate) fn refuse(
        &mut self,
        message: String,
        held: Option<WeakFocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let said = restore_said(&message);
        self.restore_alert = Some(copy_feedback::alert(window, cx, said));
        self.restore_line = Some(message);
        self.pause_ended = None;
        self.reveal_note_for(NoteReveal::Pressed(held));
        cx.notify();
    }

    pub fn reveal_note_for(&self, cause: NoteReveal) {
        NoteReveal::due_in(&self.reveal_note, cause);
    }

    fn forget_read_alert(&mut self, cx: &mut App) {
        if let Some(alerted) = self.read_alert.take() {
            copy_feedback::withdraw(alerted, cx);
        }
    }

    fn forget_restore_line(&mut self, cx: &mut App) {
        if let Some(alerted) = self.restore_alert.take() {
            copy_feedback::withdraw(alerted, cx);
        }
        self.restore_line = None;
        self.pause_ended = None;
        self.reveal_note.set(None);
    }

    fn restore_note(
        &self,
        lines: usize,
        stacked: bool,
        room: Pixels,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        if let Some(reason) = &self.restore_line {
            let report =
                !gitturtle_core::is_paused_recovery_refusal(reason) && first_line(reason).is_some();
            let shown = restore_said(reason);
            let tooltip = shown.clone();
            let note = static_text(
                div()
                    .id("stash-restore-refusal")
                    .debug_selector(|| "stash-restore-refusal".into())
                    .role(Role::Status)
                    .aria_label(shown.clone())
                    .text_size(appearance::ui_text(10.))
                    .text_color(rgb(p.warning))
                    .line_clamp(lines)
                    .text_ellipsis()
                    .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
                    .child(shown.clone()),
                shown,
            );
            if !report {
                return note.into_any_element();
            }
            let details = self.detail.focus("stash-restore-details", cx);
            let whole = reason.clone();
            let host = Rc::clone(&self.host);
            return div()
                .flex()
                .items_start()
                .gap_2()
                .child(note.flex_1().min_w_0())
                .child(
                    div()
                        .flex_shrink_0()
                        .when(stacked, |control| {
                            control
                                .on_children_prepainted(self.detail.control(details.clone(), room))
                        })
                        .child(
                            button("stash-restore-details", "Details…", "", false)
                                .track_focus(&details)
                                .debug_selector(|| "stash-restore-details".into())
                                .on_click(move |_, window, cx| {
                                    host.show_error_details(&whole, window, cx)
                                }),
                        ),
                )
                .into_any_element();
        }
        if let Some(operation) = self.pause_ended {
            let line = pause_ended_line(operation, REVIEW_RESTORE);
            let tooltip = line.clone();
            return static_text(
                div()
                    .id("stash-restore-ended")
                    .debug_selector(|| "stash-restore-ended".into())
                    .role(Role::Status)
                    .aria_label(line.clone())
                    .text_size(appearance::ui_text(10.))
                    .text_color(rgb(p.muted))
                    .line_clamp(lines)
                    .text_ellipsis()
                    .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
                    .child(line.clone()),
                line,
            )
            .into_any_element();
        }
        native_accessibility::text(
            "stash-restore-note",
            "Restoring keeps this stash saved. Drop it separately after checking the restored work.",
        )
        .text_size(appearance::ui_text(10.))
        .text_color(rgb(p.muted))
        .into_any_element()
    }

    fn drop_stash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let stash = snapshot.stash.clone();
        let repository = self.repository.path().to_owned();
        let accepted = self.host.is_current_repository(Some(&repository), cx)
            && self.host.operation_busy(cx).is_none();
        if !accepted {
            return;
        }
        let acted = window.focused(cx).filter(|_| {
            self.inspection_focus.contains_focused(window, cx)
                || self.stash_focus.is_focused(window)
                || self.refresh_focus.is_focused(window)
        });
        self.cancel_restore(cx);
        self.spoken_refresh = None;
        self.read_owed = false;
        let browser = cx.entity();
        let host = Rc::clone(&self.host);
        let reopen: crate::host::ReopenCallback = Box::new(move |window, cx| {
            host.reopen_stashes(browser.downgrade(), acted, window, cx);
        });
        window.close_dialog(cx);
        self.host.clear_stash_browser(cx);
        self.host.confirm_git_write(
            "Drop saved stash".into(),
            format!(
                "Remove “{}” ({}) from the saved stash list. Its saved changes will no longer be available here. Current index and working files stay as they are.\n\nInspect or restore any work you need before dropping this stash.",
                stash.name,
                short_oid(&stash.oid)
            ),
            "Drop stash",
            WriteCommand::Recovery(RecoveryCommand::DropStash { stash }.into()),
            Some(reopen),
            window,
            cx,
        );
    }

    fn pop_stash_entry(&mut self, stash: StashEntry, window: &mut Window, cx: &mut Context<Self>) {
        let restore_index = self.restore_index;
        let repository = self.repository.path().to_owned();
        let request = RestoreRequest {
            stash: stash.oid.clone(),
            restore_index,
            generation: self.generation,
        };
        let browser = cx.entity().downgrade();
        let shown = browser.clone();
        let refused = request.clone();
        let held = window.focused(cx).map(|focus| focus.downgrade());
        let failure: FailureCallback = Box::new(move |message, window, cx| {
            if let Some(browser) = browser.upgrade().filter(|_| window.has_active_dialog(cx)) {
                browser.update(cx, |browser, cx| {
                    if browser.answered(&refused) {
                        browser.refuse(message, held, window, cx);
                    }
                });
            }
        });
        let asked = request.clone();
        let reviewing: ReviewingCallback = Box::new(move |window, cx| {
            let answers = shown
                .upgrade()
                .filter(|_| window.has_active_dialog(cx))
                .is_some_and(|browser| browser.update(cx, |browser, _| browser.answered(&asked)));
            if answers {
                window.close_dialog(cx);
            }
            answers
        });
        if let Some(read) = self.host.prepare_stash_restore(
            repository,
            stash,
            restore_index,
            true,
            failure,
            reviewing,
            window,
            cx,
        ) {
            self.restoring = Some((request, read));
            self.forget_restore_line(cx);
            cx.notify();
        }
    }

    fn create_branch_from_stash_entry(
        &mut self,
        stash: StashEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let repository = self.repository.path().to_owned();
        let accepted = self.host.is_current_repository(Some(&repository), cx)
            && self.host.operation_busy(cx).is_none();
        if !accepted {
            return;
        }
        let acted = window.focused(cx).filter(|_| {
            self.inspection_focus.contains_focused(window, cx)
                || self.stash_focus.is_focused(window)
                || self.refresh_focus.is_focused(window)
        });
        self.cancel_restore(cx);
        self.spoken_refresh = None;
        self.read_owed = false;
        let browser = cx.entity();
        let repo = self.repository.clone();
        window.close_dialog(cx);
        self.host.clear_stash_browser(cx);
        self.host
            .create_branch_from_stash(browser, repo, stash, acted, window, cx);
    }

    fn render_stash_row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(stash) = self.page.as_ref().and_then(|page| page.entries.get(index)) else {
            return div().into_any_element();
        };
        let p = palette(cx);
        let selected = self.selected == Some(index);
        native_accessibility::clips_children(
            div()
                .id(stash_row_id(stash))
                .debug_selector(move || format!("saved-stash-row-{index}"))
                .role(Role::ListBoxOption)
                .aria_selected(selected)
                .when(selected, |row| row.aria_active_descendant())
                .aria_label(stash_row_name(&self.host, stash))
                .h(appearance::ui_size(58.))
                .w_full()
                .px_3()
                .py_2()
                .flex()
                .flex_col()
                .gap_1()
                .overflow_hidden()
                .bg(rgb(if selected { p.selected } else { p.panel }))
                .hover(|style| style.bg(rgb(p.row_hover(selected))))
                .cursor_pointer()
                .child({
                    use gpui_kit::base::ElementExt as _;
                    let size = appearance::ui_text(12.);
                    let line = MessageLine::Row(index);
                    div()
                        .id(("saved-stash-message", index))
                        .debug_selector(move || format!("saved-stash-message-{index}"))
                        .truncate()
                        .text_size(size)
                        .font_weight(FontWeight::MEDIUM)
                        .on_prepaint(measure_message(
                            &self.messages_laid_out,
                            line,
                            stash.name.clone(),
                            size,
                        ))
                        .tooltip(message_tooltip(&self.messages_laid_out, line))
                        .child(stash.name.clone())
                })
                .child({
                    let line = format!(
                        "{} · {} · {}",
                        stash.selector,
                        short_oid(&stash.oid),
                        self.host.short_date(stash.timestamp)
                    );
                    let drawn = line.clone();
                    div()
                        .debug_selector(move || format!("saved-stash-line-{index}: {drawn}"))
                        .truncate()
                        .text_size(appearance::ui_text(10.))
                        .text_color(rgb(p.muted))
                        .child(line)
                })
                .on_click(
                    cx.listener(move |this, _, window, cx| this.select_stash(index, window, cx)),
                ),
        )
        .app_context_menu({
            let browser = cx.entity().downgrade();
            let row_stash = stash.clone();
            let (refused, _) = self.refusal(cx);
            move |menu: PopupMenu, _, _| {
                let b_pop = browser.clone();
                let b_branch = browser.clone();
                let s_pop = row_stash.clone();
                let s_branch = row_stash.clone();
                menu.item(PopupMenuItem::new("Pop stash…").disabled(refused).on_click(
                    move |_, window, cx| {
                        let stash = s_pop.clone();
                        let _ = b_pop.update(cx, |this, cx| {
                            this.pop_stash_entry(stash, window, cx);
                        });
                    },
                ))
                .item(
                    PopupMenuItem::new("Create branch from stash…")
                        .disabled(refused)
                        .on_click(move |_, window, cx| {
                            let stash = s_branch.clone();
                            let _ = b_branch.update(cx, |this, cx| {
                                this.create_branch_from_stash_entry(stash, window, cx);
                            });
                        }),
                )
            }
        })
        .into_any_element()
    }

    fn render_file_row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(file) = self.files().get(index) else {
            return div().into_any_element();
        };
        let p = palette(cx);
        let selected = self.selected_file == Some(index);
        div()
            .id(("stash-file", index))
            .debug_selector(move || format!("stash-file-{index}"))
            .role(Role::ListBoxOption)
            .aria_selected(selected)
            .when(selected, |row| row.aria_active_descendant())
            .aria_label(format!("{} · {}", self.area.label(), file.path().display()))
            .h(appearance::ui_size(28.))
            .w_full()
            .px_2()
            .flex()
            .items_center()
            .gap_2()
            .overflow_hidden()
            .bg(rgb(if selected { p.selected } else { p.canvas }))
            .hover(|style| style.bg(rgb(p.row_hover(selected))))
            .cursor_pointer()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(appearance::ui_text(11.))
                    .child(file.path().display().to_string()),
            )
            .child(
                div()
                    .text_size(appearance::ui_text(10.))
                    .text_color(rgb(p.muted))
                    .child(format!("{:?}", file.status)),
            )
            .on_click(cx.listener(move |this, _, window, cx| this.select_file(index, window, cx)))
            .into_any_element()
    }

    fn render_images(
        &self,
        sides: [&ImageSide; 2],
        width: Pixels,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let opener = self.opener(cx);
        let file = self.selected_file.and_then(|index| self.files().get(index));
        let names = ["Before", "After"];
        let captions = [0, 1].map(|index| {
            if sides[index].animation.is_some() {
                format!("{} · first frame", names[index])
            } else {
                names[index].to_owned()
            }
        });
        let targets = [0, 1].map(|index| {
            let side = sides[index];
            let (Some(bytes), Some(offer)) = (&side.captured, side.system_preview) else {
                return None;
            };
            let path = file
                .and_then(|file| {
                    if index == 0 {
                        file.old_path.as_deref()
                    } else {
                        file.new_path.as_deref()
                    }
                })
                .unwrap_or(Path::new("image.bin"));
            let target = opener.target(
                ("image-system-preview", index),
                names[index],
                bytes,
                path,
                "image",
                offer,
            );
            Some((target, offer))
        });
        let rem = window.rem_size();
        let text = appearance::ui_text(11.);
        let inner = ((width - rem * 0.5) / 2. - rem).max(Pixels::ZERO);
        let open = image_compare::open_place(
            targets.iter().any(Option::is_some),
            (0..2).map(|index| {
                inner - rem * 0.5 - line_widths(&[(captions[index].as_str(), text)], window)
            }),
            window,
        );
        let square = appearance::ui_size(28.);
        let inline = open.is_none_or(|open| open.inline);
        let offered = open.is_some();
        let answers = targets
            .each_ref()
            .map(|target| target.as_ref().and_then(|(target, _)| target.answered(cx)));
        let lines = answers
            .iter()
            .flatten()
            .map(|answer| {
                image_compare::wrapped_lines(answer.brief(), text, inner, window).clamp(1, 2)
            })
            .max();
        let line = image_compare::text_line(text, window);
        let mut controls = targets.map(|target| {
            target.map(|(target, offer)| {
                target.control(
                    offer.form(open.map_or(Pixels::ZERO, |open| open.room), window),
                    cx,
                )
            })
        });
        let mut answers = answers;
        div()
            .size_full()
            .flex()
            .gap_2()
            .children((0..2).map(|index| {
                let side = sides[index];
                let control = controls[index].take();
                let answer = answers[index].take();
                let (inline_control, beneath) = if inline {
                    (control, None)
                } else {
                    (None, Some(control))
                };
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .when(offered && inline, |caption| caption.min_h(square))
                            .child(
                                div()
                                    .debug_selector(move || format!("stash-image-name-{index}"))
                                    .min_w_0()
                                    .truncate()
                                    .text_size(text)
                                    .text_color(rgb(p.muted))
                                    .child(captions[index].clone()),
                            )
                            .children(inline_control),
                    )
                    .children(beneath.map(|control| {
                        div()
                            .flex()
                            .items_center()
                            .h(square)
                            .flex_shrink_0()
                            .children(control)
                    }))
                    .children(lines.map(|lines| {
                        div()
                            .h(line * lines as f32)
                            .flex_shrink_0()
                            .min_w_0()
                            .children(answer.map(|answer| answer.short_line(Some(lines), cx)))
                    }))
                    .child(
                        div()
                            .debug_selector(move || format!("stash-image-{index}"))
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .when_some(side.render.clone(), |element, image| {
                                element.child(gif_playback::static_image(image))
                            })
                            .when(side.render.is_none(), |element| {
                                element.child(
                                    div()
                                        .text_size(text)
                                        .text_color(rgb(p.muted))
                                        .child(side.message.clone().unwrap_or("Absent".into())),
                                )
                            }),
                    )
            }))
            .into_any_element()
    }

    fn render_content(&self, width: Pixels, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        if let Some(error) = &self.preview_error {
            return div()
                .p_3()
                .text_size(appearance::ui_text(12.))
                .text_color(rgb(p.warning))
                .child(error.clone())
                .into_any_element();
        }
        if self.preview_task.is_some() {
            return native_accessibility::text("stash-file-reading", "Reading saved file…")
                .p_4()
                .text_size(appearance::ui_text(12.))
                .text_color(rgb(p.muted))
                .into_any_element();
        }
        let selected_file = self.selected_file.and_then(|index| self.files().get(index));
        let missing_lfs = self
            .content
            .as_deref()
            .zip(selected_file)
            .is_some_and(|(content, file)| !preview_targets(content, file).is_empty());
        let failure = match self.content.as_deref() {
            Some(ReviewContent::Text { lfs_failed, .. }) if self.text_mode != 3 => {
                lfs_download::side_failures_line(*lfs_failed, ["Before", "After"]).or_else(|| {
                    missing_lfs.then(|| {
                        "Git LFS object is unavailable in the local store; its pointer is shown."
                            .to_owned()
                    })
                })
            }
            Some(ReviewContent::Text {
                diagrams,
                lfs_failed,
                ..
            }) if diagrams.is_none() => {
                lfs_download::side_failures_line(*lfs_failed, ["Before", "After"])
            }
            _ => None,
        };
        let body = match self.content.as_deref() {
            Some(ReviewContent::Text {
                diagrams,
                old,
                new,
                lfs_missing,
                ..
            }) if self.text_mode == 3 => {
                let empty_diagrams = || {
                    let message = selected_file
                        .and_then(|file| {
                            let (path, mode, text, missing) = if file.new_path.is_some() {
                                (
                                    file.new_path.as_deref(),
                                    file.new_mode.as_str(),
                                    new.as_str(),
                                    lfs_missing[1],
                                )
                            } else {
                                (
                                    file.old_path.as_deref(),
                                    file.old_mode.as_str(),
                                    old.as_str(),
                                    lfs_missing[0],
                                )
                            };
                            let mermaid = path
                                .and_then(|p| p.extension())
                                .and_then(|ext| ext.to_str())
                                .is_some_and(|ext| {
                                    ext.eq_ignore_ascii_case("mmd")
                                        || ext.eq_ignore_ascii_case("mermaid")
                                });
                            if !mermaid {
                                return None;
                            }
                            match rich_preview::Literal::of(mode, text) {
                                Some(rich_preview::Literal::Link) => {
                                    Some("Stored as a symbolic link; inspect it in Source.")
                                }
                                Some(rich_preview::Literal::LfsPointer) if missing => Some(
                                    "Git LFS object is unavailable locally; fetch it or inspect the pointer in Source.",
                                ),
                                Some(rich_preview::Literal::LfsPointer) => Some(
                                    "Git LFS object is not readable as diagram text; use Source.",
                                ),
                                None => None,
                            }
                        })
                        .unwrap_or("No Mermaid diagrams on this file; use Source.");
                    div().child(message).into_any_element()
                };
                diagrams.as_ref().map_or_else(empty_diagrams, |preview| {
                    rich_preview::render_comparison(
                        preview,
                        false,
                        self.opener(cx),
                        width,
                        window,
                        cx,
                    )
                })
            }
            Some(ReviewContent::Rich(preview)) => {
                rich_preview::render_comparison(preview, false, self.opener(cx), width, window, cx)
            }
            Some(ReviewContent::Text { .. }) if self.text_mode == 0 => {
                self.patch_view.as_ref().map_or_else(
                    || div().into_any_element(),
                    |view| view.clone().into_any_element(),
                )
            }
            Some(ReviewContent::Text { .. }) => self.editors[self.text_mode].as_ref().map_or_else(
                || div().into_any_element(),
                |editor| {
                    editor_find::Editor::new(editor)
                        .readonly(true)
                        .size_full()
                        .aria_label("Saved stash file text")
                        .into_any_element()
                },
            ),
            Some(ReviewContent::Images { old, new }) => {
                self.render_images([old, new], width, window, cx)
            }
            Some(ReviewContent::Notice(message)) => div()
                .p_4()
                .text_size(appearance::ui_text(12.))
                .text_color(rgb(p.muted))
                .child(message.clone())
                .into_any_element(),
            _ => native_accessibility::text(
                "stash-file-prompt",
                "Select a saved file to inspect its exact comparison.",
            )
            .p_4()
            .text_size(appearance::ui_text(12.))
            .text_color(rgb(p.muted))
            .into_any_element(),
        };
        let ring = self.host.focus_ring(cx);
        lfs_download::above_comparison(
            &self.lfs_failure_line,
            lfs_download::comparison_key(
                self.selected_file.and_then(|index| self.files().get(index)),
            ),
            failure,
            body,
            ring.as_ref(),
            window,
            cx,
        )
    }
}

fn reveal_note(
    browser: &StashBrowser,
    due: Option<NoteReveal>,
    pressed: FocusHandle,
    margin: Pixels,
    line: Pixels,
) -> impl Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) + 'static {
    let due = Cell::new(due);
    let next = Rc::clone(&browser.reveal_note);
    let lines = Rc::clone(&browser.note_lines);
    let restore = Rc::clone(&browser.restore_at);
    let detail = browser.detail.clone();
    move |bounds, window, cx| {
        let [_, note] = bounds[..] else {
            return;
        };
        let Some(control) = restore.get() else {
            return;
        };
        let scroll = detail.scroll();
        let viewport = scroll.bounds();
        let top = control.top() - margin;
        let room = viewport.size.height - (note.top() - top) - margin;
        let fit = (f32::from(room) / f32::from(line.max(px(1.))))
            .floor()
            .clamp(1., 2.) as usize;
        if lines.replace(fit) != fit {
            if let Some(cause) = due.take() {
                NoteReveal::due_in(&next, cause);
            }
            window.defer(cx, |window, _| window.refresh());
            return;
        }
        let Some(cause) = due.take() else {
            return;
        };
        let kept = match &cause {
            NoteReveal::Pressed(held) => held
                .as_ref()
                .and_then(WeakFocusHandle::upgrade)
                .is_some_and(|held| held.is_focused(window)),
            NoteReveal::PauseEnded => false,
        };
        if !kept && !pressed.is_focused(window) && detail.holds_focus(window, cx) {
            return;
        }
        let bottom = note.bottom() + margin;
        let delta = if bottom - top > viewport.size.height || top < viewport.top() {
            viewport.top() - top
        } else if bottom > viewport.bottom() {
            viewport.bottom() - bottom
        } else {
            return;
        };
        let offset = scroll.offset();
        let target = point(
            offset.x,
            (offset.y + delta).clamp(-scroll.max_offset().y, px(0.)),
        );
        if target != offset {
            let scroll = scroll.clone();
            window.defer(cx, move |window, _| {
                scroll.set_offset(target);
                window.refresh();
            });
        }
    }
}

impl Render for StashBrowser {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let browser = cx.entity().downgrade();
        let narrow = window.viewport_size().width < px(800.);
        let height = (f32::from(window.viewport_size().height) - 230.).clamp(300., 620.);
        let busy = self.reading().is_some();
        let stashes = self.page.as_ref().map_or(0, |page| page.entries.len());
        let list = uniform_list(
            "saved-stashes",
            stashes,
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|index| this.render_stash_row(index, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .size_full()
        .track_scroll(&self.stash_scroll);
        let files = uniform_list(
            "stash-files",
            self.files().len(),
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|index| this.render_file_row(index, cx))
                    .collect::<Vec<_>>()
            }),
        );
        let file_cue = ScrollCue::new(&self.file_scroll.0.borrow().base_handle, Pixels::ZERO);
        let gutter = ScrollCue::gutter();
        let files = file_cue
            .list(
                div()
                    .on_children_prepainted(file_cue.observe(|_, _, _| {}))
                    .id("stash-file-rows")
                    .debug_selector(|| "stash-file-rows".into())
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        files
                            .flex_1()
                            .min_h_0()
                            .mr(-gutter)
                            .pr(gutter)
                            .track_scroll(&self.file_scroll),
                    ),
                "stash-files-scrollbar",
            )
            .flex_1()
            .min_h_0();
        let heading = match &self.page {
            Some(page) if page.entries.is_empty() => "Saved work".to_owned(),
            Some(page) if self.offset == 0 && page.next_offset.is_none() => {
                format!("Saved work · {stashes}")
            }
            Some(_) if stashes == 1 => format!("Saved work · stash {}", self.offset + 1),
            Some(_) => format!("Saved work · {}–{}", self.offset + 1, self.offset + stashes),
            None => "Saved work".to_owned(),
        };
        let list_focus = self
            .stash_focus
            .clone()
            .tab_stop(self.page.is_none() || stashes > 0);
        let ring = self.host.focus_ring(cx);
        let list_ring = ring
            .as_ref()
            .and_then(|ring| ring.edge(&self.stash_focus, rgb(p.accent)));
        let files_ringed = ring
            .as_ref()
            .is_some_and(|ring| ring.shows(&self.file_focus));
        let row_height = appearance::ui_size(58.);
        let stash_scroll = self.stash_scroll.clone();
        let rows = in_frame(move |bounds, _, _| {
            let cued = row_height * stashes as f32 > bounds.size.height + px(0.5);
            div()
                .size_full()
                .relative()
                .when(cued, |rows| rows.pr(Scrollbar::width()))
                .child(list)
                .when(cued, |rows| {
                    rows.child(
                        div()
                            .debug_selector(|| "saved-stashes-scrollbar".into())
                            .absolute()
                            .inset_0()
                            .child(
                                Scrollbar::vertical(&stash_scroll)
                                    .id("saved-stashes-scrollbar")
                                    .mode(ScrollbarMode::Always),
                            ),
                    )
                })
                .into_any_element()
        })
        .named("saved-stashes");
        let snapshot = self.snapshot.clone();
        let detail = self.error.is_some()
            || !self
                .page
                .as_ref()
                .is_some_and(|page| page.entries.is_empty());
        let room = appearance::button_ring_room(cx);
        self.detail.reveal(window, cx);
        let cue = ScrollCue::revealing(&self.detail, room);
        let areas: Vec<_> = (0..3_usize)
            .map(|area| self.detail.focus(("stash-area", area), cx))
            .collect();
        let modes: Vec<_> = ["Diff", "Before", "After", "Diagrams"]
            .into_iter()
            .enumerate()
            .filter(|(mode, _)| {
                *mode != 3
                    || matches!(
                        self.content.as_deref(),
                        Some(ReviewContent::Text {
                            diagrams: Some(_),
                            ..
                        })
                    )
            })
            .map(|(mode, label)| {
                (
                    mode,
                    label,
                    self.detail.focus(("stash-text-mode", mode), cx),
                )
            })
            .collect();
        let mode_focus: Vec<_> = modes
            .iter()
            .map(|(_, _, focus)| Some(focus.clone()))
            .collect();
        let text_focus: Vec<_> = self
            .editors
            .iter()
            .flatten()
            .map(|editor| editor.read(cx).focus_handle(cx))
            .chain(
                self.patch_view
                    .as_ref()
                    .map(|view| view.read(cx).focus_handle(cx)),
            )
            .collect();
        let restore_index = self.detail.focus("stash-restore-index", cx);
        let drop = self.detail.focus("drop-saved-stash", cx);
        let restore = self.detail.focus("restore-saved-stash", cx);
        let pinned = !narrow;
        let (refused, dimmed) = self.refusal(cx);
        let note_line = image_compare::text_line(appearance::ui_text(10.), window);
        let due = self.reveal_note.take();
        if self.snapshot.is_some() {
            self.restore_alert = None;
        }
        if self.error.is_some() {
            self.read_alert = None;
        }
        let actions = self.snapshot.is_some().then(|| {
            let row = div()
                .debug_selector(|| "stash-actions".into())
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .pt_1()
                .when(!pinned, |row| {
                    let report = self.detail.controls(
                        vec![
                            Some(restore_index.clone()),
                            None,
                            Some(drop.clone()),
                            Some(restore.clone()),
                        ],
                        room,
                    );
                    let restore_at = Rc::clone(&self.restore_at);
                    row.on_children_prepainted(move |bounds, window, cx| {
                        restore_at.set(bounds.get(3).copied());
                        report(bounds, window, cx);
                    })
                })
                .child(
                    Checkbox::new("stash-restore-index")
                        .track_focus(&restore_index)
                        .label("Restore staged state")
                        .checked(self.restore_index)
                        .on_click(cx.listener(|this, checked, _, cx| {
                            this.restore_index = *checked;
                            this.cancel_restore(cx);
                            cx.notify();
                        })),
                )
                .child(div().flex_1())
                .child(
                    button("drop-saved-stash", "Drop…", "", false)
                        .children(appearance::text_probe(|| "drop-saved-stash/text".into()))
                        .track_focus(&drop)
                        .debug_selector(|| "drop-saved-stash".into())
                        .map(|drop| refusing(drop, || "drop-saved-stash".into(), refused, dimmed))
                        .on_click(cx.listener(|this, _, window, cx| this.drop_stash(window, cx))),
                )
                .child(
                    self.review_restore(&restore, cx)
                        .on_click(cx.listener(|this, _, window, cx| this.restore(window, cx))),
                );
            div()
                .flex()
                .flex_col()
                .gap_2()
                .flex_shrink_0()
                .when(pinned, |actions| actions.pb(room))
                .when(!pinned, |actions| {
                    actions.on_children_prepainted(reveal_note(
                        self,
                        due,
                        restore.clone(),
                        room,
                        note_line,
                    ))
                })
                .child(row)
                .child(self.restore_note(
                    if pinned { 2 } else { self.note_lines.get() },
                    !pinned,
                    room,
                    cx,
                ))
        });
        let (footer, inline) = if pinned {
            (actions, None)
        } else {
            (None, actions)
        };
        let file_chosen = self.selected_file.is_some();
        let stacked = narrow && detail;
        let floor = (!pinned && self.snapshot.is_some())
            .then(|| Self::stacked_floor(room, note_line, window));
        div()
            .debug_selector(|| "stash-browser".into())
            .h(px(height))
            .min_h_0()
            .flex()
            .when(!stacked, |element| element.gap_3())
            .when(narrow, |element| element.flex_col())
            .child(
                div()
                    .debug_selector(|| "stash-list-panel".into())
                    .w(px(255.))
                    .min_w_0()
                    .flex_shrink_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .border_1()
                    .border_color(rgb(p.border))
                    .rounded(px(7.))
                    .overflow_hidden()
                    .when(stacked, |element| {
                        element
                            .w_full()
                            .h(appearance::ui_size(140.))
                            .flex_shrink(STACKED_SPARE_SHRINK)
                            .min_h(Self::stacked_list_minimum())
                    })
                    .when(!detail, |element| element.w_full().flex_1())
                    .child(
                        div()
                            .h(appearance::ui_size(38.))
                            .flex()
                            .items_center()
                            .px_2()
                            .gap_1()
                            .border_b_1()
                            .border_color(rgb(p.border))
                            .child(
                                native_accessibility::text("stash-list-heading", heading)
                                    .flex_1()
                                    .text_size(appearance::ui_text(11.))
                                    .font_weight(FontWeight::SEMIBOLD),
                            )
                            .child(
                                button("refresh-stashes", "", "refresh", false)
                                    .track_focus(&self.refresh_focus)
                                    .debug_selector(|| "refresh-stashes".into())
                                    .accessibility_label(self.refresh_name())
                                    .disabled(busy)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.refresh_saved_stashes(window, cx)
                                    })),
                            ),
                    )
                    .child(native_accessibility::clips_children(
                        div()
                            .id("stash-list-focus")
                            .debug_selector(|| "stash-list".into())
                            .role(Role::ListBox)
                            .aria_label("Saved stashes")
                            .track_focus(&list_focus)
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                                let mods = event.keystroke.modifiers;
                                if !mods.control && !mods.platform && !mods.alt {
                                    if event.keystroke.key == "p"
                                        && !mods.shift
                                        && let Some(stash) = this
                                            .selected
                                            .and_then(|i| this.page.as_ref()?.entries.get(i))
                                            .cloned()
                                    {
                                        cx.stop_propagation();
                                        this.pop_stash_entry(stash, window, cx);
                                        return;
                                    }
                                    if event.keystroke.key == "b"
                                        && !mods.shift
                                        && let Some(stash) = this
                                            .selected
                                            .and_then(|i| this.page.as_ref()?.entries.get(i))
                                            .cloned()
                                    {
                                        cx.stop_propagation();
                                        this.create_branch_from_stash_entry(stash, window, cx);
                                        return;
                                    }
                                }
                                if let Some(index) = list_key_selection(
                                    event.keystroke.key.as_str(),
                                    this.selected,
                                    this.page.as_ref().map_or(0, |page| page.entries.len()),
                                ) {
                                    cx.stop_propagation();
                                    this.select_stash(index, window, cx);
                                    this.stash_scroll
                                        .scroll_to_item(index, ScrollStrategy::Center);
                                }
                            }))
                            .when(stashes > 0, |element| element.child(rows))
                            .when(
                                self.page
                                    .as_ref()
                                    .is_some_and(|page| page.entries.is_empty()),
                                |element| {
                                    element.child(
                                        div().px_3().py_2().child(
                                            EmptyState::new("stash-list-empty", NO_SAVED_STASHES)
                                                .block(cx),
                                        ),
                                    )
                                },
                            )
                            .children(list_ring),
                    ))
                    .child(
                        div()
                            .debug_selector(|| "stash-pager".into())
                            .h(appearance::ui_size(36.))
                            .flex()
                            .items_center()
                            .justify_between()
                            .px_2()
                            .border_t_1()
                            .border_color(rgb(p.border))
                            .child(
                                button("previous-stashes", "Previous", "", false)
                                    .disabled(busy || self.offset == 0)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.load_page(
                                            this.offset.saturating_sub(STASH_PAGE_SIZE),
                                            window,
                                            cx,
                                        )
                                    })),
                            )
                            .child(
                                button("next-stashes", "More", "", false)
                                    .disabled(
                                        busy || self
                                            .page
                                            .as_ref()
                                            .and_then(|page| page.next_offset)
                                            .is_none(),
                                    )
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        if let Some(offset) =
                                            this.page.as_ref().and_then(|page| page.next_offset)
                                        {
                                            this.load_page(offset, window, cx);
                                        }
                                    })),
                            ),
                    ),
            )
            .when(stacked, |element| {
                element.child(
                    div()
                        .debug_selector(|| "stash-stack-gap".into())
                        .flex_shrink(STACKED_SPARE_SHRINK)
                        .h(rems(0.75))
                        .min_h(rems(0.25)),
                )
            })
            .when(detail, |element| {
                element.child(
                    div()
                        .debug_selector(|| "stash-detail-column".into())
                        .track_focus(&self.inspection_focus)
                        .on_any_mouse_down(|_, window, _| window.prevent_default())
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .when_some(floor, |column, floor| column.flex_basis(floor))
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            cue.list(
                                div()
                                    .on_children_prepainted(cue.observe(self.detail.observe()))
                                    .id("stash-detail")
                                    .debug_selector(|| "stash-detail".into())
                                    .flex_1()
                                    .min_w_0()
                                    .min_h_0()
                                    .p(room)
                                    .mx(-room)
                                    .mt(-room)
                                    .overflow_y_scroll()
                                    .track_scroll(self.detail.scroll())
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .children(self.loading.map(|loading| {
                                        native_accessibility::text("stash-detail-loading", loading)
                                            .text_size(appearance::ui_text(12.))
                                            .text_color(rgb(p.muted))
                                    }))
                                    .children(self.error.as_ref().map(|error| form_error(error, cx)))
                                    .when_some(snapshot, |element, snapshot| {
                                        element
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .gap_1()
                                                    .child({
                                                        use gpui_kit::base::ElementExt as _;
                                                        let size = appearance::ui_text(14.);
                                                        div()
                                                            .min_w_0()
                                                            .text_size(size)
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .on_prepaint(measure_message(
                                                                &self.messages_laid_out,
                                                                MessageLine::Title,
                                                                snapshot.stash.name.clone(),
                                                                size,
                                                            ))
                                                            .child(
                                                                native_accessibility::text(
                                                                    "stash-detail-name",
                                                                    snapshot.stash.name.clone(),
                                                                )
                                                                .truncate()
                                                                .tooltip(message_tooltip(
                                                                    &self.messages_laid_out,
                                                                    MessageLine::Title,
                                                                )),
                                                            )
                                                    })
                                                    .child(
                                                        native_accessibility::text(
                                                            "stash-detail-identity",
                                                            format!(
                                                                "{} · {} · base {} · saved index {}",
                                                                snapshot.stash.selector,
                                                                short_oid(&snapshot.stash.oid),
                                                                short_oid(&snapshot.base_oid),
                                                                short_oid(&snapshot.index_oid)
                                                            ),
                                                        )
                                                        .text_size(appearance::ui_text(10.))
                                                        .text_color(rgb(p.muted)),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_wrap()
                                                    .items_center()
                                                    .gap_1()
                                                    .on_children_prepainted(
                                                        self.detail.controls(
                                                            areas.iter().cloned().map(Some).collect(),
                                                            room,
                                                        ),
                                                    )
                                                    .children(
                                                        [
                                                            StashArea::Staged,
                                                            StashArea::Unstaged,
                                                            StashArea::Untracked,
                                                        ]
                                                        .into_iter()
                                                        .zip(areas)
                                                        .map(|(area, focus)| {
                                                            button(
                                                                ("stash-area", area as usize),
                                                                format!(
                                                                    "{} ({})",
                                                                    area.label(),
                                                                    area.files(&snapshot).len()
                                                                ),
                                                                "",
                                                                self.area == area,
                                                            )
                                                            .toggled(self.area == area)
                                                            .track_focus(&focus)
                                                            .debug_selector(move || {
                                                                format!("stash-area-{}", area as usize)
                                                            })
                                                            .on_click(cx.listener(
                                                                move |this, _, _, cx| {
                                                                    this.choose_area(area, cx)
                                                                },
                                                            ))
                                                        }),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .flex_shrink_0()
                                                    .h(px(if narrow { 85. } else { 130. }))
                                                    .max_h(relative(1.))
                                                    .on_children_prepainted(
                                                        self.detail
                                                            .control(self.file_focus.clone(), room),
                                                    )
                                                    .child(native_accessibility::clips_children(
                                                        div()
                                                            .id("stash-files-focus")
                                                            .debug_selector(|| "stash-files".into())
                                                            .role(Role::ListBox)
                                                            .aria_label("Saved files")
                                                            .tab_stop(true)
                                                            .track_focus(&self.file_focus)
                                                            .flex_1()
                                                            .min_h_0()
                                                            .flex()
                                                            .flex_col()
                                                            .border_1()
                                                            .border_color(rgb(if files_ringed {
                                                                p.accent
                                                            } else {
                                                                p.border
                                                            }))
                                                            .rounded(px(5.))
                                                            .overflow_hidden()
                                                            .on_key_down(cx.listener(
                                                                |this,
                                                                 event: &KeyDownEvent,
                                                                 window,
                                                                 cx| {
                                                                    if let Some(index) =
                                                                        list_key_selection(
                                                                            event
                                                                                .keystroke
                                                                                .key
                                                                                .as_str(),
                                                                            this.selected_file,
                                                                            this.files().len(),
                                                                        )
                                                                    {
                                                                        cx.stop_propagation();
                                                                        this.select_file(
                                                                            index, window, cx,
                                                                        );
                                                                        this.file_scroll
                                                                            .scroll_to_item(
                                                                                index,
                                                                                ScrollStrategy::Center,
                                                                            );
                                                                    }
                                                                },
                                                            ))
                                                            .when(
                                                                !self.files().is_empty(),
                                                                |element| element.child(files),
                                                            )
                                                            .when(
                                                                self.files().is_empty(),
                                                                |element| {
                                                                    element.child(
                                                                        native_accessibility::text(
                                                                            "stash-files-empty",
                                                                            "No saved files in this group.",
                                                                        )
                                                                        .p_3()
                                                                        .text_size(
                                                                            appearance::ui_text(11.),
                                                                        )
                                                                        .text_color(rgb(p.muted)),
                                                                    )
                                                                },
                                                            ),
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_1()
                                                    .on_children_prepainted(
                                                        self.detail.controls(mode_focus, room),
                                                    )
                                                    .children(modes.into_iter().map(
                                                        |(mode, label, focus)| {
                                                            button(
                                                                ("stash-text-mode", mode),
                                                                label,
                                                                "",
                                                                self.text_mode == mode,
                                                            )
                                                            .toggled(self.text_mode == mode)
                                                            .track_focus(&focus)
                                                            .disabled(!matches!(
                                                                self.content.as_deref(),
                                                                Some(ReviewContent::Text { .. })
                                                            ))
                                                            .on_click(cx.listener(
                                                                move |this, _, window, cx| {
                                                                    this.text_mode = mode;
                                                                    this.ensure_editor(window, cx);
                                                                    cx.notify();
                                                                },
                                                            ))
                                                        },
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .debug_selector(|| "stash-comparison".into())
                                                    .when(file_chosen, |element| {
                                                        element.flex_1().min_h(
                                                            appearance::ui_size(
                                                                STASH_CONTENT_FLOOR,
                                                            ),
                                                        )
                                                    })
                                                    .when(!file_chosen, |element| {
                                                        element.flex_grow(1.).flex_shrink_0()
                                                    })
                                                    .border_1()
                                                    .border_color(rgb(p.border))
                                                    .rounded(px(5.))
                                                    .overflow_hidden()
                                                    .on_children_prepainted(
                                                        self.detail.group(text_focus, room),
                                                    )
                                                    .when(file_chosen, |element| {
                                                        element.flex().flex_col().child(
                                                            in_frame(move |bounds, window, cx| {
                                                                browser
                                                                    .update(cx, |this, cx| {
                                                                        this.render_content(
                                                                            bounds.size.width,
                                                                            window,
                                                                            cx,
                                                                        )
                                                                    })
                                                                    .unwrap_or_else(|_| {
                                                                        div().into_any_element()
                                                                    })
                                                            })
                                                            .named("stash-comparison"),
                                                        )
                                                    })
                                                    .when(!file_chosen, |element| {
                                                        element.child(self.render_content(
                                                            px(0.),
                                                            window,
                                                            cx,
                                                        ))
                                                    }),
                                            )
                                            .children(inline)
                                    })
                                    .when(
                                        self.snapshot.is_none()
                                            && self.loading.is_none()
                                            && self.error.is_none(),
                                        |element| {
                                            element.child(
                                                native_accessibility::text(
                                                    "stash-detail-placeholder",
                                                    "Choose a stash to inspect its files.",
                                                )
                                                .text_size(appearance::ui_text(12.))
                                                .text_color(rgb(p.muted)),
                                            )
                                        },
                                    ),
                                "stash-detail-scrollbar",
                            )
                            .flex_1()
                            .min_w_0()
                            .min_h_0(),
                        )
                        .children(footer),
                )
            })
    }
}
