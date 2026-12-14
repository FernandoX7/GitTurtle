use super::WorktreesHost;
use gitturtle_core::{StatusEntry, WorktreeCommand, WorktreeDetails, WriteCommand};
use gitturtle_ui::{
    a11y::{self as native_accessibility, text as label},
    appearance::{self, palette},
    button, copy_feedback, counted,
    focus_ring::FocusRing,
    scroll_cue::dialog_cancel,
    text_layout::status_bar_top,
};
use gpui_kit::{
    component::{
        WindowExt,
        button::ButtonVariants,
        dialog::{Cancel, Confirm, DialogKind},
        scroll::{Scrollbar, ScrollbarMode},
        tooltip::Tooltip,
    },
    prelude::FluentBuilder,
    *,
};
use std::{cell::Cell, path::PathBuf, rc::Rc, sync::Arc};

fn short_oid(oid: &str) -> String {
    oid.chars().take(7).collect()
}

const EFFECT_ROWS: usize = 12;

fn describe_change(entry: &StatusEntry) -> String {
    let kind = if entry.conflicted {
        "Conflict"
    } else if entry.untracked {
        "Untracked"
    } else {
        match (entry.staged.is_some(), entry.unstaged.is_some()) {
            (true, true) => "Staged and unstaged",
            (true, false) => "Staged",
            _ => "Unstaged",
        }
    };
    match &entry.original_path {
        Some(old) => format!("{kind}: {} → {}", old.display(), entry.path.display()),
        None => format!("{kind}: {}", entry.path.display()),
    }
}

pub fn kept_history(details: &WorktreeDetails) -> String {
    match &details.tree.branch {
        Some(branch) => format!(
            "Branch ‘{branch}’ at {} stays available to check out again.",
            short_oid(&details.tree.oid)
        ),
        None => format!(
            "Commit {} has no branch at this detached HEAD. Create a branch or tag first to keep it reachable; the object store alone is not a permanent backup.",
            short_oid(&details.tree.oid)
        ),
    }
}

fn effect_group(
    id: &'static str,
    count: usize,
    singular: &str,
    plural: &str,
    rows: impl Iterator<Item = String>,
    colors: appearance::Palette,
) -> Stateful<Div> {
    let heading = if count == 0 {
        format!("No {plural}")
    } else {
        counted(count, singular, plural)
    };
    div()
        .id(id)
        .flex()
        .flex_col()
        .gap_1()
        .min_w_0()
        .child(div().font_weight(FontWeight::MEDIUM).child(heading))
        .children(rows.take(EFFECT_ROWS).enumerate().map(|(index, row)| {
            let tooltip = row.clone();
            native_accessibility::static_text(div().id((id, index)), row.clone())
                .min_w_0()
                .truncate()
                .text_color(rgb(colors.muted))
                .child(row)
                .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
        }))
        .when(count > EFFECT_ROWS, |element| {
            element.child(
                native_accessibility::static_text(
                    div()
                        .id((id, EFFECT_ROWS))
                        .debug_selector(move || format!("{id}-overflow")),
                    format!(
                        "{} will also be deleted",
                        counted(count - EFFECT_ROWS, "additional file", "additional files")
                    ),
                )
                .text_color(rgb(colors.muted))
                .child(format!(
                    "… and {}",
                    counted(count - EFFECT_ROWS, "more file", "more files")
                )),
            )
        })
}

fn effects(details: &WorktreeDetails, colors: appearance::Palette) -> Div {
    let section = || {
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap_3()
            .p_3()
            .rounded_lg()
            .border_1()
            .border_color(rgb(colors.border))
            .bg(rgb(colors.panel))
            .min_w_0()
    };
    div()
        .flex()
        .flex_col()
        .gap_3()
        .pr_3()
        .text_size(appearance::ui_text(12.))
        .child(
            section()
                .child(label("worktree-will-delete", "Will delete").font_weight(FontWeight::SEMIBOLD).text_color(rgb(colors.removed)))
                .child(effect_group(
                    "worktree-delete-changes",
                    details.changed_files,
                    "changed or untracked file",
                    "changed or untracked files",
                    details.changed_entries.iter().map(describe_change),
                    colors,
                ))
                .child(effect_group(
                    "worktree-delete-ignored",
                    details.ignored_files,
                    "ignored file",
                    "ignored files",
                    details.ignored_paths.iter().map(|path| path.display().to_string()),
                    colors,
                ))
                .children(details.operation_state.iter().enumerate().map(|(index, state)| {
                    div().id(("worktree-delete-operation", index)).child(format!("{state} — unfinished state will be discarded."))
                }))
                .child(label("worktree-delete-metadata", "The entire worktree folder, plus its private HEAD, index, reflog and worktree configuration.")),
        )
        .child(
            section()
                .child(label("worktree-will-keep", "Will keep").font_weight(FontWeight::SEMIBOLD).text_color(rgb(colors.added)))
                .child(label("worktree-kept-history", kept_history(details)))
                .child(label("worktree-kept-shared-data", "Shared objects, refs, stashes and repository configuration. Every other worktree stays intact.")),
        )
        .child(label("worktree-force-revalidation", "If the folder, files or Git state change after this review, removal stops. Reopen Worktrees to review the new state.").text_color(rgb(colors.muted)))
}

