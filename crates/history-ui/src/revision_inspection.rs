//! Revision comparison and Quick Open tracked-file inspection views, modal
//! dialogs, and patch import/export dialogs.

pub use crate::host::QUICK_SOURCE_FOCUS_PATH;
use crate::host::{InspectionWorker, RevisionInspectionHost, node_path_probe, short_oid};
use gitturtle_core::{
    ComparisonMode, GitRepository, HistoryCancellation, PathScope, RevisionComparison, TrackedPath,
    TrackedPaths,
};
use gitturtle_preview_ui::image_compare::IMAGE_ROOT;
use gitturtle_ui::ClearSearch;
use gitturtle_ui::a11y::{self as native_accessibility, LiveRegion as _};
use gitturtle_ui::appearance::{self, palette};
use gitturtle_ui::controls::{LABEL_INSET, button, edge_button, edge_row, ghost_pull};
use gitturtle_ui::copy_feedback;
use gitturtle_ui::counted;
use gitturtle_ui::focus_reveal::{FocusReveal, Trigger};
use gitturtle_ui::focus_ring::FocusRing;
use gitturtle_ui::scroll_cue::{ScrollCue, dialog_cancel};
use gitturtle_ui::shortcuts::ENTER;
use gitturtle_ui::text_layout::{PhraseLine, status_bar_top};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::{Cancel as DialogCancel, DialogFooter};
use gpui_kit::component::input::{
    Escape as InputEscape, Input, InputEvent, InputState, Textarea, TextareaState,
};
use gpui_kit::component::{Disableable as _, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{self, prelude::*, *};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub const DIALOG_FOOTER_GAP: Pixels = px(16.);

fn dialog_max_height(window: &Window) -> Pixels {
    appearance::dialog_max_height(window, status_bar_top(window))
}

pub const WORKING_SCOPE: &str = "Current working file · raw local content";
pub const WORKING_SCOPE_ID: &str = "revision-scope";

/// How long Quick Open waits for typing to pause before it lists paths.
pub const QUICK_SEARCH_DELAY: std::time::Duration = std::time::Duration::from_millis(120);

pub fn claim_modal_result(closed: &AtomicBool, accepted: &AtomicBool) -> bool {
    !closed.load(Ordering::Acquire)
        && accepted
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
}

pub fn cancel_modal_read(
    closed: &AtomicBool,
    worker: &dyn InspectionWorker,
    return_focus: Option<&FocusHandle>,
    window: &mut Window,
    cx: &mut App,
) {
    if closed.swap(true, Ordering::AcqRel) {
        return;
    }
    worker.cancel();
    window.close_dialog(cx);
    window.refresh();
    if let Some(focus) = return_focus {
        focus.focus(window, cx);
    }
}

#[derive(Clone, PartialEq)]
pub struct ModeMenuNote {
    pub tab: Option<PathBuf>,
    pub file: PathBuf,
}

pub enum Target {
    Comparison(RevisionComparison),
    File {
        scope: PathScope,
        entry: TrackedPath,
    },
}

pub struct RevisionInspectorView<'a> {
    pub target: &'a Target,
    pub landed_mode: Option<&'a str>,
    pub targets_focus: &'a FocusHandle,
    pub quick_source: bool,
    pub quick_source_holds_pane: bool,
    pub source_focus: &'a FocusHandle,
    pub focus_ring: &'a FocusRing,
    pub files_element: Option<AnyElement>,
}

pub fn render_quick_source_pane(
    content: AnyElement,
    holds_pane: bool,
    image_holds: bool,
    held_on_image: bool,
    is_images: bool,
    reason: (SharedString, bool),
    source_focus: &FocusHandle,
) -> AnyElement {
    if !holds_pane {
        return content;
    }
    if image_holds {
        return content;
    }
    let (reason, said) = reason;
    let pane = div()
        .id(if held_on_image {
            IMAGE_ROOT
        } else {
            "quick-source-pane"
        })
        .debug_selector(|| "quick-source-pane".into())
        .size_full()
        .role(Role::Group)
        .aria_label(reason)
        .track_focus(&source_focus.clone().tab_stop(true))
        .children(node_path_probe(|| QUICK_SOURCE_FOCUS_PATH.into()))
        .child(native_accessibility::hidden_from_assistive_technology(
            div().size_full().child(content),
            said,
        ));
    if is_images {
        #[cfg(any(test, feature = "test-support"))]
        native_accessibility::written::built(&pane);
        pane.into_any_element()
    } else {
        native_accessibility::clips_children(pane).into_any_element()
    }
}

