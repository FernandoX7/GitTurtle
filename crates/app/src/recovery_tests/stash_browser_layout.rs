use super::*;
use ::core::prelude::v1::test;

/// A merge's "Parent n" choices are equal, so the mainline dialog fills
/// none of them, and its Cancel, which only dismisses it, is bordered in
/// the dialog's edge (`tags::dialog_dismiss_footer`), in the bounds a
/// filled Cancel takes in the same dialog, at 13 and 18 pt, in Midnight
/// and Daylight. The dialog filled Cancel as though dismissing were the
/// merge's default.
#[gpui::test]
async fn the_mainline_dialog_fills_no_choice_and_borders_cancel(cx: &mut gpui_kit::TestAppContext) {
    use crate::tags::tests::{draw, tagged_repository, window};
    use crate::views::tests::{painted_edges, painted_fills};
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    let (app, cx) = window(cx, &repo);
    cx.simulate_resize(size(px(1000.), px(680.)));
    draw(cx);
    let merge = Arc::new(CommitTarget {
        oid: "1".repeat(40),
        subject: "Merge branch".into(),
        parents: vec!["2".repeat(40), "3".repeat(40)],
    });
    const CANCEL: &str = "dialog-ok: Cancel";
    let cancel = |cx: &mut VisualTestContext| cx.debug_bounds(CANCEL).expect("Cancel");
    let mut failures = Vec::new();
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        for theme in [
            appearance::ThemeChoice::Midnight,
            appearance::ThemeChoice::Daylight,
        ] {
            let palette = theme.palette();
            cx.update(|window, cx| palette.apply(palette.is_light(), Some(window), cx));
            let at = format!("{} at {text} pt", theme.label());
            let accent = gpui_kit::Background::from(gpui_kit::Hsla::from(rgb(palette.accent)));
            // The same dialog's frame with the filled Cancel it had.
            cx.update(|window, cx| {
                window.open_alert_dialog(cx, |dialog, window, _| {
                    dialog
                        .title("Choose the mainline parent")
                        .width(appearance::dialog_width(px(560.), window))
                        .footer(crate::tags::dialog_footer("Cancel", None))
                })
            });
            draw(cx);
            assert!(
                painted_fills(cx, CANCEL).contains(&accent),
                "{at}: the reference Cancel is filled"
            );
            let filled = cancel(cx);
            cx.update(|window, cx| window.close_dialog(cx));
            draw(cx);

            let merge = merge.clone();
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.choose_commit_recovery(RecoveryKind::Revert, merge, window, cx)
                })
            });
            draw(cx);
            draw(cx);
            for parent in ["recovery-mainline-0", "recovery-mainline-1"] {
                let fills = painted_fills(cx, parent);
                if fills.contains(&accent) {
                    failures.push(format!("{at}: {parent} is filled: {fills:?}"));
                }
            }
            let fills = painted_fills(cx, CANCEL);
            if fills.contains(&accent) {
                failures.push(format!("{at}: Cancel is filled: {fills:?}"));
            }
            let edges = painted_edges(cx, CANCEL);
            if edges != [gpui_kit::Hsla::from(rgb(palette.dialog_edge()))] {
                failures.push(format!("{at}: Cancel's edges {edges:?}"));
            }
            // The two dialogs' bodies differ, so only their footers'
            // vertical places do.
            let bordered = cancel(cx);
            if bordered.size != filled.size || bordered.left() != filled.left() {
                failures.push(format!(
                    "{at}: Cancel {bordered:?}, where the filled one was {filled:?}"
                ));
            }
            cx.update(|window, cx| window.close_dialog(cx));
            draw(cx);
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Stacked in a 461 × 490 window, the Stashes dialog's saved-work list
/// shows its first stash whole at 13 and 18 pt: its unscaled height left
/// the list 35.6 px at 18 pt, short of an 80 px row. Every line the
/// dialog draws lies whole inside its clip, and inside its pane, the
/// list's or the detail's, where the browser holds it, and the detail's
/// prompt is one whole line: at 18 pt the dialog's scrolling body cut
/// "Choose a stash… / unstaged and untracked files." mid-line, as the
/// browser asked for more height than the dialog's cap left it, and at
/// 13 pt the prompt left "files." alone on its last line.
#[gpui::test]
async fn a_narrow_stash_list_keeps_its_first_row_whole(cx: &mut gpui_kit::TestAppContext) {
    use crate::empty_state::tests::{marked_runs, text_mark};
    use crate::views::tests::{draw, fixture_git, history_script, styled_history_window};
    let (_fixture, app, cx) = styled_history_window(cx, history_script(1, 1).as_bytes(), |root| {
        root.text_bg(text_mark())
    })
    .await;
    let root = app.read_with(cx, |app, _| app.path.clone().unwrap());
    fixture_git(&root, &["config", "user.name", "Stash Fixture"]);
    fixture_git(&root, &["config", "user.email", "stash@example.invalid"]);
    std::fs::write(root.join("notes.txt"), "edited\n").unwrap();
    fixture_git(&root, &["stash", "push", "-m", "kept for later"]);
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_stashes(window, cx)));
    landed(&app, cx, "saved-stash-row-0");
    cx.executor()
        .advance_clock(*gpui_kit::component::dialog::ANIMATION_DURATION);
    draw(cx);
    for interface in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(interface, 12, window, cx));
        cx.simulate_resize(size(px(461.), px(490.)));
        draw(cx);
        let at = format!("{interface} pt in 461 × 490");
        let list = cx.debug_bounds("stash-list").expect("the saved-work list");
        let row = cx
            .debug_bounds("saved-stash-row-0")
            .expect("the saved stash's row");
        let slack = px(0.5);
        let inside = |inner: Bounds<Pixels>, outer: Bounds<Pixels>| {
            inner.left() >= outer.left() - slack
                && inner.right() <= outer.right() + slack
                && inner.top() >= outer.top() - slack
                && inner.bottom() <= outer.bottom() + slack
        };
        assert!(
            row.top() >= list.top() - slack && row.bottom() <= list.bottom() + slack,
            "{at}: the row {row:?} is cut by the list {list:?}"
        );
        let [browser, panel, detail, prompt] = [
            "stash-browser",
            "stash-list-panel",
            "stash-detail",
            "stash-detail-placeholder",
        ]
        .map(|name| {
            cx.debug_bounds(name)
                .unwrap_or_else(|| panic!("{at}: no {name}"))
        });
        let viewport = cx.update(|window, _| window.viewport_size());
        let runs = marked_runs(cx, Bounds::new(Point::default(), viewport));
        for run in &runs {
            assert!(
                !run.cut,
                "{at}: the line {:?} crosses its clip {:?}",
                run.drawn, run.clip
            );
            assert!(
                !browser.contains(&run.drawn.center())
                    || inside(run.drawn, panel)
                    || inside(run.drawn, detail),
                "{at}: the line {:?} leaves its pane, the list {panel:?} or the detail {detail:?}",
                run.drawn
            );
        }
        // The browser ends above the dialog's last line, Close in its
        // footer, rather than past the fold of a body that scrolls it.
        let footer = runs
            .iter()
            .map(|run| run.drawn)
            .max_by(|a, b| a.top().partial_cmp(&b.top()).unwrap())
            .unwrap();
        assert!(
            browser.bottom() <= footer.top(),
            "{at}: the browser {browser:?} ends past the footer's line {footer:?}"
        );
        let lines = runs
            .iter()
            .filter(|run| prompt.contains(&run.drawn.center()))
            .count();
        assert!(
            lines == 1 && inside(prompt, detail),
            "{at}: the prompt {prompt:?} is {lines} drawn lines in the detail {detail:?}"
        );
    }
}
