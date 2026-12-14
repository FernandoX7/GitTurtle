//! Native tag browser, annotation inspector, and explicit captured actions.

use crate::host::{
    RecoveryHost, dialog_max_height, dialog_refusal, dialog_refusing, display_remote_url,
    short_oid, tab_leaves,
};
use gitturtle_core::{
    DeleteRemoteTagPlan, RemoteConfig, Tag, TagCommand, TagDetails, TagList, WriteCommand,
};
use gitturtle_theme::text_cut::floor_cluster;
use gitturtle_ui::{
    a11y::{self as native_accessibility, static_text},
    appearance::{self, palette},
    controls::{button, refusing},
    copy_feedback, counted,
    empty_state::EmptyState,
    focus_reveal::{FocusReveal, Trigger},
    scroll_cue::{ScrollCue, dialog_cancel, dialog_footer},
};
use gpui_kit::{
    component::{
        Disableable, WindowExt as _,
        button::{Button, ButtonVariants},
        dialog::{AlertDialog, Confirm, DialogFooter, DialogKind},
        input::{EditorState, Enter, Input, InputEvent, InputState, Textarea, TextareaState},
    },
    prelude::FluentBuilder,
    *,
};
use native_accessibility::text as a11y_text;
use std::{cell::Cell, collections::HashMap, path::PathBuf, rc::Rc, sync::Arc};

pub const PREPARING: &str = "Reading tags…";
/// The gap the kit's dialog leaves between its body and its footer, its
/// default 16 px padding. A dialog whose body keeps the focus ring's room
/// below its last control gives the room back by narrowing this gap.
pub const DIALOG_FOOTER_GAP: Pixels = px(16.);

/// Sets a dialog form's error line, `slot`, to `text`, and has the window's
/// alert say it once, at once, bounded (`bounded_accessible_text`), in the
/// frame that draws the line, while the line stands in place. Each form
/// sets its line only here, as an action fails or is refused, so the alert
/// is said again only for a new answer, never as frames draw the line again.
pub fn set_error_line(
    slot: &mut Option<String>,
    text: impl Into<String>,
    window: &mut Window,
    cx: &mut App,
) {
    alert_error_line(slot, text, window, cx);
}

/// [`set_error_line`], returning the alert, for a form whose line can stop
/// answering what it shows before a frame draws it: it keeps the alert to
/// take it back (`copy_feedback::withdraw`), as Stashes does.
pub fn alert_error_line(
    slot: &mut Option<String>,
    text: impl Into<String>,
    window: &mut Window,
    cx: &mut App,
) -> copy_feedback::Alerted {
    let text = text.into();
    let text = match gitturtle_core::strip_bidi_controls(&text) {
        std::borrow::Cow::Borrowed(_) => text,
        std::borrow::Cow::Owned(stripped) => stripped,
    };
    let alerted = copy_feedback::alert(
        window,
        cx,
        native_accessibility::bounded_accessible_text(text.as_str()),
    );
    *slot = Some(text);
    alerted
}

/// The most lines a dialog form's error line draws ([`error_line`]).
pub const ERROR_LINES: usize = 3;

/// The most lines, and bytes, a cut error line's tooltip shows of its
/// report ([`error_line`]): a tooltip has no height of its own to keep.
pub const ERROR_TOOLTIP_LINES: usize = 12;
pub const ERROR_TOOLTIP_BYTES: usize = 1024;

#[cfg(any(test, feature = "test-support"))]
static ALLOC_PROBE: std::sync::OnceLock<fn() -> u64> = std::sync::OnceLock::new();

#[cfg(any(test, feature = "test-support"))]
pub fn register_alloc_probe(probe: fn() -> u64) {
    let _ = ALLOC_PROBE.set(probe);
}

#[cfg(any(test, feature = "test-support"))]
fn alloc_count() -> u64 {
    ALLOC_PROBE.get().map_or(0, |probe| probe())
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Test-only: the error lines [`error_line`] has prepainted, and the
    /// allocations those prepaints made.
    pub static PREPAINT_ALLOCATIONS: Cell<(usize, u64)> = const { Cell::new((0, 0)) };
    /// Test-only: the reports [`report_cut`] has shaped, and the lines it
    /// has laid out for them.
    pub static REPORT_LINES_LAID: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
    /// Test-only: the error lines [`kept_line`] has found their key and
    /// text for, and the allocations it made doing so.
    pub static KEPT_LINE_TEXT: Cell<(usize, u64)> = const { Cell::new((0, 0)) };
    /// The tooltip Review tag was last built with, which no node carries.
    pub static REVIEW_TAG: Cell<Option<&'static str>> = const { Cell::new(None) };
}

