use super::super::*;
use super::helpers::*;
use core::prelude::v1::test;

/// Reopened from the header's Pull requests, by a click or by the keyboard, at 13 and
/// 18 pt, the panel gives focus back to the control that held it as Escape closed it where
/// a frame draws that control inside the body's view, revealed whole, and otherwise to the
/// shown section's first stop, revealed whole: in a 461 × 490 window Files' patch, which
/// Tab had moved onto, takes focus back whole, and in a 461 × 360 one Files' changed-file
/// list, focused with the body scrolled past it, is shown whole as it takes focus, each
/// with its ring after a click as after the keyboard. The panel gave focus to the
/// changed-file list wherever the body had last scrolled it, above the body's top at both
/// sizes after a click, drawn nowhere in view, and Tab went on to Changes below it
/// (QA-106d); reopened by a click, it gave the patch back with no ring.
#[gpui::test]
async fn reopening_focuses_only_what_the_body_shows_whole(cx: &mut TestAppContext) {
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let captured = pull.capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let files = Client(UiTransport::Fixture { moved: false })
        .files(&captured, 1, &OperationControl::default())
        .unwrap()
        .items;
    let (list, patch, scroll) = panel.read_with(cx, |panel, _| {
        (
            panel.review.file_focus.clone(),
            panel.review.line_focus.clone(),
            panel.review.body_scroll.clone(),
        )
    });
    let room = cx.update(|_, cx| appearance::button_ring_room(cx));
    let frames = |cx: &mut VisualTestContext| {
        for _ in 0..4 {
            crate::width_walk::frame(cx);
        }
    };
    let focused = |cx: &mut VisualTestContext, focus: &FocusHandle| {
        cx.update(|window, _| focus.is_focused(window))
    };
    // Whether `selector` lies whole inside the body with its ring's room.
    let whole = |cx: &mut VisualTestContext, selector: &'static str| {
        let body = cx.debug_bounds("github-panel").expect("the body");
        let shown = cx.debug_bounds(selector).expect(selector);
        let whole = shown.top() - room >= body.top() - px(0.5)
            && shown.bottom() + room <= body.bottom() + px(0.5);
        (whole, format!("{shown:?} in the body {body:?}"))
    };
    for interface in [13, 18] {
        for keyboard in [false, true] {
            let at = format!(
                "{interface} pt, reopened by {}",
                if keyboard { "the keyboard" } else { "a click" }
            );
            // Escape closes the panel, and the header's Pull requests opens it again: Return
            // on the button, which Escape gave focus back to, or a click on it.
            let reopen = async |cx: &mut VisualTestContext| {
                escape(cx);
                assert!(
                    !cx.update(|window, cx| window.has_active_dialog(cx)),
                    "{at}: Escape closes the panel"
                );
                let header =
                    cx.update(|window, cx| app.read(cx).pull_requests_focus.is_focused(window));
                if keyboard {
                    // Return goes down and comes up: outside a dialog, GPUI presses the
                    // focused Button as the key comes up.
                    let keystroke = gpui::Keystroke::parse("enter").unwrap();
                    cx.simulate_event(gpui::KeyDownEvent {
                        keystroke: keystroke.clone(),
                        is_held: false,
                        prefer_character_input: false,
                    });
                    cx.simulate_event(gpui::KeyUpEvent { keystroke });
                } else {
                    crate::copy_feedback::tests::click(cx, "pull-requests");
                }
                settle_panel(&app, cx).await;
                assert!(
                    cx.update(|window, cx| window.has_active_dialog(cx)),
                    "{at}: the header's Pull requests opens the panel (focused: {header})"
                );
                frames(cx);
            };
            crate::focus_ring::sweep::interface_size(cx, interface);
            cx.simulate_resize(size(px(461.), px(490.)));
            cx.update(|window, cx| {
                panel.update(cx, |panel, cx| {
                    panel.pull = Some(pull.clone());
                    panel.review.show_list = false;
                    panel.review.section = Section::Files;
                    panel.review.files = files.clone();
                    panel.review.selected_file = None;
                    panel.select_review_file(1, window, cx);
                })
            });
            settle_panel(&app, cx).await;
            frames(cx);

            // Tab from the changed-file list onto the patch, which the body shows whole.
            for _ in 0..12 {
                if focused(cx, &patch) {
                    break;
                }
                cx.simulate_keystrokes("tab");
                frames(cx);
            }
            assert!(focused(cx, &patch), "{at}: Tab reaches the patch");
            let (shown, place) = whole(cx, "github-patch");
            assert!(shown, "{at}: Tab shows the patch whole: {place}");
            reopen(cx).await;
            assert!(
                focused(cx, &patch),
                "{at}: the patch, whole in view as the panel closed, takes focus back"
            );
            let (shown, place) = whole(cx, "github-patch");
            assert!(shown, "{at}: the patch is whole: {place}");
            // Its ring, the accent outline it lays over its rows inside its own edge.
            let pane = cx.debug_bounds("github-patch").expect("the patch");
            let accent = cx.update(|_, cx| Hsla::from(rgb(palette(cx).accent)));
            let ring = quads(cx).into_iter().any(|(bounds, quad)| {
                quad.border_color == accent
                    && [
                        (bounds.left(), pane.left()),
                        (bounds.top(), pane.top()),
                        (bounds.right(), pane.right()),
                        (bounds.bottom(), pane.bottom()),
                    ]
                    .into_iter()
                    .all(|(a, b)| (a - b).abs() <= px(1.01))
            });
            assert!(
                ring,
                "{at}: the patch draws its ring, reopened by a click as by the keyboard"
            );

            // The changed-file list, focused with the body scrolled past it, in a window
            // short enough for the body to scroll it out of view.
            cx.simulate_resize(size(px(461.), px(360.)));
            cx.update(|window, cx| window.focus(&list, cx));
            frames(cx);
            let (body, shown) = (
                cx.debug_bounds("github-panel").expect("the body"),
                cx.debug_bounds("github-file-focus").expect("the list"),
            );
            let offset = scroll.offset().y - (shown.bottom() - body.top());
            assert!(
                -offset <= scroll.max_offset().y,
                "{at}: the body can scroll the list out of view"
            );
            scroll.set_offset(point(px(0.), offset));
            frames(cx);
            let shown = cx.debug_bounds("github-file-focus").expect("the list");
            assert!(
                focused(cx, &list) && shown.bottom() <= body.top() + px(0.5),
                "{at}: the focused list {shown:?} lies above the body {body:?}"
            );
            reopen(cx).await;
            assert!(
                focused(cx, &list),
                "{at}: Files' first stop, the changed-file list, takes focus"
            );
            let (shown, place) = whole(cx, "github-file-focus");
            assert!(shown, "{at}: the list is whole: {place}");
            assert!(
                outlined(cx, "github-file-focus"),
                "{at}: the list draws its ring, reopened by a click as by the keyboard"
            );
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Opened for the first time by a click on the header's Pull requests, at 13 and 18 pt, the
/// panel marks the window's keyboard ring on the focus it lands on, its destination field,
/// whose ring is drawn whole, as a reopen does and as Settings opens: a pane focus then
/// moves onto before the next pointer press draws its ring. A first open by a click left
/// the window's ring unmarked.
#[gpui::test]
async fn a_first_open_by_a_click_marks_the_ring_on_its_focus(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = crate::views::tests::styled_history_window(
        cx,
        b"commit refs/heads/main\ncommitter Fixture <fixture@example.invalid> 1700000000 +0000\ndata 13\nfixture notes\nM 100644 inline notes.txt\ndata 6\nnotes\n\ndone\n",
        |root| root,
    )
    .await;
    crate::focus_ring::sweep::prepare(&app, cx);
    cx.simulate_resize(size(px(1480.), px(973.)));
    let accent = cx.update(|_, cx| Hsla::from(rgb(palette(cx).accent)));
    for interface in [13, 18] {
        let at = format!("{interface} pt");
        crate::focus_ring::sweep::interface_size(cx, interface);
        cx.update(|_, cx| cx.default_global::<WarmPanels>().0.clear());
        crate::copy_feedback::tests::click(cx, "pull-requests");
        settle_panel(&app, cx).await;
        for _ in 0..3 {
            crate::width_walk::frame(cx);
        }
        assert!(
            cx.update(|window, cx| window.has_active_dialog(cx)),
            "{at}: a click on the header's Pull requests opens the panel"
        );
        let (focused, marked) = cx.update(|window, cx| {
            let focused = window.focused(cx).expect("the panel takes focus");
            let marked = app.read(cx).focus_ring.shows(&focused);
            (focused, marked)
        });
        assert!(
            marked,
            "{at}: the window's ring is on the focus the panel opens with"
        );
        let field = cx.debug_bounds("github-destination").expect("the field");
        let ring = crate::focus_ring::painted_outlines(cx, accent)
            .into_iter()
            .any(|ring| ring.whole && ring.bounds.contains(&field.center()));
        assert!(
            ring,
            "{at}: the destination field {field:?} draws its ring whole"
        );
        escape(cx);
        let destination = cx.update(|_, cx| {
            let warm = cx.default_global::<WarmPanels>();
            let panel = warm.0.last().expect("the closed panel").panel.clone();
            panel.read(cx).destination.read(cx).focus_handle(cx)
        });
        assert!(
            focused == destination,
            "{at}: the panel opens with focus on its destination field"
        );
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A reply to a conversation confirmed for sending, its destination naming every node ID
/// its target has, after the fixture PR's full head and base commit IDs, and its text
/// `lines` lines long, ending "The reply's last line.".
fn confirmed_long_reply(lines: usize) -> Confirmation {
    let repository = Repository::parse("gitturtle-fixture/native-review").unwrap();
    let target = CapturedThread {
        pull: github::review::fixture_pull(false).capture(repository),
        account: "offline-reviewer".into(),
        account_id: "U_kgDOAccountNode0123456789".into(),
        repository_id: "R_kgDORepositoryNode0123456789".into(),
        pull_id: "PR_kwDOPullRequestNode0123456789".into(),
        thread_id: "PRRT_kwDOReviewThreadNode0123456789".into(),
        path: "src/deeply/nested/module/with/a/long/path/review.rs".into(),
        root_comment_id: Some("PRRC_kwDORootCommentNode0123456789".into()),
        original_commit_id: None,
    };
    let mut body: Vec<String> = (1..lines)
        .map(|line| format!("Line {line} of a reply long enough to run past the region."))
        .collect();
    body.push("The reply's last line.".into());
    Confirmation {
        account: target.account.clone(),
        action: Action::Reply {
            target,
            body: body.join("\n"),
        },
    }
}

/// Opens `confirmation` on the open PR's Review as Review submission… opens it, its region
/// focused, at `interface` pt in a `width` × `height` window.
fn open_confirmation(
    (panel, pull): (&Entity<Panel>, &PullRequest),
    confirmation: Confirmation,
    (interface, width, height): (u8, f32, f32),
    cx: &mut VisualTestContext,
) {
    crate::focus_ring::sweep::interface_size(cx, interface);
    cx.simulate_resize(size(px(width), px(height)));
    cx.executor().run_until_parked();
    // The frames the confirmation open before drew at the new size.
    let _ = conversations::CONFIRM_FRAMES.with(|frames| frames.take());
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.pull = Some(pull.clone());
            panel.review.show_list = false;
            panel.review.section = Section::Review;
            panel.confirm = Some(confirmation);
            panel.focus_confirmation(window, cx);
        })
    });
    cx.executor().run_until_parked();
}