pub fn open_force_removal_dialog(
    owner: Rc<dyn WorktreesHost>,
    focus_ring: FocusRing,
    repository_path: Option<PathBuf>,
    details: WorktreeDetails,
    window: &mut Window,
    cx: &mut App,
) {
    let command = Arc::new(WriteCommand::Worktree(Arc::new(
        WorktreeCommand::ForceRemove(details.clone()),
    )));
    let details = Arc::new(details);
    let scroll = ScrollHandle::new();
    // The effects scroll by key, so Tab reaches them, and they draw the
    // window's keyboard ring on their own edge.
    let focus = cx.focus_handle().tab_stop(true);
    let ring = focus_ring;
    let submitted = Rc::new(Cell::new(false));
    window.open_alert_dialog(cx, move |dialog, window, cx| {
            let colors = palette(cx);
            let target = details.tree.path.display().to_string();
            let target_tooltip = target.clone();
            let branch = details.tree.branch.as_deref().unwrap_or("Detached HEAD");
            let revision = format!("{branch} · {}", short_oid(&details.tree.oid));
            let revision_tooltip = format!("{branch} · {}", details.tree.oid);
            let copy_target = target.clone();
            let target_mark = copy_feedback::Mark::new("copy-worktree-removal-path", &details.tree.path);
            let target_copy = target_mark.clone();
            let key_scroll = scroll.clone();
            let click_focus = focus.clone();
            let command = Arc::clone(&command);
            let owner = owner.clone();
            let repository_path = repository_path.clone();
            let submitted = submitted.clone();
            // The toolkit positions dialogs 10% below the window top. Reserve
            // another 10% below, plus scaled title/footer/padding geometry.
            let body_height = (window.viewport_size().height * 0.8 - appearance::ui_size(118.)).max(px(160.));
            dialog
                .kind(DialogKind::Alert)
                .title(native_accessibility::dialog_title("worktree-force-title", "Force remove worktree?"))
                .width(appearance::dialog_width(px(720.), window)).max_h(appearance::dialog_max_height(window, status_bar_top(window)))
                .child(
                    div()
                        .id("operation-consequences")
                        .debug_selector(|| "operation-consequences".into())
                        .h(body_height)
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .text_color(rgb(colors.text))
                        .child(
                            div()
                                .id("worktree-force-warning")
                                .debug_selector(|| "worktree-force-warning".into())
                                .flex_shrink_0()
                                .rounded_lg()
                                .bg(rgb(colors.removed_background))
                                .px_3()
                                .py_2()
                                .text_size(appearance::ui_text(12.))
                                .child(label("worktree-force-loss", "This permanently deletes uncommitted work.").font_weight(FontWeight::SEMIBOLD))
                                .child(label("worktree-force-no-undo", "Git cannot recover the deleted files.")),
                        )
                        .child(
                            div()
                                .id("worktree-force-target")
                                .debug_selector(|| "worktree-force-target".into())
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(appearance::ui_text(12.))
                                        .child(label("worktree-force-branch", revision).truncate().font_weight(FontWeight::MEDIUM).tooltip(move |window, cx| Tooltip::new(revision_tooltip.clone()).build(window, cx)))
                                        .child(label("worktree-force-path", target).truncate().text_color(rgb(colors.muted)).tooltip(move |window, cx| Tooltip::new(target_tooltip.clone()).build(window, cx))),
                                )
                                .child(copy_feedback::copy_button(target_mark, "Copy path", "", cx)
                                    .accessibility_label("Copy full path of worktree to remove")
                                    .on_click(move |_, window, cx| copy_feedback::copy(window, cx, Some(target_copy.clone()), "worktree path", copy_target.clone()))),
                        )
                        .child(
                            div()
                                .id("worktree-force-effects-frame")
                                .flex_1()
                                .min_h_0()
                                .relative()
                                .child(native_accessibility::clips_children(div()
                                    .id("worktree-force-effects")
                                    .debug_selector(|| "worktree-force-effects".into())
                                    .role(Role::Document)
                                    .aria_label("What force removal deletes and keeps. Use arrow keys, Page Up, Page Down, Home or End to scroll.")
                                    .track_focus(&focus)
                                    .border_1()
                                    .border_color(if ring.shows(&focus) { rgb(colors.accent).into() } else { gpui_kit::transparent_black() })
                                    .rounded_lg()
                                    .on_mouse_down(MouseButton::Left, move |_, window, cx| click_focus.focus(window, cx))
                                    .on_key_down(move |event, window, cx| {
                                        let modifiers = event.keystroke.modifiers;
                                        if modifiers.platform || modifiers.control || modifiers.alt { return; }
                                        let mut offset = key_scroll.offset();
                                        let page = key_scroll.bounds().size.height * 0.85;
                                        match event.keystroke.key.as_str() {
                                            "up" => offset.y += appearance::ui_size(24.),
                                            "down" => offset.y -= appearance::ui_size(24.),
                                            "pageup" => offset.y += page,
                                            "pagedown" | "space" => offset.y -= page,
                                            "home" => offset.y = px(0.),
                                            "end" => offset.y = -key_scroll.max_offset().y,
                                            _ => return,
                                        }
                                        offset.y = offset.y.clamp(-key_scroll.max_offset().y, px(0.));
                                        key_scroll.set_offset(offset);
                                        window.refresh();
                                        cx.stop_propagation();
                                    })
                                    .size_full()
                                    .overflow_y_scroll()
                                    .track_scroll(&scroll)
                                    .child(effects(&details, colors))))
                                .child(Scrollbar::vertical(&scroll).id("worktree-force-scrollbar").mode(ScrollbarMode::Always)),
                        ),
                )
                .footer(
                    div()
                        .flex()
                        .justify_end()
                        .gap_2()
                        .child(dialog_cancel("cancel-force-worktree-removal", "Cancel")
                            .debug_selector(|| "cancel-force-worktree-removal".into())
                            .on_click(|_, window, cx| window.dispatch_action(Box::new(Cancel), cx)))
                        .child(button("confirm-force-worktree-removal", "Force remove worktree", "", false)
                            .debug_selector(|| "confirm-force-worktree-removal".into())
                            .danger()
                            .on_click(|_, window, cx| window.dispatch_action(Box::new(Confirm { secondary: false }), cx))),
                )
                .on_ok(move |_, window, cx| {
                    if submitted.replace(true) {
                        return true;
                    }
                    owner.write_force_remove(
                        repository_path.as_deref(),
                        command.as_ref().clone(),
                        window,
                        cx,
                    );
                    true
                })
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    use gitturtle_core::{GitRepository, test_fixture::init_fixture_repo};

    fn git(path: &std::path::Path, args: &[&str]) {
        let output = std::process::Command::new("git")
            .current_dir(path)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn force_review_distinguishes_preserved_branch_from_detached_commit() {
        let dir = tempfile::tempdir().unwrap();
        let main = dir.path().join("main");
        init_fixture_repo(&main).unwrap();
        git(&main, &["config", "user.name", "GitTurtle Test"]);
        git(&main, &["config", "user.email", "test@example.invalid"]);
        std::fs::write(main.join("tracked.txt"), "initial\n").unwrap();
        git(&main, &["add", "tracked.txt"]);
        git(&main, &["commit", "-m", "Initial commit"]);
        let second_path = dir.path().join("second");
        git(
            &main,
            &[
                "worktree",
                "add",
                "--quiet",
                "-b",
                "second",
                second_path.to_str().unwrap(),
            ],
        );
        let repo = GitRepository::open(&main).unwrap();
        let second = repo
            .worktrees()
            .unwrap()
            .into_iter()
            .find(|tree| tree.branch.as_deref() == Some("second"))
            .unwrap();
        let mut details = repo.worktree_details(&second).unwrap();
        let text = kept_history(&details);
        assert!(text.contains("Branch ‘second’"), "{text}");
        assert!(
            text.contains("stays available to check out again"),
            "{text}"
        );
        details.tree.branch = None;
        let text = kept_history(&details);
        assert!(text.contains("Create a branch or tag first"), "{text}");
        assert!(text.contains("not a permanent backup"), "{text}");
    }
}