pub fn render_revision_inspector(
    view: RevisionInspectorView<'_>,
    host: Rc<dyn RevisionInspectionHost>,
    cx: &App,
) -> AnyElement {
    let p = palette(cx);
    let (title, details, scope_line) = match view.target {
        Target::Comparison(c) => (
            SharedString::new_static("Revision comparison"),
            format!(
                "Before: {}\n{}\n\nAfter: {}{}\n\n{}{}",
                c.before.expression,
                c.before.oid,
                c.after.expression,
                if c.after_working {
                    String::new()
                } else {
                    format!("\n{}", c.after.oid)
                },
                if c.after_working {
                    "Commit → current working tree"
                } else if c.mode == ComparisonMode::Endpoints {
                    "Endpoints · Before → After"
                } else {
                    "Changes since branching · merge base → After"
                },
                if !c.after_working && c.mode == ComparisonMode::SinceBranching {
                    format!("\nMerge base: {}", c.base_oid)
                } else {
                    String::new()
                }
            ),
            None,
        ),
        Target::File { scope, entry } => {
            let identities = format!(
                "Mode {}\n{}\n",
                view.landed_mode.unwrap_or(&entry.mode),
                entry.path.display(),
            );
            match scope {
                PathScope::Worktree => ("Tracked file".into(), identities, Some(WORKING_SCOPE)),
                PathScope::Revision(oid) => (
                    "Tracked file".into(),
                    format!("{identities}\nRevision {oid}"),
                    None,
                ),
            }
        }
    };
    let spoken: SharedString = match scope_line {
        Some(scope) => format!("{details}\n{scope}").into(),
        None => details.clone().into(),
    };
    let export_range = match view.target {
        Target::Comparison(c) if !c.after_working => {
            Some((c.base_oid.clone(), c.after.oid.clone()))
        }
        _ => None,
    };
    let choose_host = Rc::clone(&host);
    let export_host = Rc::clone(&host);

    div()
        .id("revision-inspector")
        .debug_selector(|| "revision-inspector".into())
        .size_full()
        .min_h_0()
        .flex()
        .flex_col()
        .bg(rgb(p.panel))
        .border_l_1()
        .border_color(rgb(p.border))
        .when(view.quick_source, |element| {
            element
                .relative()
                .role(Role::Group)
                .aria_label("Tracked source information")
        })
        .when(view.quick_source && !view.quick_source_holds_pane, |element| {
            element.track_focus(&view.source_focus.clone().tab_stop(false))
        })
        .child(native_accessibility::clips_children(
            div()
                .id("revision-metadata")
                .min_h_0()
                .overflow_y_scroll()
                .flex_shrink_0()
                .when(!view.quick_source, |element| element.max_h(px(260.)))
                .p_3()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    native_accessibility::text("revision-title", title)
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(
                    native_accessibility::static_text(
                        div()
                            .id("revision-identities")
                            .debug_selector(|| "revision-identities".into())
                            .child(details)
                            .children(
                                scope_line.map(|scope| PhraseLine::new(WORKING_SCOPE_ID, scope)),
                            ),
                        spoken,
                    )
                    .text_size(appearance::ui_text(11.)),
                )
                .child(
                    div()
                        .text_size(appearance::ui_text(11.))
                        .text_color(rgb(p.muted))
                        .child("Targets stay pinned while you inspect files. Refresh reviews current refs. No checkout or download."),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .child(
                            button("change-revisions", "Choose targets…", "", false)
                                .track_focus(view.targets_focus)
                                .on_click(move |_, window, cx| {
                                    choose_host.open_revision_comparison(window, cx);
                                }),
                        )
                        .when_some(export_range, |row, (base_oid, head_oid)| {
                            let host = Rc::clone(&export_host);
                            row.child(
                                button("export-range-patch", "Export .patch…", "", false)
                                    .on_click(move |_, window, cx| {
                                        host.open_export_range_patch(
                                            base_oid.clone(),
                                            head_oid.clone(),
                                            window,
                                            cx,
                                        );
                                    }),
                            )
                        }),
                ),
        ))
        .when_some(view.files_element, |element, files| element.child(files))
        .when(view.quick_source && !view.quick_source_holds_pane, |element| {
            element.children(
                view.focus_ring
                    .edge(view.source_focus, rgb(p.accent))
                    .map(|edge| edge.debug_selector(|| "quick-source-information-ring".into())),
            )
        })
        .into_any_element()
}

pub fn open_export_range_patch_dialog(
    repo: GitRepository,
    base_oid: String,
    head_oid: String,
    host: Rc<dyn RevisionInspectionHost>,
    window: &mut Window,
    cx: &mut App,
) {
    let return_focus = window.focused(cx);
    let cancel = HistoryCancellation::default();
    let base_label = short_oid(&base_oid);
    let head_label = short_oid(&head_oid);
    let state: Entity<(bool, Result<String, String>)> = cx.new(|_| (true, Ok(String::new())));
    let state_ref = state.downgrade();
    if let Some(response) = host.submit_patch_read(repo.clone(), base_oid, head_oid, cancel.clone())
    {
        window
            .spawn(cx, async move |cx| {
                let result = response.await;
                let _ = cx.update(|window, cx| {
                    let _ = state_ref.update(cx, |entry, cx| {
                        *entry = (false, result.map_err(|err| format!("{err:#}")));
                        cx.notify();
                    });
                    window.refresh();
                });
            })
            .detach();
    } else {
        state.update(cx, |entry, cx| {
            *entry = (false, Err("Patch export unavailable.".into()));
            cx.notify();
        });
    }
    let repo_root = Some(repo.path().to_path_buf());
    let save_status: Entity<Option<String>> = cx.new(|_| None);
    window.open_alert_dialog(cx, move |dialog, window, cx| {
        let colors = appearance::palette(cx);
        let accent_label = colors.small_label(colors.accent, &[colors.panel]);
        let removed_label = colors.small_label(colors.removed, &[colors.panel]);
        let (loading, result) = state.read(cx).clone();
        let note = save_status.read(cx).clone();
        let cancel_close = cancel.clone();
        let cancel_dismiss = cancel.clone();
        let close_focus = return_focus.clone();
        let dismiss_focus = return_focus.clone();
        let suggested_name = format!("{base_label}-{head_label}.patch");
        let body = if loading {
            div()
                .id("export-patch-loading")
                .role(Role::Status)
                .aria_label("Formatting patch range…")
                .aria_value("Formatting patch range…")
                .live_region(gpui::accesskit::Live::Polite, true)
                .text_size(appearance::ui_text(12.))
                .text_color(rgb(colors.muted))
                .child("Formatting patch range…")
                .into_any_element()
        } else {
            match &result {
                Ok(patch) => {
                    let preview: String = patch.chars().take(16_384).collect();
                    let truncated = patch.len() > preview.len();
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .text_size(appearance::ui_text(11.))
                                .text_color(rgb(colors.muted))
                                .child(format!(
                                    "{} formatted ({base_label}..{head_label}){}",
                                    counted(patch.len(), "byte", "bytes"),
                                    if truncated {
                                        " · preview truncated, copy/save keeps full patch"
                                    } else {
                                        ""
                                    }
                                )),
                        )
                        .child(native_accessibility::static_text(
                            div()
                                .id("export-patch-preview")
                                .max_h(px(300.))
                                .overflow_y_scroll()
                                .p_2()
                                .rounded(px(7.))
                                .border_1()
                                .border_color(rgb(colors.border))
                                .bg(rgb(colors.canvas))
                                .text_size(appearance::code_text())
                                .child(preview.clone()),
                            preview,
                        ))
                        .when_some(note, |el, msg| {
                            el.child(
                                div()
                                    .id("export-patch-save-status")
                                    .role(Role::Status)
                                    .aria_label(msg.clone())
                                    .aria_value(msg.clone())
                                    .polite()
                                    .text_size(appearance::ui_text(11.))
                                    .text_color(rgb(accent_label))
                                    .child(msg),
                            )
                        })
                        .into_any_element()
                }
                Err(error) => div()
                    .id("export-patch-error")
                    .alert(error.clone())
                    .text_size(appearance::ui_text(12.))
                    .text_color(rgb(removed_label))
                    .child(error.clone())
                    .into_any_element(),
            }
        };
        let patch_ok = (!loading)
            .then(|| result.ok())
            .flatten()
            .filter(|text| !text.is_empty());
        let mut footer = DialogFooter::new();
        if let Some(patch_copy) = patch_ok {
            let save_patch = patch_copy.clone();
            let save_dir = repo_root.clone();
            let save_host = Rc::clone(&host);
            let save_status_handle = save_status.clone();
            footer = footer
                .child(
                    button("copy-exported-patch", "Copy patch", "copy", false).on_click(
                        move |_, window, cx| {
                            copy_feedback::copy(window, cx, None, "patch", patch_copy.clone());
                        },
                    ),
                )
                .child(
                    button("save-exported-patch", "Save .patch…", "", true).on_click(
                        move |_, window, cx| {
                            let dir = save_dir
                                .clone()
                                .or_else(|| std::env::current_dir().ok())
                                .unwrap_or_else(|| PathBuf::from("."));
                            let prompt = cx.prompt_for_new_path(&dir, Some(&suggested_name));
                            let bytes = save_patch.as_bytes().to_vec();
                            let save_host = Rc::clone(&save_host);
                            let status = save_status_handle.downgrade();
                            window
                                .spawn(cx, async move |cx| {
                                    let Ok(Ok(Some(dest))) = prompt.await else {
                                        return;
                                    };
                                    let write_path = dest.clone();
                                    let msg = match save_host.submit_save_patch(write_path, bytes) {
                                        Some(rx) => match rx.await {
                                            Ok(()) => {
                                                format!("Saved patch to {}", dest.display())
                                            }
                                            Err(err) => {
                                                format!("Could not save patch: {err:#}")
                                            }
                                        },
                                        None => "Could not save patch.".into(),
                                    };
                                    let _ = cx.update(|window, cx| {
                                        let _ = status.update(cx, |slot, cx| {
                                            *slot = Some(msg);
                                            cx.notify();
                                        });
                                        window.refresh();
                                    });
                                })
                                .detach();
                        },
                    ),
                );
        }
        footer = footer.child(dialog_cancel("close-export-patch", "Close").on_click(
            move |_, window, cx| {
                cancel_close.cancel();
                window.close_dialog(cx);
                if let Some(focus) = &close_focus {
                    focus.focus(window, cx);
                }
                window.refresh();
            },
        ));
        dialog
            .title(format!("Export patch · {base_label}..{head_label}"))
            .width(appearance::dialog_width(px(680.), window))
            .max_h(dialog_max_height(window))
            .child(body)
            .footer(footer)
            .on_cancel(move |_, window, cx| {
                cancel_dismiss.cancel();
                if let Some(focus) = &dismiss_focus {
                    focus.focus(window, cx);
                }
                true
            })
    });
}