/// The confirmation decides its form again only when what it was decided for changes
/// ([`conversations::ConfirmForm`]): with a long reply's region focused at 13 pt in a
/// 1,480 × 973 window, more frames, the keys that scroll the region and a window made only
/// shorter decide nothing; a narrower window, a larger text size and Send's other label each
/// decide it once; and a frame that keeps the form allocates nothing for it.
#[gpui::test]
async fn the_confirmation_decides_its_form_only_when_its_width_size_or_text_changes(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let decided = || conversations::CONFIRM_FORMS_DECIDED.with(std::cell::Cell::get);
    let frames = |cx: &mut VisualTestContext| {
        for _ in 0..4 {
            crate::width_walk::frame(cx);
        }
    };
    open_confirmation(
        (&panel, &pull),
        confirmed_long_reply(60),
        (13, 1480., 973.),
        cx,
    );
    frames(cx);
    let opened = decided();
    assert!(opened > 0, "the confirmation decides its form as it opens");
    frames(cx);
    cx.simulate_keystrokes("down");
    frames(cx);
    cx.simulate_keystrokes("pagedown");
    frames(cx);
    assert_eq!(
        decided(),
        opened,
        "frames and the region's keys decide nothing"
    );
    cx.simulate_resize(size(px(1480.), px(700.)));
    cx.executor().run_until_parked();
    frames(cx);
    assert_eq!(
        decided(),
        opened,
        "a window made only shorter decides nothing"
    );
    cx.simulate_resize(size(px(461.), px(700.)));
    cx.executor().run_until_parked();
    frames(cx);
    assert_eq!(decided(), opened + 1, "a narrower window decides it once");
    crate::focus_ring::sweep::interface_size(cx, 18);
    frames(cx);
    assert_eq!(decided(), opened + 2, "a larger text size decides it once");
    cx.update(|_, cx| {
        panel.update(cx, |panel, cx| {
            panel.review.fixture = false;
            cx.notify();
        })
    });
    cx.executor().run_until_parked();
    frames(cx);
    assert_eq!(decided(), opened + 3, "Send's other label decides it once");
    let allocated = cx.update(|window, cx| {
        let style = window.text_style();
        let panel = panel.read(cx);
        let before = crate::test_support::allocations();
        let _ =
            panel
                .conversations
                .confirm_form(&style, "Send to GitHub", [None; 3], None, window, cx);
        crate::test_support::allocations() - before
    });
    assert_eq!(
        allocated, 0,
        "a frame that keeps the form allocates nothing for it"
    );
    assert_eq!(decided(), opened + 3, "nor decides it again");
    cx.update(|_, cx| {
        panel.update(cx, |panel, _| {
            panel.review.fixture = true;
            panel.confirm = None;
        })
    });
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}