/// A dialog form's error line, `id`, which is also its debug selector.
pub fn error_line(
    id: &'static str,
    text: &str,
    size: Option<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> native_accessibility::StaticText<Stateful<Div>> {
    let (key, whole) = kept_line(id, text);
    let size = size.unwrap_or_else(|| appearance::ui_text(13.));
    let laid_out = window
        .use_keyed_state(key, cx, |_, _| {
            Rc::new(std::cell::RefCell::new(None::<LaidOut>))
        })
        .read(cx)
        .clone();
    let recorded = laid_out.clone();
    let report = whole.clone();
    static_text(
        div()
            .on_children_prepainted(move |bounds, window, _| {
                #[cfg(any(test, feature = "test-support"))]
                let before = alloc_count();
                let mut laid = recorded.borrow_mut();
                match bounds.first().map(|line| line.size.width) {
                    None => *laid = None,
                    Some(width) => {
                        if !laid
                            .as_ref()
                            .is_some_and(|laid| laid.is(&report, width, size))
                        {
                            *laid = Some(LaidOut {
                                cut: report_cut(&report, size, width, window),
                                report: report.clone(),
                                width,
                                size,
                            });
                        }
                    }
                }
                #[cfg(any(test, feature = "test-support"))]
                PREPAINT_ALLOCATIONS.with(|counted| {
                    let (prepaints, allocations) = counted.get();
                    counted.set((prepaints + 1, allocations + alloc_count() - before));
                });
            })
            .id(id)
            .debug_selector(move || id.into())
            .text_size(size)
            .line_clamp(ERROR_LINES)
            .text_ellipsis()
            .tooltip(move |window, cx| {
                let cut = laid_out
                    .borrow()
                    .as_ref()
                    .filter(|laid| laid.cut)
                    .map(|laid| laid.report.clone());
                match cut {
                    Some(report) => {
                        gpui_kit::component::tooltip::Tooltip::new(error_tooltip(&report))
                            .build(window, cx)
                    }
                    None => cx.new(|_| gpui::EmptyView).into(),
                }
            })
            .child(whole.clone()),
        whole,
    )
}

struct KeptLine {
    key: ElementId,
    whole: SharedString,
}

thread_local! {
    static KEPT_LINES: std::cell::RefCell<HashMap<&'static str, KeptLine>> =
        std::cell::RefCell::new(HashMap::new());
}

fn kept_line(id: &'static str, text: &str) -> (ElementId, SharedString) {
    #[cfg(any(test, feature = "test-support"))]
    let before = alloc_count();
    let text = gitturtle_core::strip_bidi_controls(text);
    let kept = KEPT_LINES.with_borrow_mut(|lines| {
        let line = lines.entry(id).or_insert_with(|| KeptLine {
            key: SharedString::from(format!("{id}/laid-out")).into(),
            whole: SharedString::default(),
        });
        if !native_accessibility::carries_accessible_text(&line.whole, text.as_ref()) {
            line.whole = native_accessibility::bounded_accessible_text(text.as_ref());
        }
        (line.key.clone(), line.whole.clone())
    });
    #[cfg(any(test, feature = "test-support"))]
    KEPT_LINE_TEXT.with(|counted| {
        let (lines, allocations) = counted.get();
        counted.set((lines + 1, allocations + alloc_count() - before));
    });
    kept
}

/// Empties [`KEPT_LINES`], for a test that counts what an error line builds.
#[cfg(any(test, feature = "test-support"))]
pub fn forget_kept_lines() {
    KEPT_LINES.with_borrow_mut(HashMap::clear);
}

struct LaidOut {
    report: SharedString,
    width: Pixels,
    size: Pixels,
    cut: bool,
}

impl LaidOut {
    fn is(&self, report: &SharedString, width: Pixels, size: Pixels) -> bool {
        self.width == width
            && self.size == size
            && ((std::ptr::eq(self.report.as_ptr(), report.as_ptr())
                && self.report.len() == report.len())
                || self.report == *report)
    }
}

fn report_cut(report: &SharedString, size: Pixels, width: Pixels, window: &Window) -> bool {
    if report.split('\n').nth(ERROR_LINES).is_some() {
        return true;
    }
    let style = window.text_style();
    let Ok(lines) = window.text_system().shape_text(
        report.clone(),
        size,
        &[style.to_run(report.len())],
        Some(width),
        Some(ERROR_LINES + 1),
    ) else {
        return true;
    };
    let laid: usize = lines
        .iter()
        .map(|line| line.wrap_boundaries().len() + 1)
        .sum();
    #[cfg(any(test, feature = "test-support"))]
    REPORT_LINES_LAID.with(|counted| {
        let (measured, lines) = counted.get();
        counted.set((measured + 1, lines + laid));
    });
    laid > ERROR_LINES
}

/// The first lines of `report`, bounded for a tooltip.
pub fn error_tooltip(report: &str) -> SharedString {
    let report = gitturtle_core::strip_bidi_controls(report);
    let mut lines = report.lines();
    let mut shown = lines
        .by_ref()
        .take(ERROR_TOOLTIP_LINES)
        .collect::<Vec<_>>()
        .join("\n");
    let mut more = lines.next().is_some();
    if shown.len() > ERROR_TOOLTIP_BYTES {
        shown.truncate(floor_cluster(&shown, ERROR_TOOLTIP_BYTES));
        more = true;
    }
    if more {
        shown.push('…');
    }
    shown.into()
}

/// Why a dialog's action refused when its window's repository or page
/// is no longer the one shown.
pub const NOT_SHOWN_REASON: &str = "Return to this repository first";

/// Records whether the dialog's Confirm came from a key-down of Enter in a
/// field, rather than a held key's repeat or a footer button click.
#[derive(Default)]
pub struct FieldReturn(Rc<Cell<bool>>);

impl FieldReturn {
    pub fn note(&self, cx: &mut App) {
        self.0.set(true);
        let mark = Rc::clone(&self.0);
        cx.defer(move |_| mark.set(false));
    }

    pub fn take(&self) -> bool {
        self.0.replace(false)
    }
}

pub fn build_tags_dialog(
    dialog: AlertDialog,
    browser: Entity<TagBrowser>,
    window: &mut Window,
    cx: &mut App,
) -> AlertDialog {
    let room = appearance::button_ring_room(cx);
    dialog
        .title(
            native_accessibility::dialog_title("tags-dialog-title", "Tags")
                .ml(TEXT_INSET)
                .mb(-room),
        )
        .width(appearance::dialog_width(px(600.), window))
        .max_h(dialog_max_height(window))
        .gap(DIALOG_FOOTER_GAP - room)
        .child(browser)
        .footer(dialog_footer("Done", None))
}

#[expect(
    clippy::too_many_arguments,
    reason = "Tag inspector dialog renders static metadata alongside action callbacks"
)]
pub fn build_tag_details_dialog(
    dialog: AlertDialog,
    host: Rc<dyn RecoveryHost>,
    path: Option<PathBuf>,
    details: Arc<TagDetails>,
    remotes: Arc<Vec<RemoteConfig>>,
    annotation: Option<Entity<EditorState>>,
    list: FocusReveal,
    window: &mut Window,
    cx: &mut App,
) -> AlertDialog {
    list.reveal(window, cx);
    let p = palette(cx);
    let tag = &details.tag;
    let deletion = tag.clone();
    let delete_host = Rc::clone(&host);
    let delete_path = path.clone();
    let oid = tag.oid.clone();
    let tag_mark = copy_feedback::Mark::new("copy-tag-oid", &tag.oid);
    let tag_copy = tag_mark.clone();
    let room = appearance::button_ring_room(cx);
    let pushes: Vec<_> = (0..remotes.len())
        .map(|index| list.focus(("push-tag-remote", index), cx))
        .collect();
    let reveal = list.items(pushes.clone(), room);
    let cue = ScrollCue::revealing(&list, room);
    let content = div()
        .flex()
        .flex_col()
        .gap_3()
        .pb(room)
        .child(
            a11y_text(
                "tag-target-identity",
                format!(
                    "{} · {} {}",
                    if tag.annotated {
                        "Annotated tag"
                    } else {
                        "Lightweight tag"
                    },
                    tag.target_kind,
                    tag.target_oid
                ),
            )
            .text_size(appearance::ui_text(12.))
            .text_color(rgb(p.muted)),
        )
        .child(
            a11y_text("tag-object-identity", format!("Tag object: {}", tag.oid))
                .text_size(appearance::ui_text(11.)),
        )
        .when(!tag.tagger.is_empty(), |element| {
            element.child(
                a11y_text("tag-author", format!("Tagged by {}", tag.tagger))
                    .text_size(appearance::ui_text(12.)),
            )
        })
        .when_some(annotation.as_ref(), |element, annotation| {
            element.child(
                gitturtle_diff_ui::editor_find::Editor::new(annotation)
                    .readonly(true)
                    .h(px(160.))
                    .aria_label("Tag annotation and signature, if present"),
            )
        })
        .when_some(details.annotation_unavailable.as_ref(), |element, message| {
            element.child(
                a11y_text("tag-annotation-unavailable", message.clone())
                    .text_size(appearance::ui_text(12.))
                    .text_color(rgb(p.warning)),
            )
        })
        .child(
            div()
                .flex()
                .gap_2()
                .child(
                    copy_feedback::copy_hash_button(tag_mark, "Copy object ID", "", cx).on_click(
                        move |_, window, cx| {
                            copy_feedback::copy(
                                window,
                                cx,
                                Some(tag_copy.clone()),
                                "tag object ID",
                                oid.clone(),
                            )
                        },
                    ),
                )
                .child(dialog_refusing(
                    Rc::clone(&host),
                    path.clone(),
                    move |refused, dimmed| {
                        button("delete-local-tag", "Delete local tag…", "", false)
                            .debug_selector(|| "delete-local-tag".into())
                            .map(|delete| {
                                refusing(delete, || "delete-local-tag".into(), refused, dimmed)
                            })
                            .on_click(move |_, window, cx| {
                                if !delete_host.dialog_refusal(delete_path.as_deref(), cx).0 {
                                    window.close_dialog(cx);
                                    delete_host.confirm_git_write(
                                        format!("Delete local tag '{}'", deletion.name),
                                        format!(
                                            "Remove the local name '{}' pointing to {}. Its annotation and signature will no longer be reachable through this name.\n\nRemote tags, branches, the index and working files stay as they are. This action refuses if the tag has moved since you opened it.",
                                            deletion.name, deletion.oid
                                        ),
                                        "Delete local tag",
                                        WriteCommand::Tag(Arc::new(TagCommand::Delete(
                                            deletion.clone(),
                                        ))),
                                        None,
                                        window,
                                        cx,
                                    );
                                }
                            })
                            .into_any_element()
                    },
                )),
        )
        .child(
            a11y_text("tag-push-heading", "Push this tag")
                .text_size(appearance::ui_text(12.))
                .font_weight(FontWeight::MEDIUM),
        )
        .child(
            a11y_text(
                "tag-push-consequences",
                "Choose one remote, then review. No other tags or branches are pushed. Existing remote tags are never replaced.",
            )
            .text_size(appearance::ui_text(11.))
            .text_color(rgb(p.muted)),
        )
        .child(cue.list(
            div()
                .on_children_prepainted(cue.observe(reveal))
                .id("tag-remote-list")
                .debug_selector(|| "tag-remote-list".into())
                .max_h(px(160.) + room * 2.)
                .p(room)
                .m(-room)
                .overflow_y_scroll()
                .track_scroll(list.scroll())
                .flex()
                .flex_col()
                .gap_1()
                .children(
                    remotes
                        .iter()
                        .zip(pushes)
                        .enumerate()
                        .map(|(index, (remote, focus))| {
                            let remote = remote.clone();
                            let tag = tag.clone();
                            let push_host = Rc::clone(&host);
                            let push_path = path.clone();
                            dialog_refusing(
                                Rc::clone(&host),
                                path.clone(),
                                move |refused, dimmed| {
                                    button(
                                        ("push-tag-remote", index),
                                        format!("Push to {}…", remote.name),
                                        "",
                                        false,
                                    )
                                    .track_focus(&focus)
                                    .debug_selector(move || format!("push-tag-remote-{index}"))
                                    .w_full()
                                    .map(|push| {
                                        refusing(
                                            push,
                                            move || format!("push-tag-remote-{index}"),
                                            refused,
                                            dimmed,
                                        )
                                    })
                                    .on_click(move |_, window, cx| {
                                        if !push_host.dialog_refusal(push_path.as_deref(), cx).0 {
                                            window.close_dialog(cx);
                                            let urls = if remote.push_urls.is_empty() {
                                                &remote.urls
                                            } else {
                                                &remote.push_urls
                                            };
                                            let destinations = urls
                                                .iter()
                                                .map(|url| display_remote_url(url))
                                                .collect::<Vec<_>>()
                                                .join("\n");
                                            push_host.confirm_git_write(
                                                format!("Push tag '{}'", tag.name),
                                                format!(
                                                    "Send only '{}' ({}) to remote '{}':\n{}\n\nThis explicit network action creates the named remote tag. It does not push branches, additional tags, or overwrite an existing remote tag.",
                                                    tag.name, tag.oid, remote.name, destinations
                                                ),
                                                "Push named tag",
                                                WriteCommand::Tag(Arc::new(TagCommand::Push {
                                                    tag: tag.clone(),
                                                    remote: Arc::new(remote.clone()),
                                                })),
                                                None,
                                                window,
                                                cx,
                                            );
                                        }
                                    })
                                    .into_any_element()
                                },
                            )
                        }),
                )
                .when(remotes.is_empty(), |element| {
                    element.child(
                        a11y_text(
                            "tag-remotes-empty",
                            "No remotes configured. Add a remote from the branch menu to push a tag.",
                        )
                        .text_size(appearance::ui_text(12.))
                        .text_color(rgb(p.muted)),
                    )
                }),
            "tag-remote-scrollbar",
        ))
        .when(!remotes.is_empty(), |element| {
            element
                .child(
                    a11y_text("tag-delete-remote-heading", "Delete from remote")
                        .text_size(appearance::ui_text(12.))
                        .font_weight(FontWeight::MEDIUM),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_1p5()
                        .children(remotes.iter().enumerate().map(|(index, remote)| {
                            let del_remote = remote.clone();
                            let del_tag = tag.clone();
                            let del_host = Rc::clone(&host);
                            let del_path = path.clone();
                            dialog_refusing(Rc::clone(&host), path.clone(), move |refused, dimmed| {
                                button(
                                    ("delete-tag-remote", index),
                                    format!("Delete from {}…", del_remote.name),
                                    "",
                                    false,
                                )
                                .debug_selector(move || format!("delete-tag-remote-{index}"))
                                .map(|btn| {
                                    refusing(
                                        btn,
                                        move || format!("delete-tag-remote-{index}"),
                                        refused,
                                        dimmed,
                                    )
                                })
                                .on_click(move |_, window, cx| {
                                    if !del_host.dialog_refusal(del_path.as_deref(), cx).0 {
                                        window.close_dialog(cx);
                                        del_host.prepare_remote_tag_delete(
                                            del_tag.clone(),
                                            Arc::new(del_remote.clone()),
                                            window,
                                            cx,
                                        );
                                    }
                                })
                                .into_any_element()
                            })
                        })),
                )
        });
    dialog
        .title(native_accessibility::dialog_title(
            "tag-inspector-title",
            details.tag.name.clone(),
        ))
        .width(appearance::dialog_width(px(640.), window))
        .max_h(dialog_max_height(window))
        .gap(DIALOG_FOOTER_GAP - room)
        .child(content)
        .footer(dialog_footer("Done", None))
}