pub fn open_apply_patch_dialog(
    repo: GitRepository,
    host: Rc<dyn RevisionInspectionHost>,
    window: &mut Window,
    cx: &mut App,
) {
    let return_focus = window.focused(cx);
    let input = cx.new(|cx| {
        TextareaState::new(window, cx)
            .rows(10)
            .placeholder("Paste unified diff or git format-patch output, or load a .patch file…")
    });
    #[derive(Default)]
    struct ApplyPatchState {
        apply_to_index: bool,
        three_way: bool,
        checking: bool,
        check_gen: u64,
        status: String,
        plan: Option<(gitturtle_core::PatchApplyPlan, Vec<u8>)>,
        _input_sub: Option<Subscription>,
    }
    let state = cx.new(|cx| {
        let mut s = ApplyPatchState {
            apply_to_index: false,
            three_way: true,
            checking: false,
            check_gen: 0,
            status: "Paste or load a patch, then choose Check patch before applying.".into(),
            plan: None,
            _input_sub: None,
        };
        s._input_sub = Some(cx.subscribe(
            &input,
            |this: &mut ApplyPatchState, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) && (this.plan.is_some() || this.checking) {
                    this.check_gen = this.check_gen.wrapping_add(1);
                    this.checking = false;
                    this.plan = None;
                    this.status =
                        "Patch edited. Choose Check patch to verify before applying.".into();
                    cx.notify();
                }
            },
        ));
        s
    });
    let opened = input.clone();
    window.open_alert_dialog(cx, move |dialog, window, cx| {
        let colors = appearance::palette(cx);
        let accent_label = colors.small_label(colors.accent, &[colors.panel]);
        let snapshot = state.read(cx);
        let apply_to_index = snapshot.apply_to_index;
        let three_way = snapshot.three_way;
        let checking = snapshot.checking;
        let status = snapshot.status.clone();
        let ready = snapshot.plan.clone();
        let state_idx = state.clone();
        let state_3w = state.clone();
        let state_load = state.clone();
        let input_load = input.clone();
        let state_check = state.clone();
        let input_check = input.clone();
        let repo_check = repo.clone();
        let apply_host = Rc::clone(&host);
        let close_focus = return_focus.clone();
        let dismiss_focus = return_focus.clone();
        let apply_focus = return_focus.clone();
        let state_cancel = state.clone();
        dialog
            .title("Apply patch")
            .width(appearance::dialog_width(px(680.), window))
            .max_h(dialog_max_height(window))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_3()
                            .child(
                                button("load-patch-file", "Load .patch file…", "", false).on_click(
                                    move |_, window, cx| {
                                        let prompt = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
                                            files: true,
                                            directories: false,
                                            multiple: false,
                                            prompt: Some("Choose a .patch file".into()),
                                        });
                                        let input = input_load.clone();
                                        let state = state_load.clone();
                                        window
                                            .spawn(cx, async move |cx| {
                                                let Ok(Ok(Some(paths))) = prompt.await else {
                                                    return;
                                                };
                                                let Some(path) = paths.into_iter().next() else {
                                                    return;
                                                };
                                                let read = cx
                                                    .background_executor()
                                                    .spawn(async move {
                                                        read_bounded_patch_file(&path)
                                                    })
                                                    .await;
                                                let _ = cx.update(|window, cx| {
                                                    match read {
                                                        Ok(text) => {
                                                            input.update(cx, |ed, cx| {
                                                                ed.set_value(text, window, cx)
                                                            });
                                                            state.update(cx, |s, cx| {
                                                                s.check_gen =
                                                                    s.check_gen.wrapping_add(1);
                                                                s.checking = false;
                                                                s.plan = None;
                                                                s.status = "Loaded patch file. Choose Check patch to verify before applying.".into();
                                                                cx.notify();
                                                            });
                                                        }
                                                        Err(err) => {
                                                            state.update(cx, |s, cx| {
                                                                s.plan = None;
                                                                s.status = format!("Could not read patch file: {err:#}");
                                                                cx.notify();
                                                            });
                                                        }
                                                    }
                                                    window.refresh();
                                                });
                                            })
                                            .detach();
                                    },
                                ),
                            )
                            .child(
                                Checkbox::new("apply-patch-3way")
                                    .label("3-way fallback (-3)")
                                    .checked(three_way)
                                    .on_click(move |checked, window, cx| {
                                        state_3w.update(cx, |s, cx| {
                                            s.three_way = *checked;
                                            s.check_gen = s.check_gen.wrapping_add(1);
                                            s.checking = false;
                                            s.plan = None;
                                            cx.notify();
                                        });
                                        window.refresh();
                                    }),
                            )
                            .child(
                                Checkbox::new("apply-patch-index")
                                    .label("Stage to index (--index)")
                                    .checked(apply_to_index)
                                    .on_click(move |checked, window, cx| {
                                        state_idx.update(cx, |s, cx| {
                                            s.apply_to_index = *checked;
                                            s.check_gen = s.check_gen.wrapping_add(1);
                                            s.checking = false;
                                            s.plan = None;
                                            cx.notify();
                                        });
                                        window.refresh();
                                    }),
                            ),
                    )
                    .child(
                        Textarea::new(&input)
                            .aria_label("Patch content")
                            .h(px(220.)),
                    )
                    .child({
                        div()
                            .id("apply-patch-status")
                            .role(Role::Status)
                            .aria_label(status.clone())
                            .aria_value(status.clone())
                            .live_region(gpui::accesskit::Live::Polite, checking)
                            .text_size(appearance::ui_text(11.))
                            .text_color(rgb(if ready.is_some() {
                                accent_label
                            } else {
                                colors.muted
                            }))
                            .child(status)
                    }),
            )
            .footer(
                DialogFooter::new()
                    .child(dialog_cancel("cancel-apply-patch", "Cancel").on_click(
                        move |_, window, cx| {
                            window.close_dialog(cx);
                            if let Some(focus) = &close_focus {
                                focus.focus(window, cx);
                            }
                            window.refresh();
                        },
                    ))
                    .child(
                        button("check-apply-patch", "Check patch", "", false)
                            .disabled(checking)
                            .on_click(move |_, window, cx| {
                                let bytes = input_check.read(cx).value().as_bytes().to_vec();
                                let (idx, three, expected_gen) = state_check.update(cx, |s, cx| {
                                    s.check_gen = s.check_gen.wrapping_add(1);
                                    s.checking = true;
                                    s.plan = None;
                                    s.status = "Checking patch with git apply --check…".into();
                                    cx.notify();
                                    (s.apply_to_index, s.three_way, s.check_gen)
                                });
                                window.refresh();
                                let repo = repo_check.clone();
                                let state_ref = state_check.downgrade();
                                window
                                    .spawn(cx, async move |cx| {
                                        let res = cx
                                            .background_executor()
                                            .spawn(async move {
                                                let plan =
                                                    repo.plan_apply_patch(&bytes, idx, three)?;
                                                Ok::<_, anyhow::Error>((plan, bytes))
                                            })
                                            .await;
                                        let _ = cx.update(|window, cx| {
                                            let _ = state_ref.update(cx, |s, cx| {
                                                if s.check_gen != expected_gen {
                                                    return;
                                                }
                                                s.checking = false;
                                                match res {
                                                    Ok((plan, bytes)) => {
                                                        s.status = format!(
                                                            "Patch applies cleanly:\n{}",
                                                            plan.stat_summary
                                                        );
                                                        s.plan = Some((plan, bytes));
                                                    }
                                                    Err(err) => {
                                                        s.plan = None;
                                                        s.status = format!("{err:#}");
                                                    }
                                                }
                                                cx.notify();
                                            });
                                            window.refresh();
                                        });
                                    })
                                    .detach();
                            }),
                    )
                    .child(
                        button("confirm-apply-patch", "Apply patch", "", true)
                            .disabled(ready.is_none() || checking)
                            .on_click(move |_, window, cx| {
                                if let Some((plan, patch_bytes)) = ready.clone() {
                                    window.close_dialog(cx);
                                    if let Some(focus) = &apply_focus {
                                        focus.focus(window, cx);
                                    }
                                    apply_host.apply_patch_write(
                                        Arc::new(plan),
                                        patch_bytes,
                                        window,
                                        cx,
                                    );
                                    window.refresh();
                                }
                            }),
                    ),
            )
            .on_cancel(move |_, window, cx| {
                state_cancel.update(cx, |s, _| {
                    s.check_gen = s.check_gen.wrapping_add(1);
                    s.checking = false;
                });
                if let Some(focus) = &dismiss_focus {
                    focus.focus(window, cx);
                }
                true
            })
    });
    window.on_next_frame(move |window, cx| {
        opened.update(cx, |ed, cx| ed.focus(window, cx));
    });
}

