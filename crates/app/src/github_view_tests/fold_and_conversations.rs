use super::super::*;
use super::helpers::*;
use core::prelude::v1::test;

/// The local draft status ends a PR's section tabs' last line, centred on it, one line
/// that ends at the panel's label inset whatever its length, elided in its middle where
/// the tabs leave less room than it needs, its whole text its accessible name: it never
/// takes a line of its own, so the tabs and the conversation below them stay where they
/// were as it appears, changes or clears. At 13 and 18 pt in a 1480 × 980, a 1000 × 700
/// and a 461 × 490 window, with no status, "Saving local draft…", as Reply says, "Draft
/// saved locally", the failed save's status and the unsaved draft's longer one: at 461 px
/// "Saving local draft…" once took a line below the tabs and moved the rows under them
/// 39 px.
#[gpui::test]
async fn the_draft_status_stays_on_the_tabs_line(cx: &mut TestAppContext) {
    use crate::tags::tests::{draw, hovered_tooltips};
    // Every text run the window draws is marked (`width_walk::text_mark`).
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    let mark = gpui_kit::Background::from(crate::width_walk::text_mark());
    // Where the status's text is drawn inside its box `shown`.
    let drawn_text = |cx: &mut VisualTestContext, shown: Bounds<Pixels>| {
        cx.update(|window, _| {
            let scale = window.scale_factor();
            let logical = |value: gpui_kit::ScaledPixels| px(value.0 / scale);
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| quad.background == mark)
                .map(|quad| {
                    Bounds::new(
                        point(logical(quad.bounds.origin.x), logical(quad.bounds.origin.y)),
                        size(
                            logical(quad.bounds.size.width),
                            logical(quad.bounds.size.height),
                        ),
                    )
                })
                // The runs on its line, not a taller one overlapping it.
                .filter(|run| {
                    shown.contains(&run.center())
                        && run.top() >= shown.top() - px(0.5)
                        && run.bottom() <= shown.bottom() + px(0.5)
                })
                .reduce(|a, b| a.union(&b))
        })
    };
    cx.update(|_, cx| {
        panel.update(cx, |panel, cx| {
            panel.pull = Some(pull);
            panel.review.section = Section::Overview;
            panel.review.show_list = false;
            cx.notify();
        })
    });
    settle_panel(&app, cx).await;
    let saving = "Saving local draft…";
    let saved = "Draft saved locally";
    let failed = "Draft save failed — keep this window open or copy the text";
    let unsaved = DraftIssue::Selection.save_message();
    // Whether some layout elided a status, hovered one it elided in view, and named one.
    let mut elided = false;
    let mut tipped = false;
    #[cfg_attr(not(target_os = "linux"), expect(unused_mut))]
    let mut named_elided = cfg!(not(target_os = "linux"));
    for (interface, width, height) in [
        (13, 1480., 980.),
        (18, 1480., 980.),
        (13, 1000., 700.),
        (18, 1000., 700.),
        (13, 461., 490.),
        (18, 461., 490.),
    ] {
        cx.update(|window, cx| appearance::apply_text_sizes(interface, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        let mut placed = None;
        for status in ["", saving, saved, failed, unsaved, ""] {
            cx.update(|_, cx| {
                panel.update(cx, |panel, cx| {
                    panel.save_status = status.into();
                    cx.notify();
                })
            });
            draw(cx);
            let at = format!("{interface} pt in {width} × {height}, {status:?}");
            let bounds = |cx: &mut VisualTestContext, selector: &'static str| {
                cx.debug_bounds(selector)
                    .unwrap_or_else(|| panic!("{at}: {selector}"))
            };
            let edge = bounds(cx, "github-panel-content");
            let row = ["github-section-0", "github-section-1", "github-section-2"]
                .map(|selector| bounds(cx, selector));
            let below = bounds(cx, "github-captured-identities");
            // The tabs and the conversation stay where no status leaves them in the
            // panel, which the dialog places.
            let drawn = (
                row.map(|tab| tab.origin - edge.origin),
                below.origin - edge.origin,
            );
            assert_eq!(
                *placed.get_or_insert(drawn),
                drawn,
                "{at}: the tabs or the rows below them moved"
            );
            if status.is_empty() {
                continue;
            }
            let shown = bounds(cx, "github-local-save");
            let (line, whole) = cx.update(|window, _| {
                let size = appearance::ui_text(12.);
                (
                    window
                        .text_style()
                        .line_height
                        .to_pixels(size.into(), window.rem_size()),
                    crate::views::shaped_width(
                        status,
                        size,
                        window.text_style().font_weight,
                        window,
                    ),
                )
            });
            // On the last tab's line, centred on it, one line ending where the Buttons at
            // the panel's right edge end their labels, and elided where it is narrower
            // than its text.
            let slack = px(0.5);
            let end = edge.right() - text_inset();
            let last = row[2];
            assert!(
                shown.left() >= last.right()
                    && (shown.right() - end).abs() < slack
                    && shown.size.height <= line + slack
                    && (shown.center().y - last.center().y).abs() < slack,
                "{at}: {shown:?} ({whole:?} as one line) beside {last:?}, ending at {end:?}"
            );
            let cut = shown.size.width + slack < whole;
            elided |= cut;
            // The drawn text itself ends there, a whole status's text as wide as it is, an
            // elided one's inside the box and narrower; the box ends in the ellipsis's
            // pixel of slack (`views::ellipsis_middle`) after the text's width rounded up
            // to a whole pixel, so a whole text ends at most 2 px before the inset.
            let body = bounds(cx, "github-panel");
            let shows = shown.bottom() <= body.bottom();
            let text = drawn_text(cx, shown);
            assert_eq!(
                text.is_some(),
                shows,
                "{at}: the status draws its text in {shown:?} where the body {body:?} shows it"
            );
            if let Some(text) = text {
                assert!(
                    if cut {
                        text.left() >= shown.left() - slack
                            && text.right() <= end + slack
                            && text.size.width < whole
                    } else {
                        text.right() <= end
                            && end - text.right() <= px(2.) + slack
                            && (text.size.width - whole).abs() <= px(1.)
                    },
                    "{at}: the status's text {text:?} ({whole:?} whole) ends at {end:?} in its \
                 box {shown:?}"
                );
            }
            // Hovering an elided status in view shows its whole text in its tooltip.
            if cut && !tipped && shows {
                review::SAVE_STATUS_TOOLTIP.with(|shown| shown.borrow_mut().take());
                assert_eq!(
                    hovered_tooltips(cx, "github-local-save"),
                    1,
                    "{at}: hovering the elided status shows a tooltip"
                );
                assert_eq!(
                    review::SAVE_STATUS_TOOLTIP
                        .with(|shown| shown.borrow_mut().take())
                        .as_deref(),
                    Some(status),
                    "{at}: the tooltip shows the status's whole text"
                );
                tipped = true;
            }
            // Where the body shows it, an assistive technology reaches its whole text.
            #[cfg(target_os = "linux")]
            if shows {
                use crate::native_accessibility::atspi_state_tests::{next_frame, reached};
                assert!(
                    reached(next_frame(cx))
                        .iter()
                        .any(|found| found.name == status),
                    "{at}: the status's whole text is its accessible name"
                );
                named_elided |= cut;
            }
        }
    }
    assert!(
        elided && tipped && named_elided,
        "a narrow window elides a long status, its tooltip and its name whole in view"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    cx.update(|window, cx| window.close_dialog(cx));
}

/// The panel's body cues what lies below its fold with the shared always-visible
/// scrollbar (`tags::ScrollCue`) only while it overflows: a PR's Files in a 1000 × 680
/// window overflow at 13 and 18 pt, and the thumb follows the body's offset in a gutter
/// clear of the rings of the controls at its right. The PR list with none loaded in a
/// 1480 × 1200 window fits: the body draws no scrollbar. Either way the content keeps
/// that gutter, the track and the ring's room, so nothing it holds moves as it comes to
/// overflow or to fit.
#[gpui::test]
async fn the_panel_cues_its_fold_only_while_its_body_overflows(cx: &mut TestAppContext) {
    use crate::tags::tests::{assert_scroll_cue, draw, set_interface_text_size};
    let (_fixture, app, cx) = repository_window(cx);
    // The dialog opens at rest, so the thumb is read where the track was measured.
    cx.update(|_, cx| {
        appearance::ThemeChoice::Midnight.apply(None, cx);
        cx.set_reduce_motion(true);
    });
    let repo = cx.read(|cx| app.read(cx).repository.clone().unwrap());
    let panel = cx.update(|window, cx| {
        cx.new(|cx| {
            Panel::new(
                std::rc::Rc::new(crate::github_view::AppGithubHost::new(&app, cx)),
                repo,
                "main".into(),
                window,
                cx,
            )
        })
    });
    app.read_with(cx, |app, _| app.operations.drain());
    cx.run_until_parked();
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| panel.close(window, cx));
        app.update(cx, |app, cx| app.open_github(window, cx));
    });
    settle_panel(&app, cx).await;
    let room = cx.update(|_, cx| appearance::button_ring_room(cx));
    let scroll = cx.read(|cx| panel.read(cx).review.body_scroll.clone());
    cx.simulate_resize(size(px(1480.), px(1200.)));
    draw(cx);
    // The content keeps the ring's room on its left and the gutter on its right.
    let gutter = crate::tags::ScrollCue::gutter();
    let keeps_gutter = |cx: &mut VisualTestContext| {
        let (body, content) = (
            cx.debug_bounds("github-panel").expect("the body"),
            cx.debug_bounds("github-panel-content")
                .expect("its content"),
        );
        (body.right() - room - gutter - content.right()).abs() < px(0.01)
            && (content.left() - (body.left() + room)).abs() < px(0.01)
    };
    for interface in [13, 18] {
        set_interface_text_size(cx, &app, interface);
        assert!(
            scroll.max_offset().y == px(0.) && cx.debug_bounds("github-panel-scrollbar").is_none(),
            "at {interface} pt the PR list fits the body, which draws no scrollbar"
        );
        assert!(
            keeps_gutter(cx),
            "at {interface} pt the fitting body's content keeps the gutter"
        );
    }
    set_interface_text_size(cx, &app, appearance::DEFAULT_INTERFACE_TEXT_SIZE);

    let pull = github::review::fixture_pull(false);
    let captured = pull.capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let files = Client(UiTransport::Fixture { moved: false })
        .files(&captured, 1, &OperationControl::default())
        .unwrap()
        .items;
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.rows = vec![pull.clone()];
            panel.pull = Some(pull);
            panel.review.files = files;
            panel.review.section = Section::Files;
            panel.review.show_list = false;
            panel.select_review_file(0, window, cx);
        })
    });
    settle_panel(&app, cx).await;
    cx.simulate_resize(size(px(1000.), px(680.)));
    draw(cx);
    let controls = [
        "github-panel-content",
        "github-inline-start",
        "github-account-options",
    ];
    assert_scroll_cue(cx, &app, &scroll, "github-panel", room, &controls);
    // Overflowing, the content keeps the same gutter, the track now drawn in it, and the
    // ring's room on its left.
    assert!(
        keeps_gutter(cx),
        "the overflowing body's content keeps the ring's room and the gutter {gutter:?}"
    );
    cx.update(|window, cx| window.close_dialog(cx));
}