pub fn build_create_tag_dialog(
    dialog: AlertDialog,
    form: Entity<TagForm>,
    window: &mut Window,
) -> AlertDialog {
    let submit = form.clone();
    let cancel = form.clone();
    dialog
        .title(native_accessibility::dialog_title(
            "create-tag-dialog-title",
            "Create a local tag",
        ))
        .width(appearance::dialog_width(px(560.), window))
        .max_h(dialog_max_height(window))
        .child(form.clone())
        .footer(
            DialogFooter::new()
                .child({
                    let form = form.clone();
                    dialog_cancel("cancel", "Cancel")
                        .debug_selector(|| "cancel-create-tag".into())
                        .on_click(move |_, window, cx| {
                            form.update(cx, |form, cx| form.cancel(window, cx));
                            window.close_dialog(cx);
                        })
                })
                .child(ReviewTag { form }),
        )
        .on_ok(move |_, window, cx| {
            submit.update(cx, |this, cx| this.submit(window, cx));
            false
        })
        .on_cancel(move |_, window, cx| {
            cancel.update(cx, |form, cx| form.cancel(window, cx));
            true
        })
}

#[derive(Clone, Default)]
pub struct DeleteRemoteTagState {
    requested: Rc<Cell<bool>>,
    submitted: Rc<Cell<bool>>,
}