pub fn read_bounded_patch_file(path: &Path) -> anyhow::Result<String> {
    use std::io::Read;
    const MAX_PATCH_BYTES: usize = 4 * 1024 * 1024;
    let link_meta = std::fs::symlink_metadata(path)?;
    anyhow::ensure!(
        !link_meta.file_type().is_symlink(),
        "Patch file cannot be a symbolic link."
    );
    let mut file = std::fs::File::open(path)?;
    let meta = file.metadata()?;
    anyhow::ensure!(
        meta.file_type().is_file(),
        "Patch path must be a regular file."
    );
    anyhow::ensure!(
        meta.len() <= MAX_PATCH_BYTES as u64,
        "Patch file exceeds the 4 MiB limit."
    );
    let mut bytes = Vec::with_capacity((meta.len() as usize).min(MAX_PATCH_BYTES));
    std::io::Read::by_ref(&mut file)
        .take((MAX_PATCH_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    anyhow::ensure!(
        bytes.len() <= MAX_PATCH_BYTES && !bytes.contains(&0),
        "Patch file must be plain UTF-8 text of at most 4 MiB."
    );
    String::from_utf8(bytes).map_err(|_| anyhow::anyhow!("Patch file is not valid UTF-8."))
}

pub struct CompareForm {
    host: Rc<dyn RevisionInspectionHost>,
    pub repo: GitRepository,
    pub before: Entity<InputState>,
    pub after: Entity<InputState>,
    pub mode: ComparisonMode,
    pub targets: Vec<String>,
    pub selected_side: usize,
    pub worker: Arc<dyn InspectionWorker>,
    pub task: Option<Task<()>>,
    pub busy: bool,
    pub error: Option<String>,
    subscriptions: Vec<Subscription>,
    pub closed: Arc<AtomicBool>,
    pub accepted: Arc<AtomicBool>,
    pub focus: FocusHandle,
    return_focus: Option<FocusHandle>,
    body: FocusReveal,
}

impl CompareForm {
    #[cfg(any(test, feature = "test-support"))]
    pub fn show_every_choice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = if self.selected_side == 0 {
            &self.before
        } else {
            &self.after
        };
        field.update(cx, |input, cx| input.set_value("", window, cx));
    }

    pub fn new(
        host: Rc<dyn RevisionInspectionHost>,
        repo: GitRepository,
        initial: (String, String, ComparisonMode),
        return_focus: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (before, after, mode) = initial;
        let before = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(before)
                .placeholder("Branch, tag, or commit revision")
        });
        let after = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(after)
                .placeholder("Branch, tag, or commit revision")
        });
        let worker = host.create_worker();
        let mut form = Self {
            host,
            repo,
            before,
            after,
            mode,
            targets: vec![],
            selected_side: 0,
            worker,
            task: None,
            busy: false,
            error: None,
            subscriptions: vec![],
            closed: Arc::new(AtomicBool::new(false)),
            accepted: Arc::new(AtomicBool::new(false)),
            focus: cx.focus_handle(),
            return_focus,
            body: FocusReveal::new(Trigger::Keyboard),
        };
        for (side, input) in [form.before.clone(), form.after.clone()]
            .into_iter()
            .enumerate()
        {
            form.subscriptions.push(cx.subscribe_in(
                &input,
                window,
                move |this, _, event, _, cx| {
                    if let InputEvent::Change | InputEvent::Focus = event {
                        this.selected_side = side;
                        cx.notify();
                    }
                },
            ));
        }
        let response = form.worker.submit_revision_targets(form.repo.clone());
        form.task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = response.await;
            let _ = this.update_in(cx, |this, _, cx| {
                if this.closed.load(Ordering::Acquire) {
                    return;
                }
                if let Ok(targets) = result {
                    this.targets = targets;
                }
                cx.notify();
            });
        }));
        form
    }

    pub fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.task = None;
        self.busy = false;
        cancel_modal_read(
            &self.closed,
            self.worker.as_ref(),
            self.return_focus.as_ref(),
            window,
            cx,
        );
    }

    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.closed.load(Ordering::Acquire) || self.accepted.load(Ordering::Acquire)
        {
            return;
        }
        self.busy = true;
        self.error = None;
        self.focus.focus(window, cx);
        let response = self.worker.submit_compare_revisions(
            self.repo.clone(),
            self.before.read(cx).value().to_string(),
            self.after.read(cx).value().to_string(),
            self.mode,
        );
        self.task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = response.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.closed.load(Ordering::Acquire) {
                    return;
                }
                this.busy = false;
                match result {
                    Ok(comparison) => {
                        let path = this.repo.path().to_owned();
                        if !this.closed.load(Ordering::Acquire)
                            && !this.accepted.load(Ordering::Acquire)
                            && this.host.can_accept_for(&path, cx)
                        {
                            if !claim_modal_result(&this.closed, &this.accepted) {
                                return;
                            }
                            this.closed.store(true, Ordering::Release);
                            this.worker.cancel();
                            window.close_dialog(cx);
                            window.refresh();
                            this.host
                                .show_revision_comparison(&path, comparison, window, cx);
                        }
                    }
                    Err(e) => this.error = Some(format!("{e:#}")),
                }
                if !this.closed.load(Ordering::Acquire) {
                    let form = cx.entity().downgrade();
                    window.on_next_frame(move |window, cx| {
                        let _ = form.update(cx, |form, cx| {
                            if !form.closed.load(Ordering::Acquire) && !form.busy {
                                let input = if form.selected_side == 0 {
                                    &form.before
                                } else {
                                    &form.after
                                };
                                input.read(cx).focus_handle(cx).focus(window, cx);
                            }
                        });
                    });
                }
                window.refresh();
                cx.notify();
            });
        }));
        window.refresh();
        cx.notify();
    }
}