impl DeleteRemoteTagState {
    pub fn new() -> Self {
        Self::default()
    }
}

pub fn build_delete_remote_tag_dialog(
    dialog: AlertDialog,
    host: Rc<dyn RecoveryHost>,
    path: Option<PathBuf>,
    plan: Arc<DeleteRemoteTagPlan>,
    state: DeleteRemoteTagState,
    window: &mut Window,
    cx: &App,
) -> AlertDialog {
    let p = palette(cx);
    let requested = state.requested;
    let request_click = Rc::clone(&requested);
    let submitted = state.submitted;
    let display_url = display_remote_url(&plan.remote_url);
    let content = div()
        .flex()
        .flex_col()
        .gap_3()
        .text_size(appearance::ui_text(12.))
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
                    a11y_text(
                        "delete-remote-tag-target",
                        format!("{} on {}", plan.tag.name, plan.remote.name),
                    )
                    .font_weight(FontWeight::SEMIBOLD),
                )
                .child(
                    a11y_text(
                        "delete-remote-tag-url",
                        format!("Destination · {display_url}"),
                    )
                    .text_size(appearance::ui_text(11.))
                    .text_color(rgb(p.muted)),
                )
                .child(
                    a11y_text(
                        "delete-remote-tag-lease",
                        format!("Expected tag object · {}", plan.expected_remote_oid),
                    )
                    .text_size(appearance::ui_text(11.))
                    .text_color(rgb(p.muted)),
                ),
        )
        .child(
            a11y_text(
                "delete-remote-tag-note",
                "This explicit network action deletes only this tag on the remote if it still matches the reviewed object ID. The local tag, branches, and working files stay unchanged.",
            )
            .text_color(rgb(p.muted)),
        );
    let submit_host = Rc::clone(&host);
    let submit_path = path.clone();
    let submit_plan = Arc::clone(&plan);
    let request_key = Rc::clone(&request_click);
    dialog
        .kind(DialogKind::Alert)
        .title(native_accessibility::dialog_title(
            "delete-remote-tag-title",
            format!("Delete remote tag '{}'?", plan.tag.name),
        ))
        .width(appearance::dialog_width(px(580.), window))
        .max_h(dialog_max_height(window))
        .child(content)
        .footer(
            DialogFooter::new()
                .child(
                    dialog_cancel("cancel-delete-remote-tag", "Cancel")
                        .debug_selector(|| "cancel-delete-remote-tag".into())
                        .on_action(|_: &Confirm, window, cx| {
                            window
                                .dispatch_action(Box::new(gpui_kit::component::dialog::Cancel), cx);
                        })
                        .on_click(|_, window, cx| {
                            window
                                .dispatch_action(Box::new(gpui_kit::component::dialog::Cancel), cx);
                        }),
                )
                .child(dialog_refusing(host, path, move |refused, dimmed| {
                    let req_key = Rc::clone(&request_key);
                    let req_click = Rc::clone(&request_click);
                    button("confirm-delete-remote-tag", "Delete remote tag", "", false)
                        .danger()
                        .debug_selector(|| "confirm-delete-remote-tag".into())
                        .map(|btn| {
                            refusing(btn, || "confirm-delete-remote-tag".into(), refused, dimmed)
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
                                window.dispatch_action(Box::new(Confirm { secondary: false }), cx);
                            }
                        })
                        .into_any_element()
                })),
        )
        .on_ok(move |_, window, cx| {
            if !requested.replace(false) || submitted.get() {
                return false;
            }
            submitted.set(true);
            if submit_host.is_current_repository(submit_path.as_deref(), cx)
                && submit_host.operation_busy(cx).is_none()
            {
                submit_host.write_command(
                    WriteCommand::Tag(Arc::new(TagCommand::DeleteRemote {
                        plan: (*submit_plan).clone(),
                    })),
                    "Deleting remote tag…",
                    window,
                    cx,
                );
            }
            true
        })
}

pub struct TagBrowser {
    host: Rc<dyn RecoveryHost>,
    path: Option<PathBuf>,
    list: TagList,
    committed: bool,
    pub query: Entity<InputState>,
    pub rows: FocusReveal,
    field_return: FieldReturn,
    _subscription: Subscription,
}

impl TagBrowser {
    pub fn new(
        host: Rc<dyn RecoveryHost>,
        path: Option<PathBuf>,
        list: TagList,
        committed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let query = cx
            .new(|cx| InputState::new(window, cx).placeholder("Filter tags by name or object ID"));
        let subscription = cx.subscribe_in(&query, window, |_, _, _: &InputEvent, _, cx| {
            cx.notify();
        });
        Self {
            host,
            path,
            list,
            committed,
            query,
            rows: FocusReveal::new(Trigger::Keyboard),
            field_return: FieldReturn::default(),
            _subscription: subscription,
        }
    }

    fn confirm_in_field(&mut self, confirm: &Confirm, window: &mut Window, cx: &mut Context<Self>) {
        let filter = self.query.read(cx).focus_handle(cx);
        if !self.field_return.take() || confirm.secondary || !filter.is_focused(window) {
            cx.propagate();
            return;
        }
        let Some(tag) = self.matches(cx).first().map(|tag| (*tag).clone()) else {
            return;
        };
        if !self.activate(tag, window, cx) {
            self.refuse_choice(window, cx);
        }
    }