impl Render for CompareForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let query = if self.selected_side == 0 {
            self.before.read(cx).value()
        } else {
            self.after.read(cx).value()
        }
        .to_lowercase();
        let choices: Vec<_> = self
            .targets
            .iter()
            .filter(|name| query.is_empty() || name.to_lowercase().contains(&query))
            .take(8)
            .cloned()
            .collect();
        let room = appearance::button_ring_room(cx);
        let lead = ghost_pull(window) + room;
        self.body.reveal(window, cx);
        let [before, after] =
            [&self.before, &self.after].map(|field| field.read(cx).focus_handle(cx));
        let modes = [ComparisonMode::Endpoints, ComparisonMode::SinceBranching]
            .map(|mode| self.body.focus(("comparison-mode", mode as usize), cx));
        let swap = self.body.focus("swap-revisions", cx);
        let picks: Vec<_> = (0..choices.len())
            .map(|i| self.body.focus(("revision-choice", i), cx))
            .collect();
        let mut controls = vec![Some(before), Some(after), None, None];
        controls.extend(picks.iter().cloned().map(Some));
        let toggles = vec![
            Some(modes[0].clone()),
            Some(modes[1].clone()),
            Some(swap.clone()),
        ];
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
                        .id("comparison-form")
                        .track_focus(&self.focus)
                        .max_h((window.viewport_size().height - px(240.)).max(px(160.)) + room * 2.)
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(self.body.scroll())
                        .p(room)
                        .m(-room)
                        .pl(lead)
                        .ml(-lead)
                        .text_size(appearance::ui_text(12.))
                        .on_action(cx.listener(|this, _: &InputEscape, window, cx| {
                            this.cancel(window, cx);
                            cx.stop_propagation();
                        }))
                        .on_action(cx.listener(|this, _: &ClearSearch, window, cx| {
                            this.cancel(window, cx);
                            cx.stop_propagation();
                        }))
                        .on_action(cx.listener(|this, _: &DialogCancel, window, cx| {
                            this.cancel(window, cx);
                            cx.stop_propagation();
                        }))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_3()
                                .on_children_prepainted(self.body.controls(controls, room))
                                .child(
                                    div().child("Before").child(
                                        Input::new(&self.before)
                                            .aria_label("Before: local branch, tag, or commit revision")
                                            .disabled(self.busy),
                                    ),
                                )
                                .child(
                                    div().child("After").child(
                                        Input::new(&self.after)
                                            .aria_label("After: local branch, tag, or commit revision")
                                            .disabled(self.busy),
                                    ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .gap_1()
                                        .on_children_prepainted(self.body.controls(toggles, room))
                                        .children(
                                            [
                                                (
                                                    ComparisonMode::Endpoints,
                                                    "Endpoints · Before → After",
                                                ),
                                                (
                                                    ComparisonMode::SinceBranching,
                                                    "Changes since branching",
                                                ),
                                            ]
                                            .into_iter()
                                            .zip(modes)
                                            .map(|((mode, label), focus)| {
                                                button(label, label, "", self.mode == mode)
                                                    .track_focus(&focus)
                                                    .toggled(self.mode == mode)
                                                    .disabled(self.busy)
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.mode = mode;
                                                        cx.notify();
                                                    }))
                                            }),
                                        )
                                        .child(
                                            button("swap-revisions", "Swap", "", false)
                                                .track_focus(&swap)
                                                .disabled(self.busy)
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    let before = this.before.read(cx).value();
                                                    let after = this.after.read(cx).value();
                                                    this.before.update(cx, |input, cx| {
                                                        input.set_value(after, window, cx)
                                                    });
                                                    this.after.update(cx, |input, cx| {
                                                        input.set_value(before, window, cx)
                                                    });
                                                })),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_color(rgb(p.muted))
                                        .child("Type a local revision, or choose a matching branch/tag for the most recently edited field. Names resolve when you press Compare. A merge-base comparison shows the changes leading to After."),
                                )
                                .children(choices.into_iter().zip(picks).enumerate().map(
                                    |(i, (name, focus))| {
                                        edge_row(window).child(
                                            edge_button(("revision-choice", i), name.clone())
                                                .track_focus(&focus)
                                                .debug_selector(move || {
                                                    format!("revision-choice-{i}")
                                                })
                                                .disabled(self.busy)
                                                .on_click(cx.listener(move |this, _, window, cx| {
                                                    let input = if this.selected_side == 0 {
                                                        &this.before
                                                    } else {
                                                        &this.after
                                                    };
                                                    input.update(cx, |input, cx| {
                                                        input.set_value(name.clone(), window, cx)
                                                    });
                                                })),
                                        )
                                    },
                                ))
                                .when(self.busy, |el| {
                                    el.child(div().child("Resolving local revisions and changed files… Cancel closes this read."))
                                })
                                .children(self.error.as_ref().map(|error| {
                                    failure_line("revision-comparison-error", error.clone())
                                        .text_color(rgb(p.removed))
                                })),
                        ),
                    "comparison-form-scrollbar",
                )
                .min_h_0(),
            )
    }
}