    fn refuse_choice(&self, window: &mut Window, cx: &mut Context<Self>) {
        let reason = if !self.host.is_current_repository(self.path.as_deref(), cx) {
            NOT_SHOWN_REASON
        } else {
            self.host.show_busy_look(cx);
            self.host.busy_reason(cx)
        };
        copy_feedback::alert(window, cx, reason);
    }

    fn matches(&self, cx: &App) -> Vec<&Tag> {
        let query = self.query.read(cx).value().trim().to_lowercase();
        self.list
            .tags
            .iter()
            .filter(|tag| {
                tag.name.to_lowercase().contains(&query)
                    || tag.oid.contains(&query)
                    || tag.target_oid.contains(&query)
            })
            .take(101)
            .collect()
    }

    fn activate(&self, tag: Tag, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let refused = self.host.dialog_refusal(self.path.as_deref(), cx).0;
        if !refused {
            window.close_dialog(cx);
            self.host.inspect_tag(tag, window, cx);
        }
        !refused
    }
}

pub fn tag_row_id(tag: &Tag) -> ElementId {
    use std::hash::{Hash, Hasher};
    let mut name = std::hash::DefaultHasher::new();
    tag.name.hash(&mut name);
    ElementId::NamedInteger("tag-row".into(), name.finish())
}

const NO_COMMIT_LINE: &str = "No commits to tag yet · Your first commit starts in Changes";
const NO_COMMIT_NAME: &str = "Create tag…, unavailable until the first commit";
const NO_COMMIT_REASON: &str = "A tag names a commit · Your first commit starts in Changes";

impl Render for TagBrowser {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.rows.reveal(window, cx);
        let p = palette(cx);
        let matches = self.matches(cx);
        let room = appearance::button_ring_room(cx);
        let rows: Vec<_> = matches
            .iter()
            .take(100)
            .map(|tag| self.rows.focus(tag_row_id(tag), cx))
            .collect();
        let reveal = self.rows.items(rows.clone(), room);
        let cue = ScrollCue::revealing(&self.rows, room);
        let (refused, dimmed) = dialog_refusal(&self.host, self.path.as_deref(), cx);
        let committed = self.committed;
        div()
            .flex()
            .flex_col()
            .gap_3()
            .py(room)
            .on_action(cx.listener(|this, _: &Enter, _, cx| {
                this.field_return.note(cx);
                cx.propagate();
            }))
            .on_action(cx.listener(Self::confirm_in_field))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .child(
                                Input::new(&self.query)
                                    .aria_label("Filter local tags")
                                    .cleanable(true),
                            )
                            .child(gitturtle_ui::placeholder_fit(
                                self.query.clone(),
                                &FILTER_FIT,
                                FILTER_PLACEHOLDERS,
                                FIELD_TEXT,
                            )),
                    )
                    .child(
                        button("create-tag", "Create tag…", "plus", false)
                            .debug_selector(|| "create-tag".into())
                            .when(!committed, |create| {
                                create
                                    .accessibility_label(NO_COMMIT_NAME)
                                    .tooltip(NO_COMMIT_REASON)
                            })
                            .map(|create| {
                                refusing(
                                    create,
                                    || "create-tag".into(),
                                    refused || !committed,
                                    dimmed || !committed,
                                )
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                if !this.host.dialog_refusal(this.path.as_deref(), cx).0 {
                                    window.close_dialog(cx);
                                    this.host.open_create_tag(window, cx);
                                }
                            })),
                    ),
            )
            .when(!self.list.tags.is_empty(), |element| {
                element.child(
                    a11y_text("tag-list-summary", summary(self.list.tags.len()))
                        .ml(TEXT_INSET)
                        .text_size(appearance::ui_text(11.))
                        .text_color(rgb(p.muted)),
                )
            })
            .child(cue.list(
                div()
                    .on_children_prepainted(cue.observe(reveal))
                    .id("tags-list")
                    .debug_selector(|| "tags-list".into())
                    .max_h(px(360.) + room * 2.)
                    .p(room)
                    .m(-room)
                    .overflow_y_scroll()
                    .track_scroll(self.rows.scroll())
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(matches.iter().zip(rows).enumerate().map(
                        |(index, (tag, focus))| {
                            let tag = (*tag).clone();
                            let label = format!(
                                "{} · {} · {}",
                                tag.name,
                                if tag.annotated {
                                    "Annotated"
                                } else {
                                    "Lightweight"
                                },
                                short_oid(&tag.target_oid)
                            );
                            Button::new(tag_row_id(&tag))
                                .track_focus(&focus)
                                .debug_selector(move || format!("tag-row-{index}"))
                                .ghost()
                                .w_full()
                                .h(appearance::ui_size(34.))
                                .pl(TEXT_INSET)
                                .child(row_text(format!("tag-row-text-{index}"), label.clone()))
                                .accessibility_label(label)
                                .map(|row| {
                                    refusing(
                                        row,
                                        move || format!("tag-row-{index}"),
                                        refused,
                                        dimmed,
                                    )
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.activate(tag.clone(), window, cx);
                                }))
                        },
                    ))
                    .when(matches.is_empty(), |element| {
                        element.child(
                            div().py_3().ml(TEXT_INSET).child(
                                EmptyState::new(
                                    "tag-list-empty",
                                    if !self.committed {
                                        NO_COMMIT_LINE
                                    } else if self.list.tags.is_empty() {
                                        "No local tags yet · Create tag… names a commit"
                                    } else {
                                        "No tags match this filter"
                                    },
                                )
                                .block(cx),
                            ),
                        )
                    }),
                "tags-scrollbar",
            ))
            .when(matches.len() > 100, |element| {
                element.child(
                    a11y_text(
                        "tag-list-match-limit",
                        "Showing 100 matches. Narrow the filter to find another tag.",
                    )
                    .ml(TEXT_INSET)
                    .text_size(appearance::ui_text(11.))
                    .text_color(rgb(p.muted)),
                )
            })
            .when(self.list.truncated, |element| {
                element.child(
                    a11y_text(
                        "tag-list-load-limit",
                        "Loaded the first 10,000 local tags by name. Additional tags are outside this bounded browser.",
                    )
                    .ml(TEXT_INSET)
                    .text_size(appearance::ui_text(11.))
                    .text_color(rgb(p.warning)),
                )
            })
    }
}

pub fn summary(count: usize) -> String {
    format!(
        "{} · Select to inspect, delete locally, or push one named tag.",
        counted(count, "local tag", "local tags")
    )
}

pub const TEXT_INSET: Pixels = appearance::FIELD_TEXT_INSET;

pub const FILTER_PLACEHOLDERS: &[&str] =
    &["Filter tags by name or object ID", "Filter tags…", "Filter"];

const FIELD_TEXT: f32 = 13. * 0.875;

thread_local! {
    static FILTER_FIT: gitturtle_ui::PlaceholderFit = const { std::cell::RefCell::new(None) };
}

pub fn row_text(selector: String, text: String) -> Div {
    div()
        .debug_selector(move || selector)
        .flex_1()
        .min_w_0()
        .whitespace_nowrap()
        .text_ellipsis()
        .line_height(relative(1.))
        .child(text)
}

pub struct TagForm {
    host: Rc<dyn RecoveryHost>,
    pub path: Option<PathBuf>,
    pub name: Entity<InputState>,
    pub target: Entity<InputState>,
    pub message: Entity<TextareaState>,
    pub annotated: bool,
    pub error: Option<String>,
    preparing: Option<u64>,
}