pub fn open_compare_dialog(
    repo: GitRepository,
    initial: (String, String, ComparisonMode),
    return_focus: Option<FocusHandle>,
    host: Rc<dyn RevisionInspectionHost>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<CompareForm> {
    let form = cx.new(|cx| CompareForm::new(host, repo, initial, return_focus, window, cx));
    let opened = form.clone();
    let focus_form = form.downgrade();
    window.open_alert_dialog(cx, move |dialog, window, cx| {
        let submit = form.clone();
        let cancel = form.clone();
        let confirm = form.clone();
        let cancel_action = form.clone();
        let shown = form.clone();
        dialog
            .title("Compare local revisions")
            .width(appearance::dialog_width(px(660.), window))
            .max_h(dialog_max_height(window))
            .gap(DIALOG_FOOTER_GAP - appearance::button_ring_room(cx))
            .content(move |content, _, _| content.min_h_0().child(shown.clone()))
            .footer(
                DialogFooter::new()
                    .child(
                        button("cancel-revision-comparison", "Cancel", "", false).on_click(
                            move |_, window, cx| {
                                cancel.update(cx, |form, cx| form.cancel(window, cx))
                            },
                        ),
                    )
                    .child(
                        button("submit-revision-comparison", "Compare", "", true)
                            .disabled(form.read(cx).busy)
                            .on_click(move |_, window, cx| {
                                confirm.update(cx, |form, cx| form.submit(window, cx))
                            }),
                    ),
            )
            .on_ok(move |_, window, cx| {
                submit.update(cx, |form, cx| form.submit(window, cx));
                false
            })
            .on_cancel(move |_, window, cx| {
                cancel_action.update(cx, |form, cx| form.cancel(window, cx));
                false
            })
    });
    window.refresh();
    window.on_next_frame(move |window, cx| {
        let _ = focus_form.update(cx, |form, cx| {
            if !form.closed.load(Ordering::Acquire) {
                form.before.read(cx).focus_handle(cx).focus(window, cx);
            }
        });
    });
    opened
}

fn failure_line(id: &'static str, text: String) -> native_accessibility::StaticText<Stateful<Div>> {
    native_accessibility::static_text(
        div()
            .id(id)
            .debug_selector(move || id.into())
            .alert(text.clone())
            .child(text.clone()),
        text,
    )
}

fn typing_failure_line(
    id: &'static str,
    text: String,
) -> native_accessibility::StaticText<Stateful<Div>> {
    native_accessibility::static_text(
        div()
            .id(id)
            .debug_selector(move || id.into())
            .role(Role::Status)
            .aria_label(text.clone())
            .polite()
            .child(text.clone()),
        text,
    )
}

fn dialog_help_by_phrase(text: String) -> Div {
    let escape = text
        .split(" · ")
        .find(|clause| clause.starts_with("Escape"))
        .unwrap_or_default()
        .to_owned();
    div()
        .debug_selector(move || format!("dialog-help-escape: {escape}"))
        .child(PhraseLine::new("dialog-help-phrase", &text))
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// The Quick Open dialog last opened, for a test to await its search.
    pub static OPENED_QUICK_FORM: std::cell::RefCell<Option<WeakEntity<QuickForm>>> =
        const { std::cell::RefCell::new(None) };
}

/// Runs the open Quick Open's search to its answer, for tests.
#[cfg(any(test, feature = "test-support"))]
pub async fn settle_quick_open(cx: &mut gpui_kit::VisualTestContext) {
    let form = OPENED_QUICK_FORM
        .with(|form| form.borrow().clone())
        .and_then(|form| form.upgrade())
        .expect("Quick Open is open");
    cx.executor()
        .advance_clock(QUICK_SEARCH_DELAY + std::time::Duration::from_millis(30));
    cx.executor().run_until_parked();
    if let Some(task) = form.update(cx, |form, _| form.task.take()) {
        task.await;
    }
    cx.executor().run_until_parked();
}

pub struct QuickForm {
    host: Rc<dyn RevisionInspectionHost>,
    pub repo: GitRepository,
    pub query: Entity<InputState>,
    pub revision: Entity<InputState>,
    pub worktree: bool,
    pub page: Option<TrackedPaths>,
    pub selected: usize,
    scroll: UniformListScrollHandle,
    pub worker: Arc<dyn InspectionWorker>,
    resolved_revision: Option<(String, String)>,
    pub task: Option<Task<()>>,
    generation: u64,
    pub busy: bool,
    pub error: Option<String>,
    failure_asked: bool,
    subscriptions: Vec<Subscription>,
    pub closed: Arc<AtomicBool>,
    pub accepted: Arc<AtomicBool>,
    return_focus: Option<FocusHandle>,
}

impl QuickForm {
    #[cfg(any(test, feature = "test-support"))]
    pub fn lands(form: &Entity<Self>, cx: &mut gpui_kit::VisualTestContext) {
        for _ in 0..4 {
            cx.executor().advance_clock(QUICK_SEARCH_DELAY);
            cx.run_until_parked();
            form.read_with(cx, |form, _| form.worker.wait_idle());
            cx.run_until_parked();
            if !form.read_with(cx, |form, _| form.busy) {
                return;
            }
        }
        panic!("Quick Open's paths never landed");
    }

    pub fn new(
        host: Rc<dyn RevisionInspectionHost>,
        repo: GitRepository,
        revision: String,
        return_focus: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Search tracked paths…"));
        let revision = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(revision)
                .placeholder("Local branch, tag or commit")
        });
        let worker = host.create_quick_worker();
        let mut form = Self {
            host,
            repo,
            query,
            revision,
            worktree: true,
            page: None,
            selected: 0,
            scroll: UniformListScrollHandle::new(),
            worker,
            resolved_revision: None,
            task: None,
            generation: 0,
            busy: false,
            error: None,
            failure_asked: false,
            subscriptions: vec![],
            closed: Arc::new(AtomicBool::new(false)),
            accepted: Arc::new(AtomicBool::new(false)),
            return_focus,
        };
        for input in [form.query.clone(), form.revision.clone()] {
            form.subscriptions.push(cx.subscribe_in(
                &input,
                window,
                |this, _, event, window, cx| {
                    if let InputEvent::Change = event {
                        this.search(window, cx);
                    }
                },
            ));
        }
        form.search(window, cx);
        form
    }

    pub fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.task = None;
        self.generation = self.generation.wrapping_add(1);
        self.busy = false;
        cancel_modal_read(
            &self.closed,
            self.worker.as_ref(),
            self.return_focus.as_ref(),
            window,
            cx,
        );
    }

    pub fn search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.closed.load(Ordering::Acquire) {
            return;
        }
        self.generation += 1;
        let generation = self.generation;
        self.worker.cancel();
        let was_busy = self.busy;
        self.busy = true;
        self.error = None;
        self.failure_asked = false;
        let timer = cx.background_executor().timer(QUICK_SEARCH_DELAY);
        self.task = Some(cx.spawn_in(window, async move |this, cx| {
            timer.await;
            if this
                .read_with(cx, |this, _| this.closed.load(Ordering::Acquire))
                .unwrap_or(true)
            {
                return;
            }
            let Ok((response, requested_rev)) = this.update_in(cx, |this, _, cx| {
                let raw_rev = this.revision.read(cx).value().to_string();
                let (scope, requested_rev) = if this.worktree {
                    (PathScope::Worktree, None)
                } else if let Some((expr, oid)) = &this.resolved_revision
                    && expr == &raw_rev
                {
                    (PathScope::Revision(oid.clone()), Some(raw_rev))
                } else {
                    (PathScope::Revision(raw_rev.clone()), Some(raw_rev))
                };
                let response = this.worker.submit_tracked_paths(
                    this.repo.clone(),
                    scope,
                    this.query.read(cx).value().to_string(),
                );
                (response, requested_rev)
            }) else {
                return;
            };
            let result = response.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if generation != this.generation || this.closed.load(Ordering::Acquire) {
                    return;
                }
                this.busy = false;
                this.selected = 0;
                this.scroll.scroll_to_item(0, ScrollStrategy::Top);
                match result {
                    Ok(page) => {
                        if let (Some(expr), PathScope::Revision(oid)) = (requested_rev, &page.scope)
                        {
                            this.resolved_revision = Some((expr, oid.clone()));
                        }
                        this.page = Some(page);
                    }
                    Err(e) => {
                        this.page = None;
                        this.error = Some(format!("{e:#}"));
                    }
                }
                window.refresh();
                cx.notify();
            });
        }));
        if !was_busy {
            window.refresh();
        }
        cx.notify();
    }

    pub fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.closed.load(Ordering::Acquire) || self.accepted.load(Ordering::Acquire)
        {
            return;
        }
        if self.error.is_some() && !self.failure_asked {
            self.failure_asked = true;
            cx.notify();
            return;
        }
        let Some(page) = &self.page else {
            return;
        };
        let Some(entry) = page.entries.get(self.selected).cloned() else {
            return;
        };
        let scope = page.scope.clone();
        let path = self.repo.path().to_owned();
        if self.host.can_accept_for(&path, cx) {
            if !claim_modal_result(&self.closed, &self.accepted) {
                return;
            }
            self.closed.store(true, Ordering::Release);
            self.worker.cancel();
            window.close_dialog(cx);
            window.refresh();
            self.host.show_tracked_file(&path, scope, entry, window, cx);
        }
    }
}

impl Render for QuickForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let count = self.page.as_ref().map_or(0, |page| page.entries.len());
        let desired_height = appearance::ui_size(if count == 0 {
            78.
        } else {
            34. * count.min(10) as f32 + 2.
        });
        let available_height = (window.viewport_size().height - appearance::ui_size(300.))
            .max(appearance::ui_size(78.));
        let list = uniform_list(
            "quick-file-list",
            count,
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|index| {
                        let Some(entry) =
                            this.page.as_ref().and_then(|page| page.entries.get(index))
                        else {
                            return div().into_any_element();
                        };
                        let path = entry.path.display().to_string();
                        let row = div()
                            .id(ElementId::Path(Arc::from(entry.path.as_path())))
                            .debug_selector(move || format!("quick-file-{index}"))
                            .role(Role::ListBoxOption)
                            .aria_label(path.clone())
                            .aria_selected(index == this.selected)
                            .w_full()
                            .h(appearance::ui_size(34.))
                            .px_2()
                            .flex()
                            .items_center()
                            .relative()
                            .when(index == this.selected, |row| {
                                let colors = palette(cx);
                                row.bg(rgb(colors.selected))
                                    .child(appearance::cursor_marker(colors))
                            })
                            .child(div().truncate().child(path))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.selected = index;
                                this.activate(window, cx);
                            }));
                        native_accessibility::recorded(row).into_any_element()
                    })
                    .collect()
            }),
        )
        .track_scroll(&self.scroll)
        .size_full();
        let room = appearance::button_ring_room(cx);
        native_accessibility::clips_children(
            div()
                .id("quick-file-form-scroll")
                .debug_selector(|| "quick-file-form".into())
                .max_h((window.viewport_size().height - px(240.)).max(px(160.)) + room * 2.)
                .p(room)
                .mx(-room)
                .overflow_y_scroll()
                .text_size(appearance::ui_text(12.))
                .on_action(cx.listener(|this, _: &InputEscape, window, cx| {
                    this.cancel(window, cx);
                    cx.stop_propagation();
                }))
                .on_action(cx.listener(|this, _: &ClearSearch, window, cx| {
                    this.cancel(window, cx);
                    cx.stop_propagation();
                }))
                .on_action(cx.listener(|this, _: &DialogCancel, window, cx| {
                    this.cancel(window, cx);
                    cx.stop_propagation();
                }))
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                    let count = this.page.as_ref().map_or(0, |page| page.entries.len());
                    if count == 0 {
                        return;
                    }
                    match event.keystroke.key.as_str() {
                        "down" => this.selected = (this.selected + 1).min(count - 1),
                        "up" => this.selected = this.selected.saturating_sub(1),
                        _ => return,
                    }
                    cx.stop_propagation();
                    this.scroll
                        .scroll_to_item(this.selected, ScrollStrategy::Center);
                    cx.notify();
                }))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div().flex().gap_1().children(
                                [
                                    (true, "Current worktree", "quick-open-worktree"),
                                    (false, "Chosen revision", "quick-open-revision"),
                                ]
                                .into_iter()
                                .map(|(worktree, label, selector)| {
                                    button(label, label, "", self.worktree == worktree)
                                        .debug_selector(move || selector.into())
                                        .toggled(self.worktree == worktree)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.worktree = worktree;
                                            this.search(window, cx);
                                        }))
                                }),
                            ),
                        )
                        .when(!self.worktree, |el| el.child(Input::new(&self.revision)))
                        .child(Input::new(&self.query))
                        .child({
                            let help: String = if self.busy {
                                "Searching local tracked paths…".into()
                            } else {
                                format!(
                                    "{} · ↑/↓ select · {} opens · Escape cancels{}",
                                    counted(count, "match", "matches"),
                                    ENTER,
                                    self.page
                                        .as_ref()
                                        .filter(|page| page.truncated)
                                        .map_or("", |_| " · Limit reached; narrow the query")
                                )
                            };
                            let shown = help.clone();
                            div()
                                .debug_selector(move || format!("quick-open-help: {shown}"))
                                .child(
                                    native_accessibility::static_text(
                                        dialog_help_by_phrase(help.clone()).id("quick-open-help"),
                                        help,
                                    )
                                    .text_color(rgb(p.muted)),
                                )
                        })
                        .children(self.error.as_ref().map(|error| {
                            if self.failure_asked {
                                failure_line("quick-open-error-alert", error.clone())
                            } else {
                                typing_failure_line("quick-open-error", error.clone())
                            }
                            .text_color(rgb(p.removed))
                        }))
                        .child(native_accessibility::clips_children(
                            div()
                                .id("quick-open-results")
                                .debug_selector(|| "quick-open-results".into())
                                .role(Role::ListBox)
                                .aria_label("Matching tracked files")
                                .h(desired_height.min(available_height))
                                .border_1()
                                .border_color(rgb(p.raised_edge()))
                                .overflow_hidden()
                                .when(count > 0, |el| el.child(list))
                                .when(count == 0 && !self.busy, |el| {
                                    el.child(
                                        native_accessibility::text(
                                            "quick-open-empty",
                                            "No matching tracked files. Untracked files are available in Working Changes.",
                                        )
                                        .px(appearance::ui_size(LABEL_INSET) - px(1.))
                                        .py_3(),
                                    )
                                }),
                        ))
                        .child(
                            native_accessibility::text(
                                "quick-open-note",
                                "File History and Blame are available after opening. Worktree reads show raw current bytes; a chosen revision is pinned to its resolved commit.",
                            )
                            .text_size(appearance::ui_text(11.))
                            .text_color(rgb(p.muted)),
                        ),
                ),
        )
    }
}