impl TagForm {
    pub fn new(
        host: Rc<dyn RecoveryHost>,
        path: Option<PathBuf>,
        target: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            host,
            path,
            name: cx.new(|cx| InputState::new(window, cx).placeholder("v1.0.0")),
            target: cx.new(|cx| InputState::new(window, cx).default_value(target)),
            message: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .placeholder("Describe this tag")
                    .rows(4)
            }),
            annotated: true,
            error: None,
            preparing: None,
        }
    }

    pub fn pending(&self, cx: &App) -> bool {
        self.preparing.is_some_and(|generation| {
            self.host.tag_read_generation(cx) == Some(generation)
                && self.host.operation_busy(cx) == Some(PREPARING)
        })
    }

    pub fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.preparing = None;
        self.host.cancel_tag_action(Some(window), cx);
    }

    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if dialog_refusal(&self.host, self.path.as_deref(), cx).0 {
            return;
        }
        let name = self.name.read(cx).value().trim().to_owned();
        let target = self.target.read(cx).value().trim().to_owned();
        let message = self
            .annotated
            .then(|| self.message.read(cx).value().to_string());
        let expected_path = self.path.clone();
        let started = if self
            .host
            .is_current_repository(expected_path.as_deref(), cx)
        {
            self.host.start_tag_read(cx)
        } else {
            None
        };
        let Some((generation, repo)) = started else {
            set_error_line(
                &mut self.error,
                "The repository changed or another operation is running. Reopen Create tag when it finishes.",
                window,
                cx,
            );
            cx.notify();
            return;
        };
        let Some(executor) = self.host.operations(cx) else {
            self.host.finish_tag_read(generation, window, cx);
            return;
        };
        let form = cx.entity().downgrade();
        let host = Rc::clone(&self.host);
        let response = executor.submit_read(move || repo.create_tag_plan(&name, &target, message));
        self.preparing = Some(generation);
        let task = cx.spawn_in(window, async move |_, cx| {
            let result = response.await.unwrap_or_else(|_| {
                Err(anyhow::anyhow!(
                    "Tag preparation was interrupted. Open Tags again."
                ))
            });
            let _ = cx.update(|window, cx| {
                if host.tag_read_generation(cx) != Some(generation) {
                    return;
                }
                host.finish_tag_read(generation, window, cx);
                let _ = form.update(cx, |form, cx| {
                    form.preparing = None;
                    cx.notify();
                });
                if !host.is_current_repository(expected_path.as_deref(), cx) {
                    return;
                }
                match result {
                    Ok(plan) => {
                        window.close_dialog(cx);
                        let explanation = format!(
                            "Create local tag '{}' at commit {}.\n\n{}{}\n\n{}\n\nNo remote is contacted. Your branches, index, and working files stay as they are.",
                            plan.name,
                            plan.target_oid,
                            if plan.annotation.is_some() {
                                "Annotated tag."
                            } else {
                                "Lightweight tag."
                            },
                            if plan.signing {
                                " Git's configured signing is enabled."
                            } else {
                                " Git's configured signing behavior is preserved."
                            },
                            plan.annotation
                                .as_deref()
                                .unwrap_or("This tag has no annotation."),
                        );
                        host.confirm_git_write(
                            "Create local tag".into(),
                            explanation,
                            "Create tag",
                            WriteCommand::Tag(Arc::new(TagCommand::Create(plan))),
                            None,
                            window,
                            cx,
                        );
                    }
                    Err(error) => {
                        let _ = form.update(cx, |form, cx| {
                            set_error_line(&mut form.error, format!("{error:#}"), window, cx);
                            cx.notify();
                        });
                    }
                }
            });
        });
        self.host.store_tag_read_task(generation, task, cx);
        cx.notify();
    }
}

impl Render for TagForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let pending = self.pending(cx);
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(a11y_text("tag-name-label", "Tag name").text_size(appearance::ui_text(12.)))
            .child(Input::new(&self.name).aria_label("Tag name"))
            .child(
                a11y_text(
                    "tag-target-label",
                    "Target commit (selected commit by default)",
                )
                .text_size(appearance::ui_text(12.)),
            )
            .child(Input::new(&self.target).aria_label("Target commit for tag"))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .children([(false, "Lightweight"), (true, "Annotated")].map(
                        |(annotated, label)| {
                            button(label, label, "", self.annotated == annotated)
                                .disabled(pending)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.annotated = annotated;
                                    this.error = None;
                                    cx.notify();
                                }))
                        },
                    )),
            )
            .when(self.annotated, |element| {
                element.child(tab_leaves(
                    Textarea::new(&self.message).aria_label("Tag annotation"),
                ))
            })
            .child(
                a11y_text(
                    "tag-signing-explanation",
                    "Signing follows Git configuration. Signing failures are reported without an unsigned fallback.",
                )
                .text_size(appearance::ui_text(11.))
                .text_color(rgb(p.muted)),
            )
            .when(pending, |element| {
                element.child(
                    a11y_text(
                        "tag-preparation-status",
                        "Preparing exact target and signing settings…",
                    )
                    .text_size(appearance::ui_text(12.)),
                )
            })
            .children(self.error.as_ref().map(|error| {
                error_line(
                    "tag-preparation-error",
                    error,
                    Some(appearance::ui_text(12.)),
                    window,
                    cx,
                )
                .text_color(rgb(p.warning))
            }))
    }
}

pub fn review_tag_busy_name(reason: &str) -> String {
    format!("Review tag, unavailable. {reason}")
}

#[derive(IntoElement)]
pub struct ReviewTag {
    pub form: Entity<TagForm>,
}

impl RenderOnce for ReviewTag {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        review_tag(self.form, cx)
    }
}

pub fn review_tag(form: Entity<TagForm>, cx: &App) -> gpui_kit::component::button::Button {
    let state = form.read(cx);
    let pending = state.pending(cx);
    let (refused, dimmed) = state.host.dialog_refusal(state.path.as_deref(), cx);
    let busy = state.host.operation_busy(cx).is_some() && !pending;
    let reason = busy.then(|| state.host.busy_reason(cx));
    let tooltip = reason.filter(|_| dimmed);
    #[cfg(any(test, feature = "test-support"))]
    REVIEW_TAG.with(|review| review.set(tooltip));
    let review = button("ok", "Review tag", "", false)
        .primary()
        .debug_selector(|| "review-tag".into())
        .when_some(reason, |review, reason| {
            review.accessibility_label(review_tag_busy_name(reason))
        })
        .when_some(tooltip, |review, reason| review.tooltip(reason));
    refusing(review, || "review-tag".into(), refused, dimmed)
        .on_click(move |_, window, cx| form.update(cx, |form, cx| form.submit(window, cx)))
}