pub fn open_quick_dialog(
    repo: GitRepository,
    revision: String,
    return_focus: Option<FocusHandle>,
    host: Rc<dyn RevisionInspectionHost>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<QuickForm> {
    let form = cx.new(|cx| QuickForm::new(host, repo, revision, return_focus, window, cx));
    #[cfg(any(test, feature = "test-support"))]
    OPENED_QUICK_FORM.with(|opened| *opened.borrow_mut() = Some(form.downgrade()));
    let query_focus = form.read(cx).query.read(cx).focus_handle(cx);
    let opened = form.clone();
    window.open_alert_dialog(cx, move |dialog, window, cx| {
        let submit = form.clone();
        let cancel = form.clone();
        let activate = form.clone();
        let cancel_action = form.clone();
        let surface = palette(cx);
        let room = appearance::button_ring_room(cx);
        dialog
            .title(
                native_accessibility::dialog_title("quick-open-title", "Quick Open File").mb(-room),
            )
            .width(appearance::dialog_width(px(700.), window))
            .max_h(dialog_max_height(window))
            .gap(DIALOG_FOOTER_GAP - room)
            .bg(rgb(surface.raised()))
            .border_color(rgb(surface.raised_edge()))
            .child(form.clone())
            .footer(
                DialogFooter::new()
                    .child(
                        button("cancel-quick-file", "Cancel", "", false)
                            .debug_selector(|| "dialog-dismiss: Cancel".into())
                            .on_click(move |_, window, cx| {
                                cancel.update(cx, |form, cx| form.cancel(window, cx))
                            }),
                    )
                    .child(
                        button("activate-quick-file", "Open file", "", true)
                            .disabled(
                                form.read(cx).busy
                                    || form
                                        .read(cx)
                                        .page
                                        .as_ref()
                                        .is_none_or(|page| page.entries.is_empty()),
                            )
                            .on_click(move |_, window, cx| {
                                activate.update(cx, |form, cx| form.activate(window, cx))
                            }),
                    ),
            )
            .on_ok(move |_, window, cx| {
                submit.update(cx, |form, cx| form.activate(window, cx));
                false
            })
            .on_cancel(move |_, window, cx| {
                cancel_action.update(cx, |form, cx| form.cancel(window, cx));
                false
            })
    });
    query_focus.focus(window, cx);
    window.refresh();
    opened
}

#[cfg(test)]
mod tests {
    use super::{AtomicBool, Ordering, claim_modal_result};
    use ::core::prelude::v1::test;

    #[test]
    fn enter_and_dialog_confirmation_activate_once_and_closed_results_are_ignored() {
        let closed = AtomicBool::new(false);
        let accepted = AtomicBool::new(false);
        assert!(claim_modal_result(&closed, &accepted));
        assert!(!claim_modal_result(&closed, &accepted));
        let accepted = AtomicBool::new(false);
        closed.store(true, Ordering::Release);
        assert!(!claim_modal_result(&closed, &accepted));
        assert!(!accepted.load(Ordering::Acquire));
    }
}
