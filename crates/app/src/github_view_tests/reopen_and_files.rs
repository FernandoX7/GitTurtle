use super::super::*;
use super::helpers::Surface;
use super::helpers::*;
use core::prelude::v1::test;
use std::cell::RefCell;

/// Files reports each of its rows as a line of the body, at 13 and 18 pt in a 461 × 490
/// window, so no reveal of the body stops with a row cut at either edge: in Changes, each
/// row of the changed-file list and of the patch that its list shows whole, and in Source,
/// each row of the editor its clip shows whole, the rows below the body's foot that a
/// reveal can bring into view among them. They reported no lines, and the body's reveals
/// took them for room between lines, where either edge could stop (FU18-E's review).
#[gpui::test]
async fn files_rows_are_lines_of_the_body(cx: &mut TestAppContext) {
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let captured = pull.capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let files = Client(UiTransport::Fixture { moved: false })
        .files(&captured, 1, &OperationControl::default())
        .unwrap()
        .items;
    let file_rows: Vec<&'static str> = (0..files.len())
        .map(|index| &*format!("github-file-row-{index}").leak())
        .collect();
    let patch_rows: Vec<&'static str> = (0..64)
        .map(|index| &*format!("github-patch-line-{index}").leak())
        .collect();
    let scroll = cx.read(|cx| panel.read(cx).review.body_scroll.clone());
    let slack = px(0.5);
    for interface in [13, 18] {
        for mode in [0, 1] {
            let at = format!("mode {mode} at {interface} pt in 461 × 490");
            crate::focus_ring::sweep::interface_size(cx, interface);
            cx.simulate_resize(size(px(461.), px(490.)));
            let (pull, files) = (pull.clone(), files.clone());
            cx.update(|window, cx| {
                panel.update(cx, |panel, cx| {
                    panel.pull = Some(pull);
                    panel.review.show_list = false;
                    panel.review.section = Section::Files;
                    panel.review.files = files;
                    panel.review.selected_file = None;
                    panel.select_review_file(0, window, cx);
                })
            });
            settle_panel(&app, cx).await;
            if mode == 1 {
                cx.update(|window, cx| {
                    panel.update(cx, |panel, cx| panel.review_source(1, window, cx))
                });
                settle_panel(&app, cx).await;
            }
            for _ in 0..3 {
                crate::width_walk::frame(cx);
            }
            // The file column's top at the body's top, its rows in view and below.
            let body = cx.debug_bounds("github-panel").expect("the body");
            let list = cx.debug_bounds("github-file-focus").expect("the file list");
            let offset = (scroll.offset().y - (list.top() - body.top()))
                .clamp(-scroll.max_offset().y, px(0.));
            scroll.set_offset(point(px(0.), offset));
            for _ in 0..3 {
                crate::width_walk::frame(cx);
            }
            // Each row whole in the viewport of its list or the clip of Source's text.
            let whole_in = |row: Bounds<Pixels>, view: Option<Bounds<Pixels>>| {
                view.is_some_and(|view| {
                    row.top() >= view.top() - slack && row.bottom() <= view.bottom() + slack
                })
            };
            let viewport = cx.debug_bounds("github-file-rows");
            let mut rows = Vec::new();
            for selector in &file_rows {
                if let Some(row) = cx.debug_bounds(selector)
                    && whole_in(row, viewport)
                {
                    rows.push((selector.to_string(), row.top(), row.bottom()));
                }
            }
            let listed = rows.len();
            // At 18 pt a file's row is 75 px tall, and the list, at most half the body,
            // shows one of them whole ([`files_fits_a_narrow_body`]); at 13 pt, several.
            let least = if interface == 18 { 1 } else { 2 };
            assert!(
                listed >= least,
                "{at}: the file list shows its rows: {rows:?}"
            );
            let clip = if mode == 1 {
                let clip = cx.debug_bounds("github-source-text");
                let (view, text, line) = cx.read(|cx| {
                    let source = panel.read(cx).review.source.clone().expect("Source");
                    let source = source.read(cx);
                    (
                        source.input_bounds(),
                        source.text_bounds(),
                        source.line_height(),
                    )
                });
                let (Some(text), Some(line)) = (text, line) else {
                    panic!("{at}: Source has painted");
                };
                let mut top = text.top();
                while top < view.bottom() {
                    let row = Bounds::from_corners(
                        point(view.left(), top.max(view.top())),
                        point(view.right(), (top + line).min(view.bottom())),
                    );
                    if row.bottom() > row.top() && whole_in(row, clip) {
                        rows.push((format!("Source row at {top:?}"), row.top(), row.bottom()));
                    }
                    top += line;
                }
                clip
            } else {
                let clip = cx.debug_bounds("github-patch-rows");
                for selector in &patch_rows {
                    if let Some(row) = cx.debug_bounds(selector)
                        && whole_in(row, clip)
                    {
                        rows.push((selector.to_string(), row.top(), row.bottom()));
                    }
                }
                clip
            };
            // The file's content shows five lines at least, at 18 pt too, where the file
            // column's fixed 324 px once left it less than a row
            // ([`files_fits_a_narrow_body`]).
            assert!(
                rows.len() >= listed + 5,
                "{at}: the file's content shows its rows in {clip:?}: {rows:?}"
            );
            let lines = panel.read_with(cx, |panel, cx| panel.review.body_blocks.lines(cx));
            let missing: Vec<_> = rows
                .iter()
                .filter(|(_, top, bottom)| {
                    !lines.iter().any(|line| {
                        (line.0 - *top).abs() < px(0.01) && (line.1 - *bottom).abs() < px(0.01)
                    })
                })
                .map(|(name, top, bottom)| format!("{name} {top:?}..{bottom:?}"))
                .collect();
            assert_eq!(
                missing,
                Vec::<String>::new(),
                "{at}: each row Files shows is a line of the body"
            );
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Files fits a narrow body (decision, 2026-11-05), at 13, 17 and 18 pt in windows 430 to
/// 500 px wide, every 10 px, 490 px tall, in Changes and in Source: the changed-file list
/// stands above the file and takes at most half the body's height, its box with its ring's
/// room inside the body; the mode row, Changes, Source, Threads and Comment on selection,
/// wraps inside the body's width, each control's ring inside the body's right edge; and the
/// patch or Source shows at least five whole lines, with the list's top at the body's top
/// the two filling the body unless five lines need more. In a 1,480 × 800 window the file
/// stays beside the list, the boxes' feet level. Beside the list in every window, the mode
/// row ran past the body's right edge (its rings reached x 449.5 at 13 pt and 607 at 18 pt
/// in a 461 px window, the body's edge at 423), the list's 324 px box was taller than the
/// body, its ring's top cut, and at 18 pt the patch and Source had no height (FU18-F's
/// sweep).
#[gpui::test]
async fn files_fits_a_narrow_body(cx: &mut TestAppContext) {
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let captured = pull.capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let files = Client(UiTransport::Fixture { moved: false })
        .files(&captured, 1, &OperationControl::default())
        .unwrap()
        .items;
    let scroll = cx.read(|cx| panel.read(cx).review.body_scroll.clone());
    let room = cx.update(|_, cx| appearance::button_ring_room(cx));
    let slack = px(0.5);
    let controls = [
        "github-file-mode-0",
        "github-file-mode-1",
        "github-file-mode-2",
        "github-inline-start",
    ];
    let mut sizes: Vec<(u8, f32, f32)> = [13u8, 17, 18]
        .into_iter()
        .flat_map(|size| [430., 461., 500.].into_iter().map(move |w| (size, w, 490.)))
        .collect();
    sizes.extend([(13, 1480., 800.), (18, 1480., 800.)]);
    for (interface, width, height) in sizes {
        for mode in [0, 1] {
            let at = format!("mode {mode} at {interface} pt in {width} × {height}");
            crate::focus_ring::sweep::interface_size(cx, interface);
            cx.simulate_resize(size(px(width), px(height)));
            let (pull, files) = (pull.clone(), files.clone());
            cx.update(|window, cx| {
                panel.update(cx, |panel, cx| {
                    panel.pull = Some(pull);
                    panel.review.show_list = false;
                    panel.review.section = Section::Files;
                    panel.review.files = files;
                    panel.review.selected_file = None;
                    panel.select_review_file(0, window, cx);
                })
            });
            settle_panel(&app, cx).await;
            if mode == 1 {
                cx.update(|window, cx| {
                    panel.update(cx, |panel, cx| panel.review_source(1, window, cx))
                });
                settle_panel(&app, cx).await;
            }
            settled_frame(cx, &[], 3);
            // The list's top at the body's top, inside the ring's room.
            let body = cx.debug_bounds("github-panel").expect("the body");
            let list = cx.debug_bounds("github-file-focus").expect("the file list");
            let offset = (scroll.offset().y - (list.top() - body.top() - room))
                .clamp(-scroll.max_offset().y, px(0.));
            scroll.set_offset(point(px(0.), offset));
            settled_frame(cx, &[&scroll], 2);
            let body = cx.debug_bounds("github-panel").expect("the body");
            let list = cx.debug_bounds("github-file-focus").expect("the file list");
            let column = cx.debug_bounds("github-file-column").expect("the file");
            let (clip, line, name) = if mode == 1 {
                let line = cx.read(|cx| {
                    let source = panel.read(cx).review.source.clone().expect("Source");
                    source.read(cx).line_height().expect("Source has painted")
                });
                (
                    cx.debug_bounds("github-source-text"),
                    line,
                    "github-source-patch",
                )
            } else {
                let row = cx.debug_bounds("github-patch-line-0").expect("a patch row");
                (
                    cx.debug_bounds("github-patch-rows"),
                    row.size.height,
                    "github-patch",
                )
            };
            let clip = clip.expect("the file's text");
            let content = cx.debug_bounds(name).expect("the file's box");
            // The part a reveal of the file shows, which the reveal sweep reads
            // (`part_selector`): the file's title down to its box, inside its column. The
            // column's selector once replaced the part's, so the sweep never found it.
            let part = cx
                .debug_bounds(part_selector("file-content"))
                .unwrap_or_else(|| panic!("{at}: the file's part"));
            let title = cx
                .debug_bounds("github-file-title")
                .expect("the file's title");
            assert!(
                part.top() <= title.top() + slack
                    && part.bottom() >= content.bottom() - slack
                    && part.left() >= column.left() - slack
                    && part.right() <= column.right() + slack,
                "{at}: the file's part {part:?} holds its title {title:?} and its box \
                 {content:?} inside its column {column:?}"
            );
            assert!(
                clip.size.height >= line * 5. - slack,
                "{at}: the file's text {clip:?} shows five lines of {line:?}"
            );
            for control in controls {
                let bounds = cx.debug_bounds(control).expect("a mode control");
                assert!(
                    bounds.left() - room >= body.left() - slack
                        && bounds.right() + room <= body.right() + slack,
                    "{at}: {control} {bounds:?} with its ring's room lies inside the body \
                     {body:?}"
                );
            }
            if width > 1000. {
                assert!(
                    column.left() > list.right()
                        && (content.bottom() - list.bottom()).abs() <= slack,
                    "{at}: the file {column:?}, its box {content:?}, stands beside the list \
                     {list:?}, their feet level"
                );
                continue;
            }
            assert!(
                column.top() > list.bottom(),
                "{at}: the file {column:?} stands below the list {list:?}"
            );
            assert!(
                list.size.height <= body.size.height / 2. + slack
                    && list.top() >= body.top() + room - slack,
                "{at}: the list {list:?} takes at most half the body {body:?}, its ring's \
                 room inside it"
            );
            // The file's box takes the rest of the body, but five lines may need more.
            let five = clip.size.height < line * 6.;
            assert!(
                (content.bottom() - (body.bottom() - room)).abs() <= px(1.)
                    || (five && content.bottom() > body.bottom() - room),
                "{at}: the file's box {content:?} ends at the body's foot {body:?}, less \
                 the ring's room, or shows its five lines past it"
            );
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Files fits the body a conversation's pinned top line leaves it, at 13 and 18 pt in a
/// 461 × 490 window: with a reply open, which the section change keeps, and a notice on
/// the top line, which then stands above the body and takes its height, the stacked list
/// takes at most half the body drawn and the file's box ends at its foot, less the ring's
/// room, unless five lines need more. So it does with no file selected, as Files first
/// appears after a file page lands, the list taking half the body in the frames the change
/// draws, and a click on a file leaves the list as tall as it was; as the notice clears with
/// no file selected, the line gone, the list takes half the whole body in the frames that
/// change draws, where only Files' check of the height the line drew redraws it; and with
/// no file selected as the conversation closes, the list takes half the whole body again,
/// up to its 324 px. Files measured the line only while a file was selected: with none, at
/// 13 pt its list took 146.5 px of a 266.5 px body, a click on a file moved the list's foot
/// by half the line, and a closed conversation's line kept the list 33 px short.
#[gpui::test]
async fn files_fits_the_body_a_pinned_top_line_leaves(cx: &mut TestAppContext) {
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let captured = pull.capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let files = Client(UiTransport::Fixture { moved: false })
        .files(&captured, 1, &OperationControl::default())
        .unwrap()
        .items;
    let scroll = cx.read(|cx| panel.read(cx).review.body_scroll.clone());
    let room = cx.update(|_, cx| appearance::button_ring_room(cx));
    let slack = px(0.5);
    // The list's top at the body's top, inside the ring's room.
    let list_at_top = |cx: &mut VisualTestContext| {
        let body = cx.debug_bounds("github-panel").expect("the body");
        let list = cx.debug_bounds("github-file-focus").expect("the file list");
        let offset = (scroll.offset().y - (list.top() - body.top() - room))
            .clamp(-scroll.max_offset().y, px(0.));
        scroll.set_offset(point(px(0.), offset));
        for _ in 0..3 {
            crate::width_walk::frame(cx);
        }
    };
    // The stacked list takes half the body drawn, up to its 324 px.
    let half = |cx: &mut VisualTestContext, at: &str| {
        let body = cx.debug_bounds("github-panel").expect("the body");
        let list = cx.debug_bounds("github-file-focus").expect("the file list");
        assert!(
            (list.size.height - px(324.).min(body.size.height / 2.)).abs() <= slack,
            "{at}: the list {list:?} takes half the body {body:?}"
        );
        list
    };
    let pinned = |cx: &mut VisualTestContext| {
        cx.read(|cx| {
            let panel = panel.read(cx);
            (
                panel.conversations.active.is_some(),
                panel.review.top_line_pinned.get(),
                panel.review.top_line.get(),
            )
        })
    };
    for interface in [13, 18] {
        let at = format!("{interface} pt in 461 × 490");
        show_overview(&panel, &pull, (interface, 461., 490.), cx);
        let files = files.clone();
        cx.update(|window, cx| {
            panel.update(cx, |panel, cx| {
                let target = panel.conversations.threads[0].target.clone();
                panel.begin_reply(target, window, cx);
                // After the reply opens, which clears a stale notice.
                panel.notice = Some("Fixture PRs refreshed.".into());
                // As a file page lands, no file selected.
                panel.review.files = files;
                panel.review.selected_file = None;
                panel.change_section(Section::Files, window, cx);
            })
        });
        settle_panel(&app, cx).await;
        // The frames the change drew, before any the test draws.
        let unselected = format!("{at}, no file selected");
        half(cx, &unselected);
        for _ in 0..4 {
            crate::width_walk::frame(cx);
        }
        let state = pinned(cx);
        assert!(
            state.0 && state.1 && state.2 > px(0.),
            "{at}: the reply stays open in Files, its top line above the body: {state:?}"
        );
        list_at_top(cx);
        let before = half(cx, &unselected);
        let row = cx.debug_bounds("github-file-row-0").expect("a file row");
        cx.simulate_click(row.center(), Modifiers::default());
        settle_panel(&app, cx).await;
        let clicked = cx.debug_bounds("github-file-focus").expect("the file list");
        assert!(
            (clicked.size.height - before.size.height).abs() <= slack,
            "{at}: a click on a file leaves the list {before:?} as tall: {clicked:?}"
        );
        for _ in 0..4 {
            crate::width_walk::frame(cx);
        }
        assert_eq!(
            cx.read(|cx| panel.read(cx).review.selected_file),
            Some(0),
            "{at}: the click selects the file"
        );
        list_at_top(cx);
        let body = cx.debug_bounds("github-panel").expect("the body");
        let list = cx.debug_bounds("github-file-focus").expect("the file list");
        let content = cx.debug_bounds("github-patch").expect("the file's box");
        let clip = cx.debug_bounds("github-patch-rows").expect("the rows");
        let row = cx.debug_bounds("github-patch-line-0").expect("a patch row");
        assert!(
            list.size.height <= body.size.height / 2. + slack,
            "{at}: the list {list:?} takes at most half the body {body:?}"
        );
        let five = clip.size.height < row.size.height * 6.;
        assert!(
            (content.bottom() - (body.bottom() - room)).abs() <= px(1.)
                || (five && content.bottom() > body.bottom() - room),
            "{at}: the file's box {content:?} ends at the body's foot {body:?}, less the \
             ring's room, or shows its five lines past it"
        );
        half(cx, &format!("{at}, a file selected"));
        // A longer notice, the line taller: the list follows in the frames it draws.
        cx.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.notice = Some(
                    "Fixture PRs refreshed. GitHub.com is supported; Git authentication and \
                     Push keep their existing behavior."
                        .into(),
                );
                cx.notify();
            })
        });
        settle_panel(&app, cx).await;
        half(cx, &format!("{at}, a longer notice"));
        // The notice clears with no file selected and the conversation still open: the line
        // takes no height, and only Files' check of the height the line drew redraws the
        // list, so the frames the change draws settle it, before any the test draws.
        cx.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.review.selected_file = None;
                cx.notify();
            })
        });
        settle_panel(&app, cx).await;
        cx.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.notice = None;
                cx.notify();
            })
        });
        settle_panel(&app, cx).await;
        half(cx, &format!("{at}, the notice cleared"));
        // The conversation closes with no file selected, the line among the content.
        cx.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.review.selected_file = None;
                panel.conversations.active = None;
                cx.notify();
            })
        });
        settle_panel(&app, cx).await;
        let closed = format!("{at}, the conversation closed");
        half(cx, &closed);
        for _ in 0..4 {
            crate::width_walk::frame(cx);
        }
        let state = pinned(cx);
        assert!(
            !state.1,
            "{closed}: the top line among the content: {state:?}"
        );
        half(cx, &closed);
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Files settles in one frame after a resize or a text size change and then holds still,
/// from side by side to stacked and back, at 13 and 18 pt: the frame drawn at the new size
/// lays it out from the window, and only the height of the file's title and mode row, which
/// wrap anew at the new width, can ask for one more ([`review::FilesFit`]). Measured from
/// the last frame, the columns' width and the body's height took a frame to follow a
/// resize, and the height above the box, measured in the layout they replaced, another.
#[gpui::test]
async fn files_settles_in_a_frame_after_a_resize(cx: &mut TestAppContext) {
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let captured = pull.capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let files = Client(UiTransport::Fixture { moved: false })
        .files(&captured, 1, &OperationControl::default())
        .unwrap()
        .items;
    crate::focus_ring::sweep::interface_size(cx, 13);
    cx.simulate_resize(size(px(1480.), px(800.)));
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.pull = Some(pull.clone());
            panel.review.show_list = false;
            panel.review.section = Section::Files;
            panel.review.files = files.clone();
            panel.review.selected_file = None;
            panel.select_review_file(0, window, cx);
        })
    });
    settle_panel(&app, cx).await;
    let redraws = || review::FILES_FIT_REDRAWS.with(|redraws| redraws.replace(0));
    let steps: [(u8, f32, f32); 7] = [
        (13, 461., 490.),
        (13, 1480., 800.),
        (18, 1480., 800.),
        (18, 461., 490.),
        (18, 500., 490.),
        (13, 500., 490.),
        (13, 1480., 800.),
    ];
    for (interface, width, height) in steps {
        let at = format!("{interface} pt in {width} × {height}");
        redraws();
        crate::focus_ring::sweep::interface_size(cx, interface);
        settle_panel(&app, cx).await;
        let after_text = redraws();
        cx.simulate_resize(size(px(width), px(height)));
        settle_panel(&app, cx).await;
        for _ in 0..3 {
            crate::width_walk::frame(cx);
        }
        let after_resize = redraws();
        assert!(
            after_text <= 1 && after_resize <= 1,
            "{at}: Files drew {after_text} more frames after the text size changed and \
             {after_resize} after the resize"
        );
        let list = cx.debug_bounds("github-file-focus").expect("the file list");
        let column = cx.debug_bounds("github-file-column").expect("the file");
        assert!(
            if width > 1000. {
                column.left() > list.right()
            } else {
                column.top() > list.bottom()
            },
            "{at}: the file {column:?} beside the list {list:?} in a wide window, below it \
             in a narrow one"
        );
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Opens Files on the fixture's first page at 13 pt in a 1,480 × 800 window, its first file
/// selected and prepared.
async fn show_first_file(
    app: &Entity<GitTurtle>,
    panel: &Entity<Panel>,
    pull: &PullRequest,
    cx: &mut VisualTestContext,
) {
    let captured = pull.capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let files = Client(UiTransport::Fixture { moved: false })
        .files(&captured, 1, &OperationControl::default())
        .unwrap()
        .items;
    crate::focus_ring::sweep::interface_size(cx, 13);
    cx.simulate_resize(size(px(1480.), px(800.)));
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.pull = Some(pull.clone());
            panel.review.show_list = false;
            panel.review.section = Section::Files;
            panel.review.files = files;
            panel.review.selected_file = None;
            panel.select_review_file(0, window, cx);
        })
    });
    settle_panel(app, cx).await;
}

/// Changes' range hint wraps inside its column, clear of the body's scrollbar gutter, with
/// the renamed `docs/review/界面-guide.md` open in a 461 × 490 window at 18 pt as at 13 pt:
/// its box ends where the body's content does, before the gutter, and every line it draws
/// lies inside the box. Its second phrase, alone wider than the line, was laid out on one
/// line, 649 px wide in a 344 px box at 18 pt and 468 px in 350 px at 13 pt, and drawn
/// under the scrollbar to the body's edge, natively cut there at "selects a s" (QA-106d).
#[gpui::test]
async fn the_range_hint_wraps_inside_its_column(cx: &mut TestAppContext) {
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let captured = pull.capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let files = Client(UiTransport::Fixture { moved: false })
        .files(&captured, 1, &OperationControl::default())
        .unwrap()
        .items;
    let scroll = panel.read_with(cx, |panel, _| panel.review.body_scroll.clone());
    let room = cx.update(|_, cx| appearance::button_ring_room(cx));
    let mark = gpui_kit::Background::from(crate::width_walk::text_mark());
    for interface in [13, 18] {
        let at = format!("{interface} pt");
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
        for _ in 0..4 {
            crate::width_walk::frame(cx);
        }
        assert_eq!(
            panel.read_with(cx, |panel, _| panel.review.files[1].filename.clone()),
            "docs/review/界面-guide.md"
        );
        // The body scrolled until the hint's foot is in view, as a person reads it.
        let (hint, body) = (
            cx.debug_bounds("github-range-hint").expect("the hint"),
            cx.debug_bounds("github-panel").expect("the body"),
        );
        let below = hint.bottom() - (body.bottom() - room);
        if below > px(0.) {
            scroll.set_offset(point(px(0.), scroll.offset().y - below));
            for _ in 0..3 {
                crate::width_walk::frame(cx);
            }
        }
        let (hint, body) = (
            cx.debug_bounds("github-range-hint").expect("the hint"),
            cx.debug_bounds("github-panel").expect("the body"),
        );
        // Where the body's content ends: its gutter and the room its rings take lie past it.
        let edge = body.right() - room - crate::tags::ScrollCue::gutter();
        assert!(
            hint.right() <= edge + px(0.5),
            "{at}: the hint's box {hint:?} ends before the gutter at {edge:?}"
        );
        let lines: Vec<Bounds<Pixels>> = cx.update(|window, _| {
            let scale = window.scale_factor();
            let logical = |value: gpui_kit::ScaledPixels| px(value.0 / scale);
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| quad.background == mark)
                .map(|quad| {
                    Bounds::from_corners(
                        point(logical(quad.bounds.left()), logical(quad.bounds.top())),
                        point(logical(quad.bounds.right()), logical(quad.bounds.bottom())),
                    )
                })
                // The hint's own, starting inside its box: a row of the patch above it,
                // which the patch's box clips, runs below that box's foot.
                .filter(|line| {
                    line.top() >= hint.top() - px(0.5)
                        && line.top() < hint.bottom()
                        && line.left() >= hint.left() - px(0.5)
                })
                .collect()
        });
        assert!(lines.len() > 1, "{at}: the hint draws lines {lines:?}");
        for line in &lines {
            assert!(
                line.right() <= hint.right() + px(0.5) && line.bottom() <= hint.bottom() + px(0.5),
                "{at}: the hint's line {line:?} runs past its box {hint:?}"
            );
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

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

/// Enter on Next PR page reaching the last page leaves focus on the Button, now disabled and
/// no Tab stop. Closed from there, the panel holds no control, so the reopen puts focus on
/// the destination field, its first stop, before any frame. The reopen once gave focus back
/// to the disabled Button, where only the next Tab could move it on.
#[gpui::test]
async fn reopening_passes_over_a_button_disabled_as_the_panel_closed(cx: &mut TestAppContext) {
    let (_fixture, app, panel, _pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let next = next_pressed_to_the_last_page(&app, &panel, cx).await;
    escape(cx);
    assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
    let field = panel.read_with(cx, |panel, cx| panel.destination.read(cx).focus_handle(cx));
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_github(window, cx)));
    assert!(
        cx.update(|window, _| field.is_focused(window) && !next.is_focused(window)),
        "the reopened panel puts focus on the destination field before any frame"
    );
    settle_panel(&app, cx).await;
    four_frames(cx);
    assert!(
        cx.update(|window, _| field.is_focused(window)),
        "focus stays on the destination field"
    );
}

/// Four frames of the window, each drawn.
fn four_frames(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        crate::width_walk::frame(cx);
    }
}

/// Enter on Next PR page reaching the last page, with no PR open, at 13 pt in a
/// 1,480 × 800 window: focus stays on the now disabled Button, whose handle this returns.
async fn next_pressed_to_the_last_page(
    app: &Entity<GitTurtle>,
    panel: &Entity<Panel>,
    cx: &mut VisualTestContext,
) -> FocusHandle {
    crate::focus_ring::sweep::interface_size(cx, 13);
    cx.simulate_resize(size(px(1480.), px(800.)));
    cx.update(|_, cx| {
        panel.update(cx, |panel, cx| {
            panel.pull = None;
            panel.create = false;
            panel.review.show_list = true;
            panel.has_next = true;
            panel.page = 1;
            cx.notify();
        })
    });
    cx.executor().run_until_parked();
    four_frames(cx);
    let next = panel
        .read_with(cx, |panel, _| panel.review.buttons.kept("github-next"))
        .expect("Next PR page is drawn");
    cx.update(|window, cx| next.focus(window, cx));
    four_frames(cx);
    cx.simulate_keystrokes("enter");
    settle_panel(app, cx).await;
    four_frames(cx);
    assert!(
        cx.update(|window, _| next.is_focused(window))
            && panel.read_with(cx, |panel, _| panel.page == 2 && !panel.has_next),
        "Enter reaches the last page with focus on the now disabled Button"
    );
    next
}

/// A Button disabled only by a read in flight keeps the person's place. Escape cancels the
/// read, so the Button is enabled again as a click on the header's Pull requests reopens the
/// panel, and it takes focus back, whole in every frame with its ring in the last, at 13 and
/// 18 pt in a 461 × 490 window: Refresh PRs, with the body where it closed, and a PR's
/// Refresh conversations and Next conversations. Held only where it was a Tab stop as the
/// panel closed, each gave focus to the section's first stop, and with no PR open the body
/// went back to its top.
#[gpui::test]
async fn reopening_gives_focus_back_to_a_button_a_read_disabled(cx: &mut TestAppContext) {
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let scroll = panel.read_with(cx, |panel, _| panel.review.body_scroll.clone());
    let room = cx.update(|_, cx| appearance::button_ring_room(cx));
    let accent: Hsla = cx.read(|cx| rgb(palette(cx).accent).into());
    let whole = |part: Bounds<Pixels>, view: Bounds<Pixels>| {
        part.top() - room >= view.top() - px(0.5) && part.bottom() + room <= view.bottom() + px(0.5)
    };
    let focused = |cx: &mut VisualTestContext, id: &'static str| {
        let focus = panel.read_with(cx, |panel, _| panel.review.buttons.kept(id));
        cx.update(|window, _| focus.is_some_and(|focus| focus.is_focused(window)))
    };
    let tab_stop = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| window.focused(cx).is_some_and(|focus| focus.tab_stop))
    };
    let mut scrolled = 0;
    for interface in [13u8, 18] {
        for (id, part, selector) in [
            ("github-refresh", "refresh", "github-part-refresh"),
            (
                "github-threads-refresh",
                "conversations-header",
                "github-part-conversations-header",
            ),
            (
                "github-threads-next",
                "conversations-pager",
                "github-part-conversations-pager",
            ),
        ] {
            let at = format!("{id} at {interface} pt in 461 × 490");
            let open = id != "github-refresh";
            crate::focus_ring::sweep::interface_size(cx, interface);
            cx.simulate_resize(size(px(461.), px(490.)));
            cx.update(|window, cx| {
                panel.update(cx, |panel, cx| {
                    panel.pull = open.then(|| pull.clone());
                    panel.create = false;
                    panel.review.show_list = !open;
                    panel.review.section = Section::Overview;
                    panel.review.connection_open = !open;
                    panel.conversations.next_cursor =
                        (id == "github-threads-next").then(|| "next".to_owned());
                    panel.review.body_scroll.set_offset(point(px(0.), px(0.)));
                    panel
                        .conversations
                        .list_scroll
                        .set_offset(point(px(0.), px(0.)));
                    panel.focus_visible_section(window, cx);
                    cx.notify();
                })
            });
            settle_panel(&app, cx).await;
            four_frames(cx);
            for _ in 0..40 {
                if focused(cx, id) {
                    break;
                }
                cx.simulate_keystrokes("tab");
                four_frames(cx);
            }
            assert!(focused(cx, id), "{at}: Tab reaches the Button");
            if !open {
                // On as far as keeps the Button whole with its ring's room, so the body has
                // somewhere to go back from.
                let body = cx.debug_bounds("github-panel").expect("the body");
                let button = cx.debug_bounds(id).expect(id);
                let y = (scroll.offset().y - (button.top() - room - body.top()))
                    .clamp(-scroll.max_offset().y, px(0.));
                scroll.set_offset(point(px(0.), y));
                four_frames(cx);
            }
            // Enter starts the read, held as a slow request is. It goes down and comes up: a
            // dialog opened while it is down takes no Enter until it does, which the next
            // case's press would be.
            let read = app.read_with(cx, |app, _| app.operations.hold());
            let keystroke = gpui::Keystroke::parse("enter").unwrap();
            cx.simulate_event(gpui::KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            cx.simulate_event(gpui::KeyUpEvent { keystroke });
            four_frames(cx);
            assert!(
                panel.read_with(cx, |panel, _| panel.pending),
                "{at}: the read is under way"
            );
            assert!(
                focused(cx, id) && !tab_stop(cx),
                "{at}: the Button holds focus, disabled and no Tab stop"
            );
            let closed = scroll.offset().y;
            if !open && closed < px(0.) {
                scrolled += 1;
            }
            escape(cx);
            assert!(
                !cx.update(|window, cx| window.has_active_dialog(cx)),
                "{at}: Escape closes the panel"
            );
            assert!(
                panel.read_with(cx, |panel, _| !panel.pending && panel.review.held.is_some()),
                "{at}: closing cancels the read and holds the Button"
            );
            // The cancelled read ends before the click, which the header refuses until then.
            drop(read);
            settle_panel(&app, cx).await;
            four_frames(cx);
            review::BODY_FRAMES.set(Some(Vec::new()));
            crate::copy_feedback::tests::click(cx, "pull-requests");
            settle_panel(&app, cx).await;
            four_frames(cx);
            let drawn = review::BODY_FRAMES.take().expect("watched");
            assert!(
                cx.update(|window, cx| window.has_active_dialog(cx)),
                "{at}: the header's Pull requests opens the panel"
            );
            assert!(
                focused(cx, id) && tab_stop(cx),
                "{at}: the Button, enabled again, takes focus back as a Tab stop"
            );
            assert!(
                drawn.len() >= 2,
                "{at}: the reopened panel drew {} frames",
                drawn.len()
            );
            for (index, frame) in drawn.iter().enumerate() {
                let (_, shown) = frame
                    .parts
                    .iter()
                    .find(|(name, _)| name == part)
                    .unwrap_or_else(|| panic!("{at}: frame {index} draws {part}: {frame:?}"));
                assert!(
                    whole(*shown, frame.view),
                    "{at}: frame {index} draws {part} {shown:?} whole in {:?}",
                    frame.view
                );
            }
            if !open {
                assert_eq!(
                    scroll.offset().y,
                    closed,
                    "{at}: the body stays where it closed"
                );
            }
            let body = cx.debug_bounds("github-panel").expect("the body");
            let shown = cx.debug_bounds(selector).expect(selector);
            let ring = crate::focus_ring::painted_outlines(cx, accent)
                .into_iter()
                .any(|ring| ring.whole && shown.contains(&ring.bounds.center()));
            assert!(
                whole(shown, body) && ring,
                "{at}: {part} {shown:?} is whole in the body {body:?} with the Button's ring"
            );
        }
    }
    assert_eq!(scrolled, 2, "Refresh PRs closes with the body scrolled");
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Next PR page on the last page, with a read in flight as Escape closes the panel: the read
/// disabled it too, so closing holds it, but the last page keeps it disabled as the panel
/// reopens. The frames that find it drawn find no Tab stop, so focus goes to the destination
/// field, as it does with no read in flight
/// (`reopening_passes_over_a_button_disabled_as_the_panel_closed`).
#[gpui::test]
async fn reopening_passes_over_a_held_button_the_last_page_keeps_disabled(cx: &mut TestAppContext) {
    let (_fixture, app, panel, _pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let next = next_pressed_to_the_last_page(&app, &panel, cx).await;
    // A read from elsewhere, as a click on Refresh PRs starts, which leaves focus where it is.
    let read = app.read_with(cx, |app, _| app.operations.hold());
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.refresh(2, window, cx)));
    four_frames(cx);
    assert!(
        panel.read_with(cx, |panel, _| panel.pending)
            && cx.update(|window, _| next.is_focused(window)),
        "the read is under way with focus on Next PR page"
    );
    escape(cx);
    assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
    assert!(
        panel.read_with(cx, |panel, _| panel.review.held.is_some()),
        "closing during the read holds the Button"
    );
    // The cancelled read ends before the click, which the header refuses until then.
    drop(read);
    settle_panel(&app, cx).await;
    four_frames(cx);
    let field = panel.read_with(cx, |panel, cx| panel.destination.read(cx).focus_handle(cx));
    crate::copy_feedback::tests::click(cx, "pull-requests");
    settle_panel(&app, cx).await;
    four_frames(cx);
    assert!(
        cx.update(|window, cx| window.has_active_dialog(cx)),
        "the header's Pull requests opens the panel"
    );
    assert!(
        cx.update(|window, _| field.is_focused(window) && !next.is_focused(window)),
        "the Button, still disabled, gives way to the destination field"
    );
    assert_eq!(
        panel.read_with(cx, |panel, _| panel.review.body_scroll.offset().y),
        px(0.),
        "the destination field shows the body from its top"
    );
    let shown = cx.debug_bounds("github-destination").expect("the field");
    let accent: Hsla = cx.read(|cx| rgb(palette(cx).accent).into());
    let ring = crate::focus_ring::painted_outlines(cx, accent)
        .into_iter()
        .any(|ring| ring.whole && ring.bounds.contains(&shown.center()));
    assert!(ring, "the field {shown:?} draws its ring whole");
}

/// The busy row's Cancel goes with the read closing cancels, so it is no place to come back
/// to: closed from it, every frame of the reopened panel draws focus on the destination
/// field. Held, focus sat on a control no frame drew until the fallback moved it two frames
/// later.
#[gpui::test]
async fn reopening_gives_no_focus_to_the_cancel_closing_takes_away(cx: &mut TestAppContext) {
    let (_fixture, app, panel, _pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    crate::focus_ring::sweep::interface_size(cx, 13);
    cx.simulate_resize(size(px(1480.), px(800.)));
    cx.update(|_, cx| {
        panel.update(cx, |panel, cx| {
            panel.pull = None;
            panel.create = false;
            panel.review.show_list = true;
            cx.notify();
        })
    });
    cx.executor().run_until_parked();
    four_frames(cx);
    let read = app.read_with(cx, |app, _| app.operations.hold());
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.refresh(1, window, cx)));
    four_frames(cx);
    let cancel = panel.read_with(cx, |panel, _| panel.cancel_request.handle().clone());
    cx.update(|window, cx| cancel.focus(window, cx));
    four_frames(cx);
    assert!(
        cx.debug_bounds("github-cancel").is_some()
            && cx.update(|window, _| cancel.is_focused(window)),
        "the busy row's Cancel holds focus, drawn in the body"
    );
    escape(cx);
    assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
    // The cancelled read ends before the reopen, which is refused until then.
    drop(read);
    settle_panel(&app, cx).await;
    four_frames(cx);
    let field = panel.read_with(cx, |panel, cx| panel.destination.read(cx).focus_handle(cx));
    review::BODY_FRAMES.set(Some(Vec::new()));
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_github(window, cx)));
    settle_panel(&app, cx).await;
    four_frames(cx);
    let drawn = review::BODY_FRAMES.take().expect("watched");
    assert!(
        drawn.len() >= 2,
        "the reopened panel drew {} frames",
        drawn.len()
    );
    for (index, frame) in drawn.iter().enumerate() {
        assert_eq!(
            frame.focused.as_ref(),
            Some(&field),
            "frame {index} draws focus on the destination field"
        );
    }
    assert!(
        cx.debug_bounds("github-cancel").is_none(),
        "the reopened panel draws no busy row"
    );
}

/// Files' patch, whole in a 461 × 490 window at 13 pt as Escape closes the panel and so
/// held, which a larger text size or a shorter window moves out of the reopened body's
/// view while the panel is closed, gives way as a click on the header's Pull requests
/// reopens the panel: the frame that first draws the reopened panel finds the patch outside
/// the body's view, so focus goes to the section's first stop, the changed-file list, drawn
/// whole with its ring, as at 18 pt in 461 × 300, 461 × 360 and 461 × 490 windows. Where the
/// reopened body still shows the patch, as at 13 pt in a 461 × 300 window, it keeps focus,
/// whole. No test reached this way out: the held controls of the others still lay in view,
/// or had already left it as the panel closed.
#[gpui::test]
async fn reopening_after_the_held_patch_moves_out_of_view_focuses_the_file_list(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let captured = pull.capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let files = Client(UiTransport::Fixture { moved: false })
        .files(&captured, 1, &OperationControl::default())
        .unwrap()
        .items;
    let (list, patch) = panel.read_with(cx, |panel, _| {
        (
            panel.review.file_focus.clone(),
            panel.review.line_focus.clone(),
        )
    });
    let room = cx.update(|_, cx| appearance::button_ring_room(cx));
    let frames = |cx: &mut VisualTestContext| {
        for _ in 0..6 {
            crate::width_walk::frame(cx);
        }
    };
    let focused = |cx: &mut VisualTestContext, focus: &FocusHandle| {
        cx.update(|window, _| focus.is_focused(window))
    };
    // Whether the reopened body shows the held patch: at 18 pt it lies past the body's
    // fold in each of these windows; at 13 pt in a 461 × 300 one the body still shows it.
    for (interface, height, shown) in [
        (18u8, 300., false),
        (18, 360., false),
        (13, 300., true),
        (18, 490., false),
    ] {
        let at = format!("reopened at {interface} pt in 461 × {height}");
        crate::focus_ring::sweep::interface_size(cx, 13);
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
        for _ in 0..12 {
            if focused(cx, &patch) {
                break;
            }
            cx.simulate_keystrokes("tab");
            frames(cx);
        }
        assert!(focused(cx, &patch), "{at}: Tab reaches the patch");
        escape(cx);
        assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
        // While the panel is closed: a new text size and a shorter window.
        crate::focus_ring::sweep::interface_size(cx, interface);
        cx.simulate_resize(size(px(461.), px(height)));
        frames(cx);
        crate::copy_feedback::tests::click(cx, "pull-requests");
        settle_panel(&app, cx).await;
        assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
        frames(cx);
        let body = cx.debug_bounds("github-panel").expect("the body");
        let (which, selector, held) = if shown {
            ("the patch", "github-patch", &patch)
        } else {
            ("the changed-file list", "github-file-focus", &list)
        };
        assert!(focused(cx, held), "{at}: {which} holds focus");
        let held = cx.debug_bounds(selector).expect(selector);
        assert!(
            held.top() - room >= body.top() - px(0.5)
                && held.bottom() + room <= body.bottom() + px(0.5),
            "{at}: {which} {held:?} holds focus whole in the body {body:?}"
        );
        if which == "the changed-file list" {
            assert!(
                outlined(cx, selector),
                "{at}: {which} draws its ring after the click"
            );
        }
        escape(cx);
        crate::copy_feedback::tests::click(cx, "pull-requests");
        settle_panel(&app, cx).await;
        frames(cx);
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A Button of the body that held focus as Escape closed the panel takes it back as a click
/// on the header's Pull requests reopens it, drawn whole in the body with its ring:
/// Overview's Open captured local comparison, Files' Comment on selection and Overview's
/// first conversation's Reply, each reached by Tab, at 13 pt in a 1,480 × 973 window, and
/// at 18 pt in a 461 × 490 one with the body scrolled until one of its edges runs through
/// the Button as the panel closes. Every frame the reopened panel draws shows the part
/// holding the Button whole, and Reply's conversation actions whole in the conversation
/// list and the body. Each kept its focus handle in its own element state, which went with
/// the closed dialog's frame, so reopening gave focus to the section's first stop.
#[gpui::test]
async fn reopening_gives_focus_back_to_a_body_button(cx: &mut TestAppContext) {
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let captured = pull.capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let files = Client(UiTransport::Fixture { moved: false })
        .files(&captured, 1, &OperationControl::default())
        .unwrap()
        .items;
    let scroll = panel.read_with(cx, |panel, _| panel.review.body_scroll.clone());
    let room = cx.update(|_, cx| appearance::button_ring_room(cx));
    let frames = |cx: &mut VisualTestContext| {
        for _ in 0..4 {
            crate::width_walk::frame(cx);
        }
    };
    let whole = |part: Bounds<Pixels>, view: Bounds<Pixels>| {
        part.top() - room >= view.top() - px(0.5) && part.bottom() + room <= view.bottom() + px(0.5)
    };
    let kept = |cx: &mut VisualTestContext, id: &ElementId| {
        panel.read_with(cx, |panel, _| panel.review.buttons.kept(id.clone()))
    };
    let focused = |cx: &mut VisualTestContext, id: &ElementId| {
        let focus = kept(cx, id);
        cx.update(|window, _| focus.is_some_and(|focus| focus.is_focused(window)))
    };
    let buttons: [(Section, ElementId, &'static str); 3] = [
        (
            Section::Overview,
            "github-open-changes".into(),
            "github-open-changes",
        ),
        (
            Section::Files,
            "github-inline-start".into(),
            "github-inline-start",
        ),
        (
            Section::Overview,
            ("github-thread-reply", 0usize).into(),
            "github-thread-reply-0",
        ),
    ];
    // Each case: its text size, its window, and whether the body cuts the Button as the
    // panel closes.
    for (interface, width, height, cut) in [(13u8, 1480., 973., false), (18, 461., 490., true)] {
        crate::focus_ring::sweep::interface_size(cx, interface);
        cx.simulate_resize(size(px(width), px(height)));
        for (section, id, selector) in buttons.clone() {
            let at = format!("{selector} at {interface} pt in {width} × {height}");
            cx.update(|window, cx| {
                panel.update(cx, |panel, cx| {
                    panel.pull = Some(pull.clone());
                    panel.review.show_list = false;
                    panel.review.section = section;
                    panel.review.files = files.clone();
                    panel.review.selected_file = None;
                    if section == Section::Files {
                        panel.select_review_file(1, window, cx);
                    }
                    panel.review.body_scroll.set_offset(point(px(0.), px(0.)));
                    panel
                        .conversations
                        .list_scroll
                        .set_offset(point(px(0.), px(0.)));
                    panel.focus_visible_section(window, cx);
                    cx.notify();
                })
            });
            settle_panel(&app, cx).await;
            frames(cx);
            for _ in 0..40 {
                if focused(cx, &id) {
                    break;
                }
                cx.simulate_keystrokes("tab");
                frames(cx);
            }
            assert!(focused(cx, &id), "{at}: Tab reaches the Button");
            let body = cx.debug_bounds("github-panel").expect("the body");
            let shown = cx.debug_bounds(selector).expect(selector);
            assert!(
                whole(shown, body),
                "{at}: Tab shows the Button {shown:?} whole in {body:?}"
            );
            if cut {
                // The body's foot, or else its top, runs through the Button's middle.
                let (y, max) = (scroll.offset().y, scroll.max_offset().y);
                let (down, up) = (
                    body.bottom() - shown.center().y,
                    shown.center().y - body.top(),
                );
                let target = if y + down <= px(0.) { y + down } else { y - up };
                assert!(
                    target <= px(0.) && target >= -max,
                    "{at}: the body scrolls from {y:?} to {target:?} within {max:?}"
                );
                scroll.set_offset(point(px(0.), target));
                frames(cx);
                let shown = cx.debug_bounds(selector).expect(selector);
                assert!(
                    !whole(shown, body)
                        && shown.top() < body.bottom()
                        && shown.bottom() > body.top(),
                    "{at}: the body {body:?} cuts the Button {shown:?} as the panel closes"
                );
            }
            let before = kept(cx, &id);
            escape(cx);
            assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
            let part = panel
                .read_with(cx, |panel, _| panel.review.held_part.clone())
                .map(|(_, name)| name)
                .unwrap_or_else(|| panic!("{at}: closing holds the Button's part"));
            review::BODY_FRAMES.set(Some(Vec::new()));
            crate::copy_feedback::tests::click(cx, "pull-requests");
            settle_panel(&app, cx).await;
            frames(cx);
            let drawn = review::BODY_FRAMES.take().expect("watched");
            assert!(
                focused(cx, &id) && kept(cx, &id) == before,
                "{at}: the Button, focused as the panel closed, takes focus back as it reopens"
            );
            assert!(
                drawn.len() >= 2,
                "{at}: the reopened panel drew {} frames",
                drawn.len()
            );
            for (index, frame) in drawn.iter().enumerate() {
                let find = |name: &str| {
                    frame
                        .parts
                        .iter()
                        .find(|(drawn, _)| drawn == name)
                        .map(|(_, bounds)| *bounds)
                        .unwrap_or_else(|| panic!("{at}: frame {index} draws {name}: {frame:?}"))
                };
                let held = find(&part);
                assert!(
                    whole(held, frame.view),
                    "{at}: frame {index} draws {part} {held:?} whole in {:?}",
                    frame.view
                );
                if selector == "github-thread-reply-0" {
                    // The first conversation's actions, Reply first among them.
                    let actions = find("0");
                    let viewport = frame.list.expect("the frame draws the conversation list");
                    assert!(
                        whole(actions, viewport) && whole(actions, frame.view),
                        "{at}: frame {index} draws Reply's actions {actions:?} whole in the \
                         list {viewport:?} and the body {:?}",
                        frame.view
                    );
                }
            }
            let body = cx.debug_bounds("github-panel").expect("the body");
            let shown = cx.debug_bounds(selector).expect(selector);
            assert!(
                whole(shown, body) && ringed(cx, selector),
                "{at}: the Button {shown:?} is whole in the body {body:?} with its ring"
            );
            if selector == "github-thread-reply-0" {
                let viewport = cx.debug_bounds("github-threads").expect("the list");
                assert!(
                    whole(shown, viewport),
                    "{at}: Reply {shown:?} is whole in the list {viewport:?}"
                );
            }
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The PR row that held focus as the panel closed, its title cut by the body's foot, is
/// whole in the first frame the reopened panel paints: at 13 and 18 pt at the sweep's sizes
/// ([`REVEAL_SIZES`]), the title with its ring's room inside the body's view and the PR
/// list's in every frame. A row is a [`review::PULL`] part, so the reopened panel held no
/// part for it and painted it cut until the Reveal phase scrolled it into view; what a
/// reopen focuses is decided in the frame's layout, before its content prepaints
/// (DESIGN.md, "Keyboard focus").
#[gpui::test]
async fn reopening_draws_a_held_pr_row_the_bodys_foot_cut_whole_in_its_first_frame(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let rows: Vec<PullRequest> = (0..12)
        .map(|index| {
            let mut row = pull.clone();
            row.number = pull.number + index;
            row.title = format!("Fixture row {index} of twelve in a list past its cap");
            row
        })
        .collect();
    let number = rows[0].number;
    let id: ElementId = ("github-pr", number).into();
    let selector: &'static str = Box::leak(format!("github-pr-{number}").into_boxed_str());
    // The sixth row, below the list's fold at every size until the list scrolls.
    let later = pull.number + 5;
    let later_id: ElementId = ("github-pr", later).into();
    let later_selector: &'static str = Box::leak(format!("github-pr-{later}").into_boxed_str());
    // Long enough to stand the rows below the body's foot at every size.
    let notice = (0..80)
        .map(|line| format!("Line {line} of a notice that makes the body overflow."))
        .collect::<Vec<_>>()
        .join("\n");
    cx.update(|_, cx| panel.update(cx, |panel, _| panel.rows = rows));
    let (scroll, list) = panel.read_with(cx, |panel, _| {
        (
            panel.review.body_scroll.clone(),
            panel.review.pull_scroll.clone(),
        )
    });
    let room = cx.update(|_, cx| appearance::button_ring_room(cx));
    let frames = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            crate::width_walk::frame(cx);
        }
    };
    for (interface, width, height) in REVEAL_SIZES {
        let at = format!("at {interface} pt in {width} × {height}");
        show_surface(
            (&app, &panel, &pull, &[]),
            Surface::Pulls,
            (interface, width, height),
            cx,
        )
        .await;
        cx.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.notice = Some(notice.clone());
                cx.notify();
            })
        });
        settle_panel(&app, cx).await;
        frames(cx);
        let name = panel.read_with(cx, |panel, _| panel.row_parts[0].1.clone());
        let body = cx.debug_bounds("github-panel").expect("the body");
        let title = cx.debug_bounds(selector).expect("the row's title");
        let (y, max) = (scroll.offset().y, scroll.max_offset().y);
        let target = y + body.bottom() - title.center().y;
        assert!(
            target <= px(0.) && target >= -max,
            "{at}: the body scrolls from {y:?} to {target:?} within {max:?}"
        );
        scroll.set_offset(point(px(0.), target));
        frames(cx);
        let focus = panel
            .read_with(cx, |panel, _| panel.review.buttons.kept(id.clone()))
            .expect("the row's title takes focus");
        cx.update(|window, cx| focus.focus(window, cx));
        frames(cx);
        let body = cx.debug_bounds("github-panel").expect("the body");
        let shown = cx.debug_bounds(selector).expect("the row's title");
        assert!(
            !revealed_whole(shown, body, room)
                && shown.top() < body.bottom()
                && shown.bottom() > body.bottom(),
            "{at}: the body's foot {body:?} runs through the row {shown:?} as the panel \
             closes"
        );
        assert_held_row_reopens_whole((&app, &panel), &focus, &name, room, &at, cx).await;
        cx.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.notice = None;
                cx.notify();
            })
        });

        // A later row the list's own foot cuts: the list scrolls first, in that frame's
        // layout, so its title is whole in the list and the body from the first frame.
        let at = format!("the sixth row at {interface} pt in {width} × {height}");
        show_surface(
            (&app, &panel, &pull, &[]),
            Surface::Pulls,
            (interface, width, height),
            cx,
        )
        .await;
        list.set_offset(point(px(0.), px(0.)));
        frames(cx);
        let name = panel.read_with(cx, |panel, _| panel.row_parts[5].1.clone());
        // A row wholly below the fold draws nothing a selector records: bring its top in.
        let (view, card) = (
            list.bounds(),
            list.bounds_for_item(5).expect("the sixth row"),
        );
        assert!(
            card.top() > view.bottom() - px(8.),
            "{at}: the row {card:?} starts below the list's fold {view:?}"
        );
        let y = list.offset().y - (card.top() - view.bottom() + px(8.));
        list.set_offset(point(px(0.), y));
        frames(cx);
        // Its title's middle on the list's foot, and all of the list in the body's view.
        let view = list.bounds();
        let title = cx.debug_bounds(later_selector).expect("the row's title");
        let y = list.offset().y + view.bottom() - title.center().y;
        list.set_offset(point(px(0.), y));
        let body = cx.debug_bounds("github-panel").expect("the body");
        let (y, max) = (scroll.offset().y, scroll.max_offset().y);
        let y = (y + body.top() + room - view.top()).clamp(-max, px(0.));
        scroll.set_offset(point(px(0.), y));
        frames(cx);
        let focus = panel
            .read_with(cx, |panel, _| panel.review.buttons.kept(later_id.clone()))
            .expect("the row's title takes focus");
        cx.update(|window, cx| focus.focus(window, cx));
        frames(cx);
        let (body, view) = (
            cx.debug_bounds("github-panel").expect("the body"),
            list.bounds(),
        );
        let shown = cx.debug_bounds(later_selector).expect("the row's title");
        assert!(
            !revealed_whole(shown, view, room)
                && shown.top() < view.bottom()
                && shown.bottom() > view.bottom()
                && shown.top() < body.bottom()
                && shown.bottom() > body.top(),
            "{at}: the list's foot {view:?} runs through the row {shown:?} inside the body \
             {body:?} as the panel closes"
        );
        assert_held_row_reopens_whole((&app, &panel), &focus, &name, room, &at, cx).await;
        list.set_offset(point(px(0.), px(0.)));
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Closes the panel with `focus`, the title of the PR row `name`, held inside the body's
/// view, reopens it by a click on the header's Pull requests and asserts that every frame
/// it paints, the first among them, draws the title whole with `room` clear of the edges of
/// the body's view and the PR list's, focus back on the title.
async fn assert_held_row_reopens_whole(
    (app, panel): (&Entity<GitTurtle>, &Entity<Panel>),
    focus: &FocusHandle,
    name: &SharedString,
    room: Pixels,
    at: &str,
    cx: &mut VisualTestContext,
) {
    escape(cx);
    assert!(
        !cx.update(|window, cx| window.has_active_dialog(cx)),
        "{at}: Escape closes the panel"
    );
    assert_eq!(
        panel.read_with(cx, |panel, _| panel.review.held_part.clone()),
        Some((review::PULL, name.clone())),
        "{at}: closing holds the row"
    );
    review::BODY_FRAMES.set(Some(Vec::new()));
    crate::copy_feedback::tests::click(cx, "pull-requests");
    settle_panel(app, cx).await;
    for _ in 0..3 {
        crate::width_walk::frame(cx);
    }
    let drawn = review::BODY_FRAMES.take().expect("watched");
    assert!(
        cx.update(|window, _| focus.is_focused(window)),
        "{at}: the row takes focus back"
    );
    assert!(!drawn.is_empty(), "{at}: the reopened panel drew no frame");
    for (index, frame) in drawn.iter().enumerate() {
        let held = frame
            .parts
            .iter()
            .find(|(drawn, _)| drawn == name)
            .map(|(_, bounds)| *bounds)
            .unwrap_or_else(|| panic!("{at}: frame {index} draws the row"));
        assert!(
            revealed_whole(held, frame.view, room) && revealed_whole(held, frame.pulls, room),
            "{at}: frame {index} draws the row {held:?} whole in the body {:?} and the list \
             {:?}",
            frame.view,
            frame.pulls
        );
    }
}

/// With no control held as the panel closed, the shown section's first stop that the reopen
/// focuses is whole in the first frame the reopened panel paints, however the body had
/// scrolled: Files' changed-file list and Overview's conversations pane, at 13 and 18 pt at
/// the sweep's sizes ([`REVEAL_SIZES`]), with the body at its end, where the stop lies above
/// its view. Revealed once a frame found it on the focus path, the stop came into view a
/// frame late, cut or out of view in the frames before.
#[gpui::test]
async fn reopening_draws_the_sections_first_stop_whole_in_its_first_frame(cx: &mut TestAppContext) {
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let captured = pull.capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let files = Client(UiTransport::Fixture { moved: false })
        .files(&captured, 1, &OperationControl::default())
        .unwrap()
        .items;
    let scroll = panel.read_with(cx, |panel, _| panel.review.body_scroll.clone());
    let room = cx.update(|_, cx| appearance::button_ring_room(cx));
    let frames = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            crate::width_walk::frame(cx);
        }
    };
    let mut scrolled = 0;
    for (interface, width, height) in REVEAL_SIZES {
        for (surface, part) in [
            (Surface::Changes, "file-rows"),
            (Surface::Overview, "conversations"),
        ] {
            let at = format!("{part} at {interface} pt in {width} × {height}");
            show_surface(
                (&app, &panel, &pull, &files),
                surface,
                (interface, width, height),
                cx,
            )
            .await;
            if scroll.max_offset().y <= px(0.) {
                continue;
            }
            scrolled += 1;
            scroll.set_offset(point(px(0.), -scroll.max_offset().y));
            frames(cx);
            escape(cx);
            assert!(
                !cx.update(|window, cx| window.has_active_dialog(cx)),
                "{at}: Escape closes the panel"
            );
            // No control to give focus back to: the reopen focuses the section's first stop.
            cx.update(|_, cx| {
                panel.update(cx, |panel, _| {
                    panel.review.held = None;
                    panel.review.held_part = None;
                })
            });
            review::BODY_FRAMES.set(Some(Vec::new()));
            crate::copy_feedback::tests::click(cx, "pull-requests");
            settle_panel(&app, cx).await;
            frames(cx);
            let drawn = review::BODY_FRAMES.take().expect("watched");
            assert!(!drawn.is_empty(), "{at}: the reopened panel drew no frame");
            for (index, frame) in drawn.iter().enumerate() {
                let shown = frame
                    .parts
                    .iter()
                    .find(|(drawn, _)| drawn == part)
                    .map(|(_, bounds)| *bounds)
                    .unwrap_or_else(|| panic!("{at}: frame {index} draws {part}"));
                assert!(
                    revealed_whole(shown, frame.view, room),
                    "{at}: frame {index} draws {shown:?} whole in {:?}",
                    frame.view
                );
            }
            escape(cx);
        }
    }
    assert!(scrolled > 0, "some size scrolls the body");
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Cuts `selector`, a form of the body holding `focus`, at the body's foot, or else its
/// top, closes the panel, reopens it by a click on the header's Pull requests and asserts
/// that every frame it paints, the first among them, draws the form whole with `room` clear
/// of the body's edges, focus still on it.
async fn assert_held_form_reopens_whole(
    (app, panel): (&Entity<GitTurtle>, &Entity<Panel>),
    selector: &'static str,
    focus: &FocusHandle,
    room: Pixels,
    at: &str,
    cx: &mut VisualTestContext,
) {
    let scroll = panel.read_with(cx, |panel, _| panel.review.body_scroll.clone());
    let frames = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            crate::width_walk::frame(cx);
        }
    };
    cx.update(|window, cx| focus.focus(window, cx));
    frames(cx);
    let body = cx.debug_bounds("github-panel").expect("the body");
    let form = cx.debug_bounds(selector).expect(selector);
    let (y, max) = (scroll.offset().y, scroll.max_offset().y);
    let (down, up) = (
        y + body.bottom() - form.center().y,
        y - (form.center().y - body.top()),
    );
    let target = if down <= px(0.) && down >= -max {
        down
    } else {
        up
    };
    assert!(
        target <= px(0.) && target >= -max,
        "{at}: the body scrolls from {y:?} to {target:?} within {max:?}"
    );
    scroll.set_offset(point(px(0.), target));
    frames(cx);
    let body = cx.debug_bounds("github-panel").expect("the body");
    let form = cx.debug_bounds(selector).expect(selector);
    assert!(
        !revealed_whole(form, body, room)
            && form.top() < body.bottom()
            && form.bottom() > body.top(),
        "{at}: the body {body:?} cuts the form {form:?} as the panel closes"
    );
    escape(cx);
    assert!(
        !cx.update(|window, cx| window.has_active_dialog(cx)),
        "{at}: Escape closes the panel"
    );
    assert!(
        panel.read_with(cx, |panel, _| panel.review.held.is_some()),
        "{at}: closing holds the form"
    );
    review::BODY_FRAMES.set(Some(Vec::new()));
    crate::copy_feedback::tests::click(cx, "pull-requests");
    settle_panel(app, cx).await;
    frames(cx);
    let drawn = review::BODY_FRAMES.take().expect("watched");
    assert!(
        cx.update(|window, _| focus.is_focused(window)),
        "{at}: the form takes focus back"
    );
    assert!(!drawn.is_empty(), "{at}: the reopened panel drew no frame");
    for (index, frame) in drawn.iter().enumerate() {
        let shown = frame
            .parts
            .iter()
            .find(|(drawn, _)| drawn == review::FOCUSED_FORM)
            .map(|(_, bounds)| *bounds)
            .unwrap_or_else(|| panic!("{at}: frame {index} draws the form"));
        assert!(
            revealed_whole(shown, frame.view, room),
            "{at}: frame {index} draws the form {shown:?} whole in {:?}",
            frame.view
        );
    }
}

/// A review summary or reply composer that held focus as the panel closed, cut by the
/// body's edge, is whole in the first frame the reopened panel paints: neither lies in a
/// part of the body, so its mark stood idle while reveals waited, and the form was whole
/// only from the frame after the phase ended. The summary at the sweep's sizes
/// ([`REVEAL_SIZES`]), a long notice making the body overflow at each, and the reply
/// composer, a padded pane, in 461 px windows tall enough to hold it whole, its open
/// conversation standing a notice above the body rather than among the content.
#[gpui::test]
async fn reopening_draws_a_held_form_the_body_cut_whole_in_its_first_frame(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let notice = (0..80)
        .map(|line| format!("Line {line} of a notice that makes the body overflow."))
        .collect::<Vec<_>>()
        .join("\n");
    for (interface, width, height) in REVEAL_SIZES {
        let at = format!("the summary at {interface} pt in {width} × {height}");
        show_surface(
            (&app, &panel, &pull, &[]),
            Surface::Review,
            (interface, width, height),
            cx,
        )
        .await;
        cx.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.notice = Some(notice.clone());
                cx.notify();
            })
        });
        settle_panel(&app, cx).await;
        let (focus, room) = cx.update(|_, cx| {
            (
                panel.read(cx).body.read(cx).focus_handle(cx),
                appearance::button_ring_room(cx),
            )
        });
        assert_held_form_reopens_whole(
            (&app, &panel),
            "github-review-summary",
            &focus,
            room,
            &at,
            cx,
        )
        .await;
        escape(cx);
        cx.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.notice = None;
                cx.notify();
            })
        });
        cx.update(|window, cx| app.update(cx, |app, cx| app.open_github(window, cx)));
        settle_panel(&app, cx).await;
    }
    for (interface, height) in [(13u8, 640.), (18, 900.)] {
        let at = format!("the reply composer at {interface} pt in 461 × {height}");
        show_surface(
            (&app, &panel, &pull, &[]),
            Surface::Overview,
            (interface, 461., height),
            cx,
        )
        .await;
        cx.update(|window, cx| {
            panel.update(cx, |panel, cx| {
                let target = panel.conversations.threads[0].target.clone();
                panel.begin_reply(target, window, cx);
            })
        });
        settle_panel(&app, cx).await;
        let (focus, room) = cx.update(|window, cx| {
            (
                panel.read(cx).conversations.input.read(cx).focus_handle(cx),
                review::reveal_room(window, cx),
            )
        });
        assert_held_form_reopens_whole(
            (&app, &panel),
            "github-reply-composer",
            &focus,
            room,
            &at,
            cx,
        )
        .await;
        cx.update(|_, cx| panel.update(cx, |panel, _| panel.conversations.active = None));
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// With a single page of files both pager buttons are disabled and no stop reveals the
/// page label, so the Files list's accessible name carries the page reading; a further
/// page drops it, its pager then a stop that reveals the label. The name is all that
/// changes: the list stays one Tab stop and draws nothing new.
#[gpui::test]
async fn the_files_lists_name_carries_the_single_page_reading(cx: &mut TestAppContext) {
    use crate::native_accessibility::written;
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let captured = pull.capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let files = Client(UiTransport::Fixture { moved: false })
        .files(&captured, 1, &OperationControl::default())
        .unwrap()
        .items;
    show_surface(
        (&app, &panel, &pull, &files),
        Surface::Changes,
        (13, 1480., 800.),
        cx,
    )
    .await;
    let name = |cx: &mut VisualTestContext| {
        written::forget();
        crate::tags::tests::draw(cx);
        written::get("github-file-focus").and_then(|list| list.node.label().map(str::to_owned))
    };
    cx.update(|_, cx| {
        panel.update(cx, |panel, cx| {
            panel.review.file_page = 1;
            panel.review.files_next = false;
            cx.notify();
        })
    });
    assert_eq!(
        name(cx).as_deref(),
        Some("Pull request changed files, page 1 of 1"),
        "a single page's list carries the page reading"
    );
    cx.update(|_, cx| {
        panel.update(cx, |panel, cx| {
            panel.review.files_next = true;
            cx.notify();
        })
    });
    assert_eq!(
        name(cx).as_deref(),
        Some("Pull request changed files"),
        "a further page leaves the reading to the pager's stop"
    );
    let page = cx
        .debug_bounds("github-files-page")
        .expect("the page label");
    assert!(page.size.width > px(0.), "the page label still draws");
    // Before a page has loaded, or where reading it failed, there is no page to name.
    cx.update(|_, cx| {
        panel.update(cx, |panel, cx| {
            panel.review.files_next = false;
            panel.review.files.clear();
            panel.review.selected_file = None;
            cx.notify();
        })
    });
    assert_eq!(
        name(cx).as_deref(),
        Some("Pull request changed files"),
        "no page loaded, no page reading"
    );
}

/// A live drag keeps Send and Keep editing whole in the body's view while either holds
/// focus: a comment's confirmation at 13 pt and at 18 pt, where the two stand on two rows,
/// as a 461 px window shrinks from 973 to about 490 px tall, every frame of each step. Only the focused region's reveal ran from the
/// frame's layout, and the row's part reveals after paint only after a key, so with focus
/// placed on either Button the body's foot came to cut them.
#[gpui::test]
async fn a_live_drag_keeps_send_whole_while_it_or_keep_editing_holds_focus(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    for (interface, id) in [13u8, 18]
        .into_iter()
        .flat_map(|size| ["github-confirm-send", "github-edit-submission"].map(|id| (size, id)))
    {
        open_confirmation(
            (&panel, &pull),
            confirmed_comment(),
            (interface, 461., 973.),
            cx,
        );
        for _ in 0..3 {
            crate::width_walk::frame(cx);
        }
        let focus = panel
            .read_with(cx, |panel, _| panel.review.buttons.kept(id))
            .expect(id);
        cx.update(|window, cx| focus.focus(window, cx));
        for _ in 0..3 {
            crate::width_walk::frame(cx);
        }
        confirm_frames();
        for step in 1..=8 {
            let height = 973. - 60. * step as f32;
            let at = format!("{id} at {interface} pt, {height} px tall");
            cx.simulate_resize(size(px(461.), px(height)));
            cx.executor().run_until_parked();
            crate::width_walk::frame(cx);
            let frames = confirm_frames();
            assert!(!frames.is_empty(), "{at}: the confirmation draws");
            for (index, frame) in frames.iter().enumerate() {
                let (actions, body) = (frame.actions, frame.body);
                assert!(
                    actions.top() >= body.top() - px(0.5)
                        && actions.bottom() <= body.bottom() + px(0.5),
                    "{at}: frame {index} draws Send and Keep editing {actions:?} whole in \
                     the body {body:?}"
                );
            }
            assert!(
                cx.update(|window, _| focus.is_focused(window)),
                "{at}: focus stays"
            );
        }
        cx.update(|_, cx| panel.update(cx, |panel, _| panel.confirm = None));
        for _ in 0..2 {
            crate::width_walk::frame(cx);
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A body the person wheeled away from the confirmation stays where it is through a change
/// of the view's size alone: with the region focused or, after Tab, Send, at 13 pt in a
/// 461 × 490 window, wheeled to its top with the confirmation below its foot, neither a
/// resize nor a change of the text size brings the body back. Only a change of focus
/// reveals what the person wheeled away from.
#[gpui::test]
async fn a_body_wheeled_away_from_the_confirmation_stays_through_a_resize(cx: &mut TestAppContext) {
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let (scroll, region) = panel.read_with(cx, |panel, _| {
        (
            panel.review.body_scroll.clone(),
            panel.conversations.confirm_focus.clone(),
        )
    });
    let frames = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            crate::width_walk::frame(cx);
        }
    };
    for on_send in [false, true] {
        for resize in [true, false] {
            let at = format!(
                "{} through {}",
                if on_send { "Send" } else { "the region" },
                if resize { "a resize" } else { "a text size" }
            );
            open_confirmation((&panel, &pull), confirmed_comment(), (13, 461., 490.), cx);
            frames(cx);
            assert!(
                scroll.offset().y < px(0.),
                "{at}: the opening confirmation scrolled the body"
            );
            let focus = if on_send {
                cx.simulate_keystrokes("tab");
                frames(cx);
                panel
                    .read_with(cx, |panel, _| {
                        panel.review.buttons.kept("github-confirm-send")
                    })
                    .expect("Send")
            } else {
                region.clone()
            };
            assert!(
                cx.update(|window, _| focus.is_focused(window)),
                "{at}: focus is where the walk put it"
            );
            let body = cx.debug_bounds("github-panel").expect("the body");
            cx.simulate_event(ScrollEvent {
                position: body.origin + point(px(2.), px(2.)),
                delta: ScrollDelta::Pixels(point(px(0.), px(5000.))),
                modifiers: Modifiers::default(),
                touch_phase: TouchPhase::Moved,
                source: Default::default(),
            });
            frames(cx);
            assert_eq!(scroll.offset().y, px(0.), "{at}: the wheel reaches the top");
            let (body, send) = (
                cx.debug_bounds("github-panel").expect("the body"),
                cx.debug_bounds("github-confirm-send").expect("Send"),
            );
            assert!(
                send.top() >= body.bottom(),
                "{at}: the wheel took Send {send:?} out of the body {body:?}"
            );
            if resize {
                cx.simulate_resize(size(px(461.), px(540.)));
                cx.executor().run_until_parked();
            } else {
                crate::focus_ring::sweep::interface_size(cx, 15);
            }
            frames(cx);
            assert_eq!(
                scroll.offset().y,
                px(0.),
                "{at}: the body stays where the person wheeled it"
            );
            assert!(
                cx.update(|window, _| focus.is_focused(window)),
                "{at}: focus stays"
            );
            cx.update(|_, cx| panel.update(cx, |panel, _| panel.confirm = None));
            frames(cx);
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// An opening confirmation draws Send and Keep editing whole in its first frame at every
/// size the sweep uses ([`REVEAL_SIZES`]), its region focused: a short comment and a long
/// reply, the frame that first draws it included (a short comment whose body's foot falls
/// inside the Buttons' 28 px band is cut there otherwise, the reveal landing a frame late).
#[gpui::test]
async fn an_opening_confirmation_draws_send_whole_in_its_first_frame(cx: &mut TestAppContext) {
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let opens: [fn() -> Confirmation; 2] = [confirmed_comment, || confirmed_long_reply(60)];
    for size in REVEAL_SIZES {
        for open in opens {
            open_confirmation((&panel, &pull), open(), size, cx);
            for _ in 0..3 {
                crate::width_walk::frame(cx);
            }
            let frames = confirm_frames();
            let rooms = cx.update(|window, cx| {
                (
                    appearance::button_ring_room(cx),
                    review::reveal_room(window, cx),
                )
            });
            assert!(!frames.is_empty(), "{size:?}: the confirmation draws");
            assert_confirmation_settled(&format!("{size:?}"), &frames, rooms);
            cx.update(|_, cx| panel.update(cx, |panel, _| panel.confirm = None));
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Reopened by a click on the header's Pull requests onto Files' patch, which held focus as
/// Escape closed the panel, the panel draws the patch whole with its ring's room in every
/// frame it paints, the first among them, where the patch keeps focus: at 13 and 18 pt in
/// a 461 × 490 window with the body scrolled until one of its edges runs through the
/// patch as the panel closes, and with the patch whole at the body's foot as it closes in
/// a 461 × 490 window, which a 461 × 420 one cuts at 13 pt while the panel is closed, and a
/// 380 × 490 one at 18 pt, its text wrapped again above the patch. The reopened body
/// revealed the patch only once a frame had found it drawn, so the patch came into view in
/// the third or fourth frame, cut at the body's foot in the frames before.
#[gpui::test]
async fn every_frame_of_a_reopen_draws_the_held_patch_whole(cx: &mut TestAppContext) {
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let captured = pull.capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let files = Client(UiTransport::Fixture { moved: false })
        .files(&captured, 1, &OperationControl::default())
        .unwrap()
        .items;
    let (patch, scroll) = panel.read_with(cx, |panel, _| {
        (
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
    let focused = |cx: &mut VisualTestContext| cx.update(|window, _| patch.is_focused(window));
    let whole = |part: Bounds<Pixels>, view: Bounds<Pixels>| {
        part.top() - room >= view.top() - px(0.5) && part.bottom() + room <= view.bottom() + px(0.5)
    };
    // Each case: its text size, whether the body cuts the patch as the panel closes, and
    // the window's size as it reopens.
    for (interface, cut, (width, height)) in [
        (13u8, true, (461., 490.)),
        (18, true, (461., 490.)),
        (13, false, (461., 420.)),
        (18, false, (380., 490.)),
    ] {
        let at = format!("{interface} pt, reopened in {width} × {height}");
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
                panel.focus_visible_section(window, cx);
            })
        });
        settle_panel(&app, cx).await;
        frames(cx);
        for _ in 0..12 {
            if focused(cx) {
                break;
            }
            cx.simulate_keystrokes("tab");
            frames(cx);
        }
        assert!(focused(cx), "{at}: Tab reaches the patch");
        let body = cx.debug_bounds("github-panel").expect("the body");
        let shown = cx.debug_bounds("github-part-patch").expect("the patch");
        assert!(
            whole(shown, body),
            "{at}: Tab shows the patch {shown:?} whole in {body:?}"
        );
        // The body moved so that its foot, or else its top, runs through the patch's
        // middle, or so that the patch lies whole at its foot, which a shorter window cuts.
        let (y, max) = (scroll.offset().y, scroll.max_offset().y);
        let target = if cut {
            let (down, up) = (
                body.bottom() - shown.center().y,
                shown.center().y - body.top(),
            );
            if y + down <= px(0.) { y + down } else { y - up }
        } else if width < 461. {
            // The text wrapped again lowers the patch, by about 185 px here, so the panel
            // closes with it where the narrower body still shows its top, cut at the foot
            // (some 51 px below the body's top at 461 px): wholly out of view it would lose
            // focus rather than be revealed. Measured at that width.
            cx.simulate_resize(size(px(width), px(height)));
            frames(cx);
            let view = cx.debug_bounds("github-panel").expect("the body");
            let lower = cx.debug_bounds("github-part-patch").expect("the patch");
            let content = lower.top() - view.top() - scroll.offset().y;
            cx.simulate_resize(size(px(461.), px(490.)));
            frames(cx);
            view.size.height - px(30.) - content
        } else {
            y + (body.bottom() - room - shown.bottom())
        };
        assert!(
            target <= px(0.) && target >= -max,
            "{at}: the body scrolls from {y:?} to {target:?} within {max:?}"
        );
        scroll.set_offset(point(px(0.), target));
        frames(cx);
        let closed = scroll.offset().y;
        let shown = cx.debug_bounds("github-part-patch").expect("the patch");
        assert!(
            whole(shown, body) != cut && shown.top() < body.bottom() && shown.bottom() > body.top(),
            "{at}: the body {body:?} shows the patch {shown:?} as the panel closes"
        );
        escape(cx);
        assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
        cx.simulate_resize(size(px(width), px(height)));
        frames(cx);
        review::BODY_FRAMES.set(Some(Vec::new()));
        crate::copy_feedback::tests::click(cx, "pull-requests");
        settle_panel(&app, cx).await;
        frames(cx);
        let drawn = review::BODY_FRAMES.take().expect("watched");
        assert!(
            focused(cx),
            "{at}: the patch, in the body's view as the panel closed, keeps focus"
        );
        assert!(
            drawn.len() >= 4,
            "{at}: the reopened panel drew {} frames",
            drawn.len()
        );
        for (index, frame) in drawn.iter().enumerate() {
            let (_, part) = frame
                .parts
                .iter()
                .find(|(name, _)| name == "patch")
                .unwrap_or_else(|| panic!("{at}: frame {index} draws the patch: {frame:?}"));
            assert!(
                whole(*part, frame.view),
                "{at}: frame {index} draws the patch {part:?} whole in {:?}",
                frame.view
            );
        }
        if !cut {
            // The shorter window's body is shorter than the one the panel closed in, and
            // the narrower window's is narrower, with the patch lower in it.
            let first = drawn[0].view;
            assert!(
                first.size.height < body.size.height || first.size.width < body.size.width,
                "{at}: the body {first:?} is smaller than it closed at {body:?}"
            );
            // Where the body closed, the resized panel cuts the patch, so the first frame
            // moves the body.
            assert_ne!(
                scroll.offset().y,
                closed,
                "{at}: the reopened body moves to the patch"
            );
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A confirmation a test opens, by what it confirms, and how it is made.
type Confirming = (&'static str, fn() -> Confirmation);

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

/// The text sizes and window sizes the confirmation's one stop is walked at
/// ([`the_confirmation_is_one_stop_whole_beside_send_at`]), in the order one test walked
/// them. Each is one test now, its own slice of this list below.
const ONE_STOP_SIZES: [(u8, f32, f32); 4] = [
    (13, 1480., 973.),
    (18, 461., 490.),
    (13, 461., 490.),
    (18, 1480., 973.),
];

/// The slice of [`ONE_STOP_SIZES`] each part of the walk runs, in the list's order;
/// `the_parts_of_the_one_stop_walk_run_each_size_once` holds them to the list.
const ONE_STOP_AT_13_PT_IN_1480_BY_973: std::ops::Range<usize> = 0..1;

const ONE_STOP_AT_18_PT_IN_461_BY_490: std::ops::Range<usize> = 1..2;

const ONE_STOP_AT_13_PT_IN_461_BY_490: std::ops::Range<usize> = 2..3;

const ONE_STOP_AT_18_PT_IN_1480_BY_973: std::ops::Range<usize> = 3..4;

/// The outbound confirmation's one Tab stop is the region that scrolls its destination and
/// text: at 13 and 18 pt in 1,480 × 973 and 461 × 490 windows, for a comment and
/// for a long reply whose destination names every node ID, a walk with Tab and one with
/// Shift+Tab round the panel's Review each meet the region once, its ring whole on the edge
/// of the room around it, with Send and Keep editing whole in the body's view below it, and
/// every other stop's ring whole too (`focus_ring::sweep`). Shown whole, the confirmation
/// was the stop, 446 px tall at 18 pt in a 461 × 490 window, where the body is about 265 px,
/// so no reveal could draw its ring whole; made without a Tab stop, its handle let both walks
/// pass over it.
///
/// Walked at `sizes`, a slice of [`ONE_STOP_SIZES`], on a panel of its own: one test a
/// size, since the sixteen walks in one test took 86.4 s on a hosted runner, against the
/// 120 s at which nextest ends a test.
async fn the_confirmation_is_one_stop_whole_beside_send_at(
    sizes: std::ops::Range<usize>,
    cx: &mut TestAppContext,
) {
    use crate::focus_ring::sweep;
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let region = panel.read_with(cx, |panel, _| panel.conversations.confirm_focus.clone());
    let confirmations: [Confirming; 2] = [
        ("a comment", confirmed_comment),
        ("a long reply", || confirmed_long_reply(40)),
    ];
    let mut failures = Vec::new();
    for (interface, width, height) in ONE_STOP_SIZES[sizes].iter().copied() {
        sweep::interface_size(cx, interface);
        cx.simulate_resize(size(px(width), px(height)));
        for (kind, confirmation) in confirmations {
            for key in ["tab", "shift-tab"] {
                let at =
                    format!("{kind} by {key} at {interface} pt in a {width} × {height} window");
                // The confirmation as Review submission… opens it, its region focused.
                cx.update(|window, cx| {
                    panel.update(cx, |panel, cx| {
                        panel.pull = Some(pull.clone());
                        panel.review.show_list = false;
                        panel.review.section = Section::Review;
                        panel.confirm = Some(confirmation());
                        panel.focus_confirmation(window, cx);
                    })
                });
                cx.executor().run_until_parked();
                let mut met = 0;
                sweep::walk_each(
                    &app,
                    cx,
                    key,
                    &format!(
                        "the GitHub panel's confirmation of {kind} in a {width} × {height} window"
                    ),
                    interface,
                    &mut failures,
                    &mut |cx, stop, ring| {
                        if !cx.update(|window, _| region.is_focused(window)) {
                            return;
                        }
                        met += 1;
                        let edge = cx
                            .debug_bounds("github-confirm-ring")
                            .expect("the ring's room");
                        assert!(
                            ring.iter().any(|outline| outline.whole
                                && sweep::rings_edge(&[outline.bounds], edge)),
                            "{stop}: the region draws its ring whole on {edge:?}, not only {ring:?}"
                        );
                        let body = cx.debug_bounds("github-panel").expect("the body");
                        for shown in [
                            "github-confirm-ring",
                            "github-confirm-send",
                            "github-edit-submission",
                        ] {
                            let drawn = cx.debug_bounds(shown).expect(shown);
                            assert!(
                                drawn.top() >= body.top() - px(0.5)
                                    && drawn.bottom() <= body.bottom() + px(0.5),
                                "{stop}: {shown} {drawn:?} lies whole in the body {body:?}"
                            );
                        }
                    },
                );
                assert_eq!(met, 1, "{at}: the walk meets the region once");
            }
        }
    }
    sweep::assert_whole(failures);
    cx.update(|_, cx| panel.update(cx, |panel, _| panel.confirm = None));
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// [`the_confirmation_is_one_stop_whole_beside_send_at`] 13 pt in a 1,480 × 973 window.
#[gpui::test]
async fn the_confirmation_is_one_stop_whole_beside_send_at_13_pt_in_1480_by_973(
    cx: &mut TestAppContext,
) {
    the_confirmation_is_one_stop_whole_beside_send_at(ONE_STOP_AT_13_PT_IN_1480_BY_973, cx).await;
}

/// [`the_confirmation_is_one_stop_whole_beside_send_at`] 18 pt in a 461 × 490 window.
#[gpui::test]
async fn the_confirmation_is_one_stop_whole_beside_send_at_18_pt_in_461_by_490(
    cx: &mut TestAppContext,
) {
    the_confirmation_is_one_stop_whole_beside_send_at(ONE_STOP_AT_18_PT_IN_461_BY_490, cx).await;
}

/// [`the_confirmation_is_one_stop_whole_beside_send_at`] 13 pt in a 461 × 490 window.
#[gpui::test]
async fn the_confirmation_is_one_stop_whole_beside_send_at_13_pt_in_461_by_490(
    cx: &mut TestAppContext,
) {
    the_confirmation_is_one_stop_whole_beside_send_at(ONE_STOP_AT_13_PT_IN_461_BY_490, cx).await;
}

/// [`the_confirmation_is_one_stop_whole_beside_send_at`] 18 pt in a 1,480 × 973 window.
#[gpui::test]
async fn the_confirmation_is_one_stop_whole_beside_send_at_18_pt_in_1480_by_973(
    cx: &mut TestAppContext,
) {
    the_confirmation_is_one_stop_whole_beside_send_at(ONE_STOP_AT_18_PT_IN_1480_BY_973, cx).await;
}

/// The four parts of the confirmation's walk run [`ONE_STOP_SIZES`] between them, each
/// size once and in the list's order, and each part runs one size at least: a size added
/// to the list that no part takes fails here, as does one two parts take.
#[test]
fn the_parts_of_the_one_stop_walk_run_each_size_once() {
    let parts = [
        ONE_STOP_AT_13_PT_IN_1480_BY_973,
        ONE_STOP_AT_18_PT_IN_461_BY_490,
        ONE_STOP_AT_13_PT_IN_461_BY_490,
        ONE_STOP_AT_18_PT_IN_1480_BY_973,
    ];
    assert!(
        parts.iter().all(|part| !part.is_empty()),
        "a part runs no size: {parts:?}"
    );
    let run: Vec<_> = parts
        .into_iter()
        .flat_map(|part| ONE_STOP_SIZES[part].iter().copied())
        .collect();
    assert_eq!(run, ONE_STOP_SIZES);
}

/// Reopening draws no confirmation, so focus held on its region, Send or Keep editing as
/// Escape closed the panel goes to Review's first stop, there from the first frame the
/// reopened panel draws. The reopen once gave it back to the handle the panel still kept,
/// which nothing drew, and it sat there for two frames before the fallback moved it.
#[gpui::test]
async fn reopening_gives_no_focus_to_the_confirmation_it_drops(cx: &mut TestAppContext) {
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let summary = cx.read(|cx| panel.read(cx).body.read(cx).focus_handle(cx));
    let frames = |cx: &mut VisualTestContext| {
        for _ in 0..4 {
            crate::width_walk::frame(cx);
        }
    };
    for control in [
        "github-confirm-region",
        "github-confirm-send",
        "github-edit-submission",
    ] {
        let at = format!("closed with focus on {control}");
        open_confirmation((&panel, &pull), confirmed_comment(), (13, 1480., 973.), cx);
        frames(cx);
        let focus = panel.read_with(cx, |panel, _| match control {
            "github-confirm-region" => panel.conversations.confirm_focus.clone(),
            button => panel
                .review
                .buttons
                .kept(button)
                .unwrap_or_else(|| panic!("the panel keeps {button}'s handle")),
        });
        cx.update(|window, cx| focus.focus(window, cx));
        frames(cx);
        assert!(
            cx.update(|window, _| focus.is_focused(window)),
            "{at}: the control holds focus"
        );
        escape(cx);
        assert!(
            !cx.update(|window, cx| window.has_active_dialog(cx)),
            "{at}: Escape closes the panel"
        );
        assert!(
            panel.read_with(cx, |panel, _| panel.review.held.is_none()),
            "{at}: closing holds none of the confirmation's controls"
        );
        review::BODY_FRAMES.set(Some(Vec::new()));
        cx.update(|window, cx| app.update(cx, |app, cx| app.open_github(window, cx)));
        settle_panel(&app, cx).await;
        frames(cx);
        let drawn = review::BODY_FRAMES.take().expect("watched");
        assert!(
            drawn.len() >= 2,
            "{at}: the reopened panel drew {} frames",
            drawn.len()
        );
        for (index, frame) in drawn.iter().enumerate() {
            assert_eq!(
                frame.focused.as_ref(),
                Some(&summary),
                "{at}: frame {index} draws focus on Review's first stop"
            );
        }
        assert!(
            cx.update(|window, _| summary.is_focused(window)),
            "{at}: focus stays on Review's first stop"
        );
        assert!(
            cx.debug_bounds("github-confirm-send").is_none(),
            "{at}: the reopened panel draws no confirmation"
        );
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The confirmation's region scrolls by keys while it holds focus, under its own key
/// context: at 13 and 18 pt in 1,480 × 973 and 461 × 490 windows, a reply whose
/// destination names every node ID and whose text runs past the region opens at its top;
/// Down and Up move it a line, Page Down to its end, where its last line ends at the region's
/// foot, End stays there and Home goes back to its top, focus staying on the region and Send
/// whole in the body's view. The region is a group named for what it confirms that
/// holds the destination, with the full head and base commit IDs and every node ID, and the
/// text.
#[gpui::test]
async fn the_confirmation_region_scrolls_a_long_reply_by_keys(cx: &mut TestAppContext) {
    use crate::native_accessibility::written;
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let (region, scroll) = panel.read_with(cx, |panel, _| {
        (
            panel.conversations.confirm_focus.clone(),
            panel.conversations.confirm_scroll.clone(),
        )
    });
    let frames = |cx: &mut VisualTestContext| {
        for _ in 0..4 {
            crate::width_walk::frame(cx);
        }
    };
    let near = |a: Pixels, b: Pixels| (a - b).abs() <= px(0.01);
    for (interface, width, height) in [
        (13, 1480., 973.),
        (18, 461., 490.),
        (13, 461., 490.),
        (18, 1480., 973.),
    ] {
        let at = format!("{interface} pt in a {width} × {height} window");
        crate::focus_ring::sweep::interface_size(cx, interface);
        cx.simulate_resize(size(px(width), px(height)));
        let confirmation = confirmed_long_reply(60);
        let Action::Reply { target, .. } = &confirmation.action else {
            unreachable!("a reply")
        };
        let target = target.clone();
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
        written::forget();
        frames(cx);

        let group = written::get("github-confirm-region").expect("the region's node");
        assert_eq!(
            group.node.role(),
            Role::Group,
            "{at}: the region is a group"
        );
        assert_eq!(
            group.node.label(),
            Some("Confirm the reply: its destination and what Send sends"),
            "{at}: named for what it confirms"
        );
        for held in ["github-confirm-destination", "github-confirm-text"] {
            assert!(
                written::lies_in(held, "github-confirm-region"),
                "{at}: the region holds {held}"
            );
        }
        // The guidance: in the region after the destination at 18 pt in the narrow window,
        // where the body cannot hold it beside the buttons and the region's two lines, and
        // below the region, above Send, at 13 pt in the wide one.
        let mut place = |selector: &'static str| cx.debug_bounds(selector).expect(selector);
        let (destination, guidance, ring, sent) = (
            place("github-confirm-destination"),
            place("github-confirm-guidance"),
            place("github-confirm-ring"),
            place("github-confirm-send"),
        );
        let within = written::lies_in("github-confirm-guidance", "github-confirm-region");
        let narrow = width < 1000.;
        if interface == 18 && narrow {
            assert!(within, "{at}: the region holds the guidance");
            assert!(
                guidance.top() >= destination.bottom(),
                "{at}: the guidance {guidance:?} follows the destination {destination:?}"
            );
        } else if interface == 13 && !narrow {
            assert!(!within, "{at}: the guidance stands outside the region");
            assert!(
                guidance.top() >= ring.bottom() && guidance.bottom() <= sent.top(),
                "{at}: the guidance {guidance:?} stands below the region's ring {ring:?}, \
                 above Send {sent:?}"
            );
        }
        let destination = written::get("github-confirm-destination")
            .and_then(|text| text.node.value().map(str::to_owned))
            .expect("the destination's text");
        assert_eq!(target.pull.head.sha.len(), 40, "a full commit ID");
        for identity in [
            &target.pull.head.sha,
            &target.pull.base.sha,
            &target.account_id,
            &target.repository_id,
            &target.pull_id,
            &target.thread_id,
        ] {
            assert!(
                destination.contains(identity.as_str()),
                "{at}: the destination names {identity} whole: {destination}"
            );
        }

        let send = |cx: &mut VisualTestContext, after: &str| {
            let body = cx.debug_bounds("github-panel").expect("the body");
            let drawn = cx.debug_bounds("github-confirm-send").expect("Send");
            assert!(
                drawn.top() >= body.top() - px(0.5) && drawn.bottom() <= body.bottom() + px(0.5),
                "{at}, after {after}: Send {drawn:?} lies whole in the body {body:?}"
            );
            assert!(
                cx.update(|window, _| region.is_focused(window)),
                "{at}, after {after}: the region keeps focus"
            );
        };
        let end = scroll.max_offset().y;
        assert!(end > px(0.), "{at}: the reply runs past the region");
        assert!(
            near(scroll.offset().y, px(0.)),
            "{at}: the region opens at its top"
        );
        send(cx, "opening");
        let line = panel.read_with(cx, |panel, _| panel.conversations.confirm_fit.get().line);
        assert!(line > px(0.), "{at}: the line measured");
        cx.simulate_keystrokes("down");
        frames(cx);
        assert!(
            near(scroll.offset().y, -line),
            "{at}: Down moves a line: {:?}",
            scroll.offset()
        );
        cx.simulate_keystrokes("up");
        frames(cx);
        assert!(near(scroll.offset().y, px(0.)), "{at}: Up moves it back");
        let mut presses = 0;
        while !near(scroll.offset().y, -end) && presses < 100 {
            cx.simulate_keystrokes("pagedown");
            frames(cx);
            presses += 1;
        }
        assert!(
            near(scroll.offset().y, -end),
            "{at}: Page Down reaches the end"
        );
        let (shown, text) = (
            cx.debug_bounds("github-confirm-region")
                .expect("the region"),
            cx.debug_bounds("github-confirm-text").expect("the text"),
        );
        assert!(
            (text.bottom() - shown.bottom()).abs() <= px(0.5),
            "{at}: the reply's last line ends at the region's foot: {text:?} in {shown:?}"
        );
        send(cx, "Page Down");
        cx.simulate_keystrokes("end");
        frames(cx);
        assert!(near(scroll.offset().y, -end), "{at}: End stays at the end");
        cx.simulate_keystrokes("pageup");
        frames(cx);
        assert!(scroll.offset().y > -end, "{at}: Page Up moves back a page");
        cx.simulate_keystrokes("home");
        frames(cx);
        assert!(
            near(scroll.offset().y, px(0.)),
            "{at}: Home returns to the top"
        );
        send(cx, "Home");
    }
    cx.update(|_, cx| panel.update(cx, |panel, _| panel.confirm = None));
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The confirmation's region never takes less than two of its lines: at 18 pt in a
/// 461 × 300 window, where the body's 120 px floor leaves less room than the confirmation's
/// buttons alone take, a long reply's region is two of its 12 pt lines tall.
#[gpui::test]
async fn the_confirmation_region_keeps_two_lines_in_a_short_body(cx: &mut TestAppContext) {
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    open_confirmation(
        (&panel, &pull),
        confirmed_long_reply(40),
        (18, 461., 300.),
        cx,
    );
    for _ in 0..4 {
        crate::width_walk::frame(cx);
    }
    let line = panel.read_with(cx, |panel, _| panel.conversations.confirm_fit.get().line);
    assert!(line > px(20.), "a 12 pt line at 18 pt: {line:?}");
    let region = cx
        .debug_bounds("github-confirm-region")
        .expect("the region");
    assert!(
        (region.size.height - line * 2.).abs() <= px(0.5),
        "the region is two {line:?} lines tall: {:?}",
        region.size.height
    );
    cx.update(|_, cx| panel.update(cx, |panel, _| panel.confirm = None));
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The confirmation's frames drawn since the last take ([`conversations::ConfirmFrame`]).
fn confirm_frames() -> Vec<conversations::ConfirmFrame> {
    conversations::CONFIRM_FRAMES.with(|frames| frames.take())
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
    confirm_frames();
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

/// Every frame the confirmation draws as it opens lays its region out at the height it
/// settles at, its ring and Send and Keep editing fitting the body's view together, and the
/// settled frame draws Send and Keep editing whole in that view: a comment's in a new panel
/// at 13 pt in a 1,480 × 973 window, which, laid out before any confirmation had been
/// measured, took the whole room the body leaves, and a short comment's right after a long
/// reply's at that size and at 18 pt in a 461 × 490 window, which opened as tall as the
/// reply's, sized from what the reply held.
#[gpui::test]
async fn a_confirmation_lays_its_region_out_at_its_own_height_from_its_first_frame(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let opens: [Opening; 5] = [
        (
            "a comment in a new panel",
            confirmed_comment,
            (13, 1480., 973.),
        ),
        (
            "a long reply",
            || confirmed_long_reply(60),
            (13, 1480., 973.),
        ),
        ("a comment after it", confirmed_comment, (13, 1480., 973.)),
        (
            "a long reply",
            || confirmed_long_reply(60),
            (18, 461., 490.),
        ),
        ("a comment after it", confirmed_comment, (18, 461., 490.)),
    ];
    for (kind, confirmation, (interface, width, height)) in opens {
        let at = format!("{kind} at {interface} pt in a {width} × {height} window");
        open_confirmation(
            (&panel, &pull),
            confirmation(),
            (interface, width, height),
            cx,
        );
        for _ in 0..4 {
            crate::width_walk::frame(cx);
        }
        let frames = confirm_frames();
        let settled = *frames.last().expect("the confirmation draws");
        let (room, reveal) = cx.update(|window, cx| {
            (
                appearance::button_ring_room(cx),
                review::reveal_room(window, cx),
            )
        });
        let region = |frame: &conversations::ConfirmFrame| frame.ring.size.height - room * 2.;
        for (index, frame) in frames.iter().enumerate() {
            assert!(
                (region(frame) - region(&settled)).abs() <= px(0.5),
                "{at}: frame {index} lays the region out {:?} tall, not the {:?} it settles at",
                region(frame),
                region(&settled)
            );
            let together = frame.actions.bottom() - frame.ring.top();
            assert!(
                together <= frame.body.size.height - reveal * 2. + px(0.5),
                "{at}: frame {index}: the region's ring and Send and Keep editing, {together:?} \
                 together, fit the body's {:?} view",
                frame.body.size.height
            );
        }
        let body = cx.debug_bounds("github-panel").expect("the body");
        for shown in ["github-confirm-send", "github-edit-submission"] {
            let drawn = cx.debug_bounds(shown).expect(shown);
            assert!(
                drawn.top() >= body.top() - px(0.5) && drawn.bottom() <= body.bottom() + px(0.5),
                "{at}: {shown} {drawn:?} lies whole in the body {body:?}"
            );
        }
    }
    cx.update(|_, cx| panel.update(cx, |panel, _| panel.confirm = None));
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A window made only shorter lays the confirmation's region out for the body it draws
/// in: with a long reply's region focused at 13 pt in a 1,480 × 973 window, every frame
/// drawn as the window becomes 1,480 × 486, the first included, draws Send and Keep
/// editing inside the body, where nothing in the confirmation rewraps. Sized from the view
/// the last frame drew, the region kept its 612 px for the 290 px body, Send below its
/// foot, until some other frame drew.
#[gpui::test]
async fn a_shorter_window_lays_the_confirmation_out_for_its_body_at_once(cx: &mut TestAppContext) {
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    open_confirmation(
        (&panel, &pull),
        confirmed_long_reply(80),
        (13, 1480., 973.),
        cx,
    );
    for _ in 0..6 {
        crate::width_walk::frame(cx);
    }
    let inside = |frame: &conversations::ConfirmFrame| {
        frame.actions.top() >= frame.body.top() - px(0.5)
            && frame.actions.bottom() <= frame.body.bottom() + px(0.5)
    };
    let before = confirm_frames();
    assert!(
        before.last().is_some_and(inside),
        "Send and Keep editing lie in the body before the resize: {:?}",
        before.last()
    );
    // Height only: the width stays, so nothing in the confirmation rewraps.
    cx.simulate_resize(size(px(1480.), px(486.)));
    cx.executor().run_until_parked();
    crate::width_walk::frame(cx);
    let frames = confirm_frames();
    assert!(
        !frames.is_empty(),
        "the shorter window draws the confirmation"
    );
    for (index, frame) in frames.iter().enumerate() {
        assert!(
            inside(frame),
            "frame {index} after the resize: Send and Keep editing {:?} lie in the body {:?}",
            frame.actions,
            frame.body
        );
    }
    cx.update(|_, cx| panel.update(cx, |panel, _| panel.confirm = None));
}

/// Asserts that each of `frames`, the confirmation's frames since something changed, draws
/// the confirmation in the form the last one settles in: the guidance in the same place, in
/// the region or below it, and the region, inside `room` for its ring, at the same height.
fn assert_confirmation_form_settled(
    at: &str,
    frames: &[conversations::ConfirmFrame],
    room: Pixels,
) {
    let settled = *frames
        .last()
        .unwrap_or_else(|| panic!("{at}: the confirmation draws"));
    let region = |frame: &conversations::ConfirmFrame| frame.ring.size.height - room * 2.;
    let place = |frame: &conversations::ConfirmFrame| {
        if frame.inside {
            "in the region"
        } else {
            "below the region"
        }
    };
    for (index, frame) in frames.iter().enumerate() {
        assert_eq!(
            frame.inside,
            settled.inside,
            "{at}: frame {index} of {} stands the guidance {}, where it settles {}",
            frames.len(),
            place(frame),
            place(&settled)
        );
        assert!(
            (region(frame) - region(&settled)).abs() <= px(0.5),
            "{at}: frame {index} lays the region out {:?} tall, not the {:?} it settles at",
            region(frame),
            region(&settled)
        );
    }
}

/// [`assert_confirmation_form_settled`], the region's ring and Send and Keep editing
/// fitting the body's view together in each of `frames`, with `reveal`, the reveal's room,
/// at either edge, and Send and Keep editing whole in that view in every frame, the first
/// included: the body's reveal of the focused region is decided from the frame's layout,
/// before the frame draws it (DESIGN.md, "Keyboard focus").
fn assert_confirmation_settled(
    at: &str,
    frames: &[conversations::ConfirmFrame],
    rooms: (Pixels, Pixels),
) {
    assert_confirmation_settled_from(at, frames, rooms, 0);
}

/// [`assert_confirmation_settled`], with Send and Keep editing whole in the body's view
/// from frame `first`: frame 0 of a change of the top line above a focused region, which
/// asks for the region's reveal in that frame, so the body moves in the next.
fn assert_confirmation_settled_from(
    at: &str,
    frames: &[conversations::ConfirmFrame],
    (room, reveal): (Pixels, Pixels),
    first: usize,
) {
    assert_confirmation_form_settled(at, frames, room);
    for (index, frame) in frames.iter().enumerate() {
        let (actions, body) = (frame.actions, frame.body);
        let together = actions.bottom() - frame.ring.top();
        assert!(
            together <= body.size.height - reveal * 2. + px(0.5),
            "{at}: frame {index}: the region's ring and Send and Keep editing, {together:?} \
             together, fit the body's {:?} view",
            body.size.height
        );
        let whole = actions.top() >= body.top() - px(0.5)
            && actions.bottom() <= body.bottom() + px(0.5)
            && actions.right() <= body.right() + px(0.5);
        assert!(
            whole || index < first,
            "{at}: frame {index} draws Send and Keep editing {actions:?} whole in the body \
             {body:?}"
        );
    }
}

/// A new panel's first confirmation takes its form in its first frame: at 18 pt in a 461 ×
/// 490 window, a long reply's, the first the panel opens, stands the guidance in the region
/// after the destination in every frame it draws, the first included, lays the region out
/// at the height it settles at and draws Send and Keep editing whole in the body's view
/// in every frame ([`assert_confirmation_settled`]).
/// Laid out from the last frame's measures, of which a new panel has none, its first frame
/// stood the guidance below the region, and the next moved it in.
#[gpui::test]
async fn a_new_panels_first_confirmation_takes_its_form_in_its_first_frame(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    open_confirmation(
        (&panel, &pull),
        confirmed_long_reply(60),
        (18, 461., 490.),
        cx,
    );
    for _ in 0..4 {
        crate::width_walk::frame(cx);
    }
    let at = "a new panel's first confirmation, a long reply, at 18 pt in a 461 × 490 window";
    let frames = confirm_frames();
    assert!(
        frames.last().is_some_and(|frame| frame.inside),
        "{at}: the guidance settles in the region"
    );
    let rooms = cx.update(|window, cx| {
        (
            appearance::button_ring_room(cx),
            review::reveal_room(window, cx),
        )
    });
    assert_confirmation_settled(at, &frames, rooms);
    cx.update(|_, cx| panel.update(cx, |panel, _| panel.confirm = None));
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A window made only narrower lays the confirmation out for its width in the frame that
/// draws it: with a long reply's region focused at 13 pt in a 1,480 × 973 window, where the
/// guidance stands below the region, every frame drawn as the window becomes 461 × 973,
/// where the guidance wraps onto more lines, the first included, stands the guidance where
/// it settles, lays the region out at the height it settles at and draws Send and Keep
/// editing whole in the body's view in every frame, the region keeping focus. Laid out
/// from the last frame's measures, the first narrow frame left the guidance the room of its
/// wide lines and laid the region out 612 px tall, where it settles at 573.
#[gpui::test]
async fn a_narrower_window_lays_the_confirmation_out_for_its_width_at_once(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let region = panel.read_with(cx, |panel, _| panel.conversations.confirm_focus.clone());
    open_confirmation(
        (&panel, &pull),
        confirmed_long_reply(80),
        (13, 1480., 973.),
        cx,
    );
    for _ in 0..6 {
        crate::width_walk::frame(cx);
    }
    let wide = cx
        .debug_bounds("github-confirm-guidance")
        .expect("the guidance");
    assert!(
        confirm_frames().last().is_some_and(|frame| !frame.inside),
        "at 13 pt in a 1,480 × 973 window the guidance stands below the region"
    );
    // Width only: the height stays, so only what rewraps changes the room.
    cx.simulate_resize(size(px(461.), px(973.)));
    cx.executor().run_until_parked();
    for _ in 0..4 {
        crate::width_walk::frame(cx);
    }
    let narrow = cx
        .debug_bounds("github-confirm-guidance")
        .expect("the guidance");
    assert!(
        narrow.size.height > wide.size.height + px(0.5),
        "the guidance wraps onto more lines: {wide:?}, then {narrow:?}"
    );
    assert!(
        cx.update(|window, _| region.is_focused(window)),
        "the region keeps focus"
    );
    let rooms = cx.update(|window, cx| {
        (
            appearance::button_ring_room(cx),
            review::reveal_room(window, cx),
        )
    });
    assert_confirmation_settled(
        "a long reply's region focused at 13 pt as the window becomes 461 × 973 from \
         1,480 × 973",
        &confirm_frames(),
        rooms,
    );
    cx.update(|_, cx| panel.update(cx, |panel, _| panel.confirm = None));
}

/// The sentence a test stands on the panel's top line: one line in a 1,480 px window, several
/// in a 461 px one.
const TOP_LINE_NOTICE: &str = "Check the captured conversation and its exact text before you send this reply, and repeat nothing after an uncertain attempt.";

/// Opens the first conversation's reply on `pull`, drafts a reply long enough to run past the
/// confirmation's region, stands `notice` on the top line above the body, and confirms the
/// reply as Review reply… does, its region focused, at `interface` pt in a `width` × `height`
/// window: unlike [`open_confirmation`], with `conversations.active` set, as a real reply's.
fn open_reply_confirmation(
    panel: (&Entity<Panel>, &PullRequest),
    notice: Option<&str>,
    window: (u8, f32, f32),
    cx: &mut VisualTestContext,
) {
    let body = (1..80)
        .map(|line| format!("Line {line} of a reply long enough to run past the region."))
        .collect::<Vec<_>>()
        .join("\n");
    open_reply_confirmation_saying(panel, body, notice, window, cx);
}

/// [`open_reply_confirmation`] for a reply that says `body`.
fn open_reply_confirmation_saying(
    (panel, pull): (&Entity<Panel>, &PullRequest),
    body: String,
    notice: Option<&str>,
    (interface, width, height): (u8, f32, f32),
    cx: &mut VisualTestContext,
) {
    crate::focus_ring::sweep::interface_size(cx, interface);
    cx.simulate_resize(size(px(width), px(height)));
    cx.executor().run_until_parked();
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.pull = Some(pull.clone());
            panel.review.show_list = false;
            panel.review.section = Section::Overview;
            let target = panel.conversations.threads[0].target.clone();
            panel.begin_reply(target, window, cx);
            panel
                .conversations
                .input
                .update(cx, |input, cx| input.set_value(body, window, cx));
            panel.notice = notice.map(Into::into);
            panel.review_reply(window, cx);
            assert!(panel.confirm.is_some(), "the reply is confirmed");
            assert!(
                panel.conversations.active.is_some(),
                "its conversation is open"
            );
        })
    });
    cx.executor().run_until_parked();
}

/// A reply's region keeps its height through a resize that rewraps the top line standing
/// above the body: with a real reply's region focused, its conversation open and a notice on
/// the top line, every frame drawn as the window goes from 1,480 × 973 to 461 × 973 at
/// 13 pt, where the notice wraps onto several lines, and back, the first included, lays the
/// region out at the height it settles at. Read from the height the last frame drew, the
/// first narrow frame's region was the line's new height too tall, the body measured short
/// by as much, the second's as much too short, and the third settled.
#[gpui::test]
async fn a_reply_confirmation_keeps_its_region_as_the_top_line_rewraps(cx: &mut TestAppContext) {
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    open_reply_confirmation(
        (&panel, &pull),
        Some(TOP_LINE_NOTICE),
        (13, 1480., 973.),
        cx,
    );
    let frames = |cx: &mut VisualTestContext| {
        cx.executor().run_until_parked();
        for _ in 0..4 {
            crate::width_walk::frame(cx);
        }
        confirm_frames()
    };
    let rooms = cx.update(|window, cx| {
        (
            appearance::button_ring_room(cx),
            review::reveal_room(window, cx),
        )
    });
    let line = |cx: &mut VisualTestContext| {
        cx.debug_bounds("github-top-line")
            .expect("the top line stands above the body")
            .size
            .height
    };
    frames(cx);
    let wide = line(cx);
    cx.simulate_resize(size(px(461.), px(973.)));
    let narrowing = frames(cx);
    let narrow = line(cx);
    assert!(
        narrow > wide + px(20.),
        "the notice wraps onto more lines: {wide:?}, then {narrow:?}"
    );
    assert_confirmation_settled(
        "a real reply's region focused at 13 pt, a notice on the top line, as the window \
         becomes 461 × 973 from 1,480 × 973",
        &narrowing,
        rooms,
    );
    cx.simulate_resize(size(px(1480.), px(973.)));
    let widening = frames(cx);
    assert_confirmation_settled(
        "a real reply's region focused at 13 pt, a notice on the top line, as the window \
         becomes 1,480 × 973 from 461 × 973",
        &widening,
        rooms,
    );
    cx.update(|_, cx| panel.update(cx, |panel, _| panel.confirm = None));
}

/// Every frame of a resize across the width where Send and Keep editing go from one row to
/// two lays the confirmation out in the form that width decides: at 18 pt, with a long
/// reply's region focused in a window 973 px tall, narrowing by one pixel from the last
/// width that holds them on one row and widening back, each frame, the first included,
/// draws what the form leaves for them, keeps the region at the height it settles at, and
/// draws them whole in the body's view ([`assert_confirmation_settled`]). The width is found by laying them out, so it holds
/// for the font a platform draws them in.
#[gpui::test]
async fn the_confirmation_settles_across_its_buttons_row_boundary(cx: &mut TestAppContext) {
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    open_confirmation(
        (&panel, &pull),
        confirmed_long_reply(60),
        (18, 1480., 973.),
        cx,
    );
    // Whether the window `width` px wide stands Keep editing on a row below Send's.
    let two_rows = |cx: &mut VisualTestContext, width: i32| {
        cx.simulate_resize(size(px(width as f32), px(973.)));
        cx.executor().run_until_parked();
        crate::width_walk::frame(cx);
        let send = cx.debug_bounds("github-confirm-send").expect("Send");
        let keep = cx
            .debug_bounds("github-edit-submission")
            .expect("Keep editing");
        keep.top() > send.top() + px(0.5)
    };
    // Narrower than the half tile, so the bound holds in a narrower platform font too.
    let (mut two, mut one) = (400, 1480);
    assert!(two_rows(cx, two), "two rows at 18 pt in a 400 px window");
    assert!(!two_rows(cx, one), "one row at 18 pt in a 1,480 px window");
    while one - two > 1 {
        let width = (one + two) / 2;
        if two_rows(cx, width) {
            two = width;
        } else {
            one = width;
        }
    }
    let rooms = cx.update(|window, cx| {
        (
            appearance::button_ring_room(cx),
            review::reveal_room(window, cx),
        )
    });
    for (from, to) in [(one, two), (two, one)] {
        let at = format!("as the window goes from {from} to {to} px wide at 18 pt");
        assert_eq!(two_rows(cx, from), from == two, "{at}: the row before");
        for _ in 0..4 {
            crate::width_walk::frame(cx);
        }
        confirm_frames();
        assert_eq!(two_rows(cx, to), to == two, "{at}: the row after");
        for _ in 0..4 {
            crate::width_walk::frame(cx);
        }
        let frames = confirm_frames();
        let form = panel
            .read_with(cx, |panel, _| {
                panel.conversations.confirm_form.borrow().clone()
            })
            .expect("the form decided");
        for (index, frame) in frames.iter().enumerate() {
            assert!(
                (frame.chrome - form.chrome).abs() <= px(0.5),
                "{at}: frame {index} draws {:?} besides its region and guidance, not the \
                 {:?} its form leaves",
                frame.chrome,
                form.chrome
            );
        }
        assert_confirmation_settled(&at, &frames, rooms);
    }
    cx.update(|_, cx| panel.update(cx, |panel, _| panel.confirm = None));
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The busy row keeps Cancel whole inside it, its label wrapping beside the Button: at 18 pt
/// in a 461 × 490 window, for every request the row can be about, above the body with a
/// conversation open and among the content with none. Left on one line, the label pushed
/// Cancel past the row's right edge, and past the window's for most of them.
#[gpui::test]
async fn the_busy_row_keeps_cancel_inside_it_whatever_it_says(cx: &mut TestAppContext) {
    thread_local! {
        static CANCEL: crate::views::TextWidth = const { RefCell::new(None) };
    }
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    open_reply_confirmation((&panel, &pull), None, (18, 461., 490.), cx);
    let width = cx.update(|window, _| {
        crate::placed_button_width(
            crate::label_text_width("Cancel", &CANCEL, window),
            false,
            window,
        )
    });
    let mut outside = Vec::new();
    for pinned in [true, false] {
        let place = if pinned {
            "above the body"
        } else {
            "among the content"
        };
        for kind in RequestKind::ALL {
            cx.update(|_, cx| {
                panel.update(cx, |panel, cx| {
                    panel.pending = true;
                    panel.request = kind;
                    if !pinned {
                        panel.confirm = None;
                        panel.conversations.active = None;
                    }
                    cx.notify();
                })
            });
            cx.executor().run_until_parked();
            for _ in 0..4 {
                crate::width_walk::frame(cx);
            }
            assert_eq!(
                cx.debug_bounds("github-top-line").is_some(),
                pinned,
                "{kind:?}: the row stands {place}"
            );
            let row = cx.debug_bounds("github-busy-row").expect("the busy row");
            let text = cx.debug_bounds("github-busy").expect("its label");
            let cancel = cx.debug_bounds("github-cancel").expect("its Cancel");
            let whole = cancel.size.width >= width - px(0.5)
                && cancel.left() >= row.left()
                && cancel.right() <= row.right()
                && cancel.top() >= row.top()
                && cancel.bottom() <= row.bottom()
                && text.right() <= cancel.left();
            if !whole {
                outside.push(format!(
                    "{kind:?} {place}: row {row:?}, label {text:?}, Cancel {cancel:?}"
                ));
            }
        }
    }
    assert!(
        outside.is_empty(),
        "Cancel ({width:?} wide) leaves its row at 18 pt in 461 × 490: {outside:#?}"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The height the confirmation decides before layout for the top line standing above the
/// body is the height the line is drawn: with a real reply's conversation open, at 13 and
/// 18 pt in 1,480 × 973, 700 × 680 and 461 × 490 windows, for a notice, for a notice with a
/// failure and refused input under it, for the busy row alone and under a notice, with a
/// request's own label and with one that wraps to more lines than any of them beside
/// Cancel, and for a failure too long for half the body, which scrolls under its cap. A
/// frame that changes what the line says keeps the region where it settles too, and from
/// the frame after it, the reveal the change asks for having landed, draws Send and Keep
/// editing whole in the body wherever the line leaves the body room for them beside the
/// region's two lines; a line that leaves too little, only at 18 pt in the 461 × 490
/// window, keeps the form alone. With no conversation open the busy row stands
/// among the content, and none of it is decided.
#[gpui::test]
async fn the_confirmation_decides_the_top_line_it_draws(cx: &mut TestAppContext) {
    const LONG_LABEL: &str = "Waiting for GitHub to answer the request this panel made for \
                              the conversation you opened…";
    type Line = (
        &'static str,
        Option<&'static str>,
        Option<String>,
        Option<DraftIssue>,
        bool,
        Option<&'static str>,
    );
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let lines: [Line; 7] = [
        ("a notice", Some(TOP_LINE_NOTICE), None, None, false, None),
        (
            "a notice, a failure and refused input",
            Some(TOP_LINE_NOTICE),
            Some(TOP_LINE_NOTICE.into()),
            Some(DraftIssue::Destination),
            false,
            None,
        ),
        ("the busy row", None, None, None, true, None),
        (
            "a busy row with a long label",
            None,
            None,
            None,
            true,
            Some(LONG_LABEL),
        ),
        (
            "a notice over the busy row",
            Some(TOP_LINE_NOTICE),
            None,
            None,
            true,
            None,
        ),
        (
            "a notice over a busy row with a long label",
            Some(TOP_LINE_NOTICE),
            None,
            None,
            true,
            Some(LONG_LABEL),
        ),
        (
            "a failure taller than its cap",
            None,
            Some(TOP_LINE_NOTICE.repeat(40)),
            None,
            false,
            None,
        ),
    ];
    for (interface, width, height) in [
        (13, 1480., 973.),
        (18, 1480., 973.),
        (13, 700., 680.),
        (18, 700., 680.),
        (13, 461., 490.),
        (18, 461., 490.),
    ] {
        open_reply_confirmation((&panel, &pull), None, (interface, width, height), cx);
        for _ in 0..4 {
            crate::width_walk::frame(cx);
        }
        confirm_frames();
        let rooms = cx.update(|window, cx| {
            (
                appearance::button_ring_room(cx),
                review::reveal_room(window, cx),
            )
        });
        let mut out_of_room_kinds = Vec::new();
        for (kind, notice, error, issue, busy, long) in lines.clone() {
            let at = format!("{kind} at {interface} pt in a {width} × {height} window");
            BUSY_LABEL_FOR_TEST.with(|label| label.set(long));
            cx.update(|_, cx| {
                panel.update(cx, |panel, cx| {
                    panel.notice = notice.map(Into::into);
                    panel.error = error;
                    panel.draft_issue = issue;
                    panel.pending = busy;
                    cx.notify();
                })
            });
            cx.executor().run_until_parked();
            for _ in 0..4 {
                crate::width_walk::frame(cx);
            }
            let frames = confirm_frames();
            // Whether the line, as decided before layout, leaves the body too little for the
            // region's two lines, its ring and the buttons, with the reveal's room at either
            // edge: at 18 pt in a 461 × 490 window they take 156 px and that room 40 px.
            // Read from the decided line and not from these frames, so a confirmation drawn
            // too tall for a line that leaves it room still fails below.
            let out_of_room = cx.update(|window, cx| {
                let conversations = &panel.read(cx).conversations;
                let form = conversations
                    .confirm_form
                    .borrow()
                    .clone()
                    .expect("the form decided");
                let line = conversations::pinned_line_height(form.top_text, form.busy_text, window);
                let floor = conversations.confirm_fit.get().line * 2.;
                form.chrome + floor
                    > window.pixel_snap(body_max_height(window) - line) - rooms.1 * 2.
            });
            if out_of_room {
                assert_eq!(
                    (interface, height),
                    (18, 490.),
                    "{at}: only the smallest window leaves the line too little room"
                );
                out_of_room_kinds.push(kind);
                assert_confirmation_form_settled(&at, &frames, rooms.0);
            } else {
                // A change of the top line above a focused region asks for the region's
                // reveal in that frame; the body moves in the next.
                assert_confirmation_settled_from(&at, &frames, rooms, 1);
            }
            let drawn = cx
                .debug_bounds("github-top-line")
                .unwrap_or_else(|| panic!("{at}: the top line stands above the body"))
                .size
                .height;
            let decided = cx.update(|window, cx| {
                let form = panel
                    .read(cx)
                    .conversations
                    .confirm_form
                    .borrow()
                    .clone()
                    .expect("the form decided");
                conversations::pinned_line_height(form.top_text, form.busy_text, window)
            });
            assert!(
                (drawn - decided).abs() <= px(0.5),
                "{at}: the top line is drawn {drawn:?} tall, not the {decided:?} decided"
            );
            // In the narrowest window the long label takes more lines than Cancel is
            // tall, so the row is as tall as the lines and not the Button.
            if long.is_some() && width == 461. {
                let mut height = |selector: &'static str| {
                    cx.debug_bounds(selector)
                        .unwrap_or_else(|| panic!("{at}: {selector} is drawn"))
                        .size
                        .height
                };
                assert!(
                    height("github-busy") > height("github-cancel"),
                    "{at}: the label stands taller than Cancel"
                );
            }
        }
        // The check above is decided for each line: the failure under its cap cannot leave
        // the room, and the busy row alone, two lines at this size, leaves it by 5 px.
        if (interface, height) == (18, 490.) {
            assert!(
                out_of_room_kinds.contains(&"a failure taller than its cap")
                    && !out_of_room_kinds.contains(&"the busy row"),
                "at 18 pt in a 461 × 490 window: {out_of_room_kinds:?} leave too little room"
            );
        }
        cx.update(|_, cx| {
            panel.update(cx, |panel, _| {
                panel.notice = None;
                panel.error = None;
                panel.draft_issue = None;
                panel.pending = false;
                panel.confirm = None;
                panel.conversations.active = None;
            })
        });
    }
    BUSY_LABEL_FOR_TEST.with(|label| label.set(None));
    open_confirmation(
        (&panel, &pull),
        confirmed_long_reply(60),
        (18, 461., 490.),
        cx,
    );
    cx.update(|_, cx| {
        panel.update(cx, |panel, cx| {
            panel.pending = true;
            cx.notify();
        })
    });
    cx.executor().run_until_parked();
    for _ in 0..4 {
        crate::width_walk::frame(cx);
    }
    assert!(
        cx.debug_bounds("github-busy-row").is_some()
            && cx.debug_bounds("github-top-line").is_none(),
        "with no conversation open the busy row stands among the content"
    );
    let busy_text = cx.update(|_, cx| {
        panel
            .read(cx)
            .conversations
            .confirm_form
            .borrow()
            .as_ref()
            .expect("the form decided")
            .busy_text
    });
    assert_eq!(
        busy_text,
        Pixels::ZERO,
        "among the content the row takes none of the room above the body"
    );
    cx.update(|_, cx| {
        panel.update(cx, |panel, _| {
            panel.pending = false;
            panel.confirm = None;
        })
    });
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The busy row Refresh PRs draws among the content leaves a focused confirmation in view:
/// with no conversation open and a comment's region focused, in a window whose body holds
/// the toolbar and the whole confirmation with less room below it than the row takes, at
/// 13 pt in a wide window and at 18 pt in a 461 px one, where the row wraps, Refresh PRs
/// pressed with the pointer keeps focus on the region and the confirmation open, the row
/// pushes Send past the body's foot in the frame that draws it, and the body brings Send and
/// Keep editing back whole. Nothing revealed it: focus and the body's size stayed the same.
/// The same holds for a confirmation already cut there, the foot through Send or through the
/// region with the buttons below it: some of it was in view, so the body is not one the
/// person scrolled away from it.
#[gpui::test]
async fn a_busy_row_among_the_content_reveals_the_focused_confirmation(cx: &mut TestAppContext) {
    use crate::copy_feedback::tests::click;
    // Where the body's foot falls on the confirmation before the row arrives.
    #[derive(Clone, Copy, Debug)]
    enum Foot {
        BelowIt,
        ThroughSend,
        ThroughRegion,
    }
    // The room left below the confirmation's reveal, less than any row takes.
    const SPARE: f32 = 6.;
    // Of the window's height, the part the dialog's cap follows
    // ([`appearance::dialog_max_height`]: it starts a tenth of the window down).
    const CAP_SLOPE: f32 = 0.9;
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let (region, scroll) = panel.read_with(cx, |panel, _| {
        (
            panel.conversations.confirm_focus.clone(),
            panel.review.body_scroll.clone(),
        )
    });
    for (interface, width, foot) in [
        (13, 1480., Foot::BelowIt),
        (13, 1480., Foot::ThroughSend),
        (13, 1480., Foot::ThroughRegion),
        (18, 461., Foot::BelowIt),
        (18, 461., Foot::ThroughSend),
        (18, 461., Foot::ThroughRegion),
    ] {
        let at = format!("{foot:?} at {interface} pt in a {width} px wide window");
        // Nothing on the top line, as opening a PR leaves it: the row arrives on its own.
        cx.update(|_, cx| panel.update(cx, |panel, _| panel.notice = None));
        // Tall enough that the body holds all it draws, for what the confirmation needs.
        let mut height = 2400.;
        open_confirmation(
            (&panel, &pull),
            confirmed_comment(),
            (interface, width, height),
            cx,
        );
        for _ in 0..4 {
            crate::width_walk::frame(cx);
        }
        assert!(
            panel.read_with(cx, |panel, _| panel.conversations.active.is_none()),
            "{at}: no conversation is open"
        );
        let body = cx.debug_bounds("github-panel").expect("the body");
        let reveal = cx.update(|window, cx| review::reveal_room(window, cx));
        let frame = *confirm_frames().last().expect("it draws");
        let send = cx.debug_bounds("github-confirm-send").expect("Send");
        let wanted = match foot {
            Foot::BelowIt => frame.actions.bottom() - body.top() + reveal + px(SPARE),
            Foot::ThroughSend => send.center().y - body.top(),
            Foot::ThroughRegion => frame.ring.center().y - body.top(),
        };
        // The body's cap at exactly that height.
        for _ in 0..2 {
            let room = cx.update(|window, _| body_max_height(window));
            height += f32::from(wanted - room) / CAP_SLOPE;
            cx.simulate_resize(size(px(width), px(height)));
            cx.executor().run_until_parked();
            crate::width_walk::frame(cx);
        }
        for _ in 0..4 {
            crate::width_walk::frame(cx);
        }
        // Scrolled back to the top, as a wheel would: the shorter body's reveal moved it.
        scroll.set_offset(point(scroll.offset().x, px(0.)));
        cx.executor().run_until_parked();
        for _ in 0..4 {
            crate::width_walk::frame(cx);
        }
        let body = cx.debug_bounds("github-panel").expect("the body");
        let refresh = cx.debug_bounds("github-refresh").expect("Refresh PRs");
        assert!(
            refresh.top() >= body.top() && refresh.bottom() <= body.bottom(),
            "{at}: Refresh PRs {refresh:?} lies in the body {body:?} to press"
        );
        let frame = *confirm_frames().last().expect("it draws");
        let send = cx.debug_bounds("github-confirm-send").expect("Send");
        let cut =
            |part: Bounds<Pixels>| part.top() < body.bottom() && part.bottom() > body.bottom();
        let (actions, ring) = (frame.actions, frame.ring);
        let starts = match foot {
            Foot::BelowIt => actions.bottom() <= body.bottom(),
            Foot::ThroughSend => cut(send),
            Foot::ThroughRegion => cut(ring) && actions.top() >= body.bottom(),
        };
        assert!(
            starts,
            "{at}: the body {body:?} starts so, over the region {ring:?}, Send {send:?} and \
             the buttons {actions:?}"
        );

        let held = app.update(cx, |app, _| app.operations.hold());
        click(cx, "github-refresh");
        cx.executor().run_until_parked();
        for _ in 0..4 {
            crate::width_walk::frame(cx);
        }
        assert!(
            panel.read_with(cx, |panel, _| panel.pending && panel.confirm.is_some()),
            "{at}: Refresh PRs is running and the confirmation stays open"
        );
        assert!(
            cx.debug_bounds("github-busy-row").is_some()
                && cx.debug_bounds("github-top-line").is_none(),
            "{at}: the busy row stands among the content"
        );
        assert!(
            cx.update(|window, _| region.is_focused(window)),
            "{at}: the press leaves focus on the region"
        );
        let frames = confirm_frames();
        assert!(
            frames
                .iter()
                .any(|frame| frame.actions.bottom() > body.bottom() + px(0.5)),
            "{at}: the row pushes Send and Keep editing past the body's foot {:?}: {:?}",
            body.bottom(),
            frames.iter().map(|frame| frame.actions).collect::<Vec<_>>()
        );
        let body = cx.debug_bounds("github-panel").expect("the body");
        for shown in ["github-confirm-send", "github-edit-submission"] {
            let drawn = cx.debug_bounds(shown).expect(shown);
            assert!(
                drawn.top() >= body.top() - px(0.5) && drawn.bottom() <= body.bottom() + px(0.5),
                "{at}: {shown} {drawn:?} lies whole in the body {body:?} after the reveal, \
                 the body scrolled {:?}",
                scroll.offset().y
            );
        }

        drop(held);
        app.read_with(cx, |app, _| app.operations.drain());
        settle_panel(&app, cx).await;
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The busy row Refresh PRs draws among the content does not pull back a body the person
/// scrolled away from the confirmation: at 18 pt in a 461 × 490 window, with no conversation
/// open and a comment's region focused, the body wheeled up so the toolbar shows and the
/// confirmation lies below the body's foot, Refresh PRs pressed with the pointer leaves the
/// body where the wheel left it and the row and its Cancel, which that press asked for, in
/// view.
#[gpui::test]
async fn a_busy_row_among_the_content_keeps_a_body_scrolled_from_the_confirmation(
    cx: &mut TestAppContext,
) {
    use crate::copy_feedback::tests::click;
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    cx.update(|_, cx| {
        cx.set_reduce_motion(true);
        panel.update(cx, |panel, _| panel.notice = None);
    });
    let (region, scroll) = panel.read_with(cx, |panel, _| {
        (
            panel.conversations.confirm_focus.clone(),
            panel.review.body_scroll.clone(),
        )
    });
    open_confirmation((&panel, &pull), confirmed_comment(), (18, 461., 490.), cx);
    for _ in 0..4 {
        crate::width_walk::frame(cx);
    }
    // Scrolled up, as a wheel would, until Refresh PRs stands at the body's top.
    let body = cx.debug_bounds("github-panel").expect("the body");
    let room = cx.update(|_, cx| appearance::button_ring_room(cx));
    let refresh = cx.debug_bounds("github-refresh").expect("Refresh PRs");
    let offset = scroll.offset();
    scroll.set_offset(point(
        offset.x,
        (offset.y + body.top() + room - refresh.top()).clamp(-scroll.max_offset().y, px(0.)),
    ));
    cx.executor().run_until_parked();
    for _ in 0..4 {
        crate::width_walk::frame(cx);
    }
    let refresh = cx.debug_bounds("github-refresh").expect("Refresh PRs");
    assert!(
        refresh.top() >= body.top() && refresh.bottom() <= body.bottom(),
        "Refresh PRs {refresh:?} lies in the body {body:?} to press"
    );
    let ring = confirm_frames().last().expect("it draws").ring;
    assert!(
        ring.top() >= body.bottom(),
        "the confirmation {ring:?} lies below the body {body:?}"
    );
    let wheeled = scroll.offset();

    let held = app.update(cx, |app, _| app.operations.hold());
    click(cx, "github-refresh");
    cx.executor().run_until_parked();
    for _ in 0..4 {
        crate::width_walk::frame(cx);
    }
    assert!(
        panel.read_with(cx, |panel, _| panel.pending && panel.confirm.is_some()),
        "Refresh PRs is running and the confirmation stays open"
    );
    assert!(
        cx.debug_bounds("github-busy-row").is_some()
            && cx.debug_bounds("github-top-line").is_none(),
        "the busy row stands among the content"
    );
    assert!(
        cx.update(|window, _| region.is_focused(window)),
        "the press leaves focus on the region"
    );
    assert_eq!(
        scroll.offset(),
        wheeled,
        "the body stays where the wheel left it"
    );
    for shown in ["github-busy-row", "github-cancel"] {
        let drawn = cx.debug_bounds(shown).expect(shown);
        assert!(
            drawn.top() >= body.top() && drawn.bottom() <= body.bottom(),
            "{shown} {drawn:?} lies whole in the body {body:?}"
        );
    }

    drop(held);
    app.read_with(cx, |app, _| app.operations.drain());
    settle_panel(&app, cx).await;
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A change of the top line's height above the body does not pull back a body the person
/// wheeled away from the confirmation: with a real reply's region focused and its
/// conversation open, the body wheeled to its top so the confirmation lies below its foot,
/// a notice on the top line that grows onto more lines leaves the content where it was
/// drawn, the confirmation still below the body, and resizes that wrap the notice again
/// leave the confirmation out of view too: at 13 pt in a 1,480 × 490 window narrowed to
/// 900, and at 18 pt in a 461 × 490 window widened to 700 and narrowed back. Asked for with no look at where the body had been wheeled, the focused region's reveal
/// brought it back, as the line among the content once did.
#[gpui::test]
async fn a_pinned_top_line_keeps_a_body_wheeled_from_the_confirmation(cx: &mut TestAppContext) {
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let (region, scroll) = panel.read_with(cx, |panel, _| {
        (
            panel.conversations.confirm_focus.clone(),
            panel.review.body_scroll.clone(),
        )
    });
    let settle = |cx: &mut VisualTestContext| {
        cx.executor().run_until_parked();
        for _ in 0..4 {
            crate::width_walk::frame(cx);
        }
        confirm_frames()
            .last()
            .expect("the confirmation draws")
            .ring
    };
    let line = |cx: &mut VisualTestContext| {
        cx.debug_bounds("github-top-line")
            .expect("the top line stands above the body")
            .size
            .height
    };
    // The notice grows to two lines at 13 pt in 1,480 px and to four at 18 pt in 461 px,
    // under the line's cap of half the body, so each resize wraps it onto other lines.
    let doubled = format!("{TOP_LINE_NOTICE} {TOP_LINE_NOTICE}");
    let cases: [(u8, f32, &[f32], &str); 2] = [
        (13, 1480., &[900.], &doubled),
        (18, 461., &[700., 461.], TOP_LINE_NOTICE),
    ];
    for (interface, width, resizes, grown) in cases {
        let at = format!("{interface} pt, {width} × 490");
        open_reply_confirmation(
            (&panel, &pull),
            Some("Check the reply."),
            (interface, width, 490.),
            cx,
        );
        settle(cx);
        assert!(
            cx.update(|window, _| region.is_focused(window)),
            "{at}: the region holds focus"
        );
        // The wheel, over the body's top corner, clear of the conversation list, takes the
        // body to its top.
        let body = cx.debug_bounds("github-panel").expect("the body");
        cx.simulate_event(ScrollEvent {
            position: body.origin + point(px(2.), px(2.)),
            delta: ScrollDelta::Pixels(point(px(0.), -scroll.offset().y + px(100.))),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
            source: Default::default(),
        });
        let wheeled = settle(cx);
        assert_eq!(
            scroll.offset().y,
            px(0.),
            "{at}: the wheel takes the body to its top"
        );
        let body = cx.debug_bounds("github-panel").expect("the body");
        assert!(
            wheeled.top() >= body.bottom(),
            "{at}: the confirmation {wheeled:?} lies below the body {body:?}"
        );

        // A notice that grows onto more lines.
        let before = line(cx);
        cx.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.notice = Some(grown.into());
                cx.notify();
            })
        });
        let grown = settle(cx);
        let after = line(cx);
        assert!(
            after > before + px(10.),
            "{at}: the notice grows onto more lines: {before:?}, then {after:?}"
        );
        assert!(
            cx.update(|window, _| region.is_focused(window)),
            "{at}: the region keeps focus"
        );
        let body = cx.debug_bounds("github-panel").expect("the body");
        assert!(
            grown.top() >= body.bottom(),
            "{at}: a growing notice leaves the confirmation {grown:?} below the body {body:?}"
        );
        assert!(
            (grown.top() - wheeled.top()).abs() <= px(0.5),
            "{at}: the content stays where it was drawn: the confirmation at {:?}, then {:?}",
            wheeled.top(),
            grown.top()
        );

        // Resizes that wrap it onto other lines again.
        let mut heights = vec![after];
        for &to in resizes {
            cx.simulate_resize(size(px(to), px(490.)));
            let resized = settle(cx);
            heights.push(line(cx));
            let body = cx.debug_bounds("github-panel").expect("the body");
            assert!(
                resized.top() >= body.bottom(),
                "{at}: a resize to {to} px that wraps the line leaves the confirmation \
                 {resized:?} below the body {body:?}"
            );
        }
        assert!(
            heights
                .windows(2)
                .all(|pair| (pair[1] - pair[0]).abs() > px(10.)),
            "{at}: each resize wraps the notice onto other lines: {heights:?}"
        );
        cx.update(|_, cx| {
            panel.update(cx, |panel, _| {
                panel.confirm = None;
                panel.notice = None;
            })
        });
        settle_frames(cx);
    }
}

/// A change of the top line's height above a body nobody wheeled shows the focused region
/// whole again: with a 20-line reply's region focused, holding all of its text, and its
/// conversation open, at 13 pt in a 1,480 × 973 window, where the body's reveal leaves the
/// confirmation at its foot and room above the region's ring, a notice on the top line that
/// grows by more than that room ends, once the frames settle, with the ring whole in the
/// body's view, and Send and Keep editing with it. The line's shift of the body's scroll
/// keeps the content where it was drawn as the body's top moves down past the ring, and the
/// reveal the changed line asks for shows the region again; without it the ring's top stayed
/// under the body's new top.
#[gpui::test]
async fn a_growing_top_line_shows_the_focused_region_whole_again(cx: &mut TestAppContext) {
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let (region, held) = panel.read_with(cx, |panel, _| {
        (
            panel.conversations.confirm_focus.clone(),
            panel.conversations.confirm_scroll.clone(),
        )
    });
    let line = |cx: &mut VisualTestContext| {
        cx.debug_bounds("github-top-line")
            .expect("the top line stands above the body")
            .size
            .height
    };
    let reply = (1..=20)
        .map(|line| format!("Line {line} of a reply."))
        .collect::<Vec<_>>()
        .join("\n");
    open_reply_confirmation_saying(
        (&panel, &pull),
        reply,
        Some("Check the reply."),
        (13, 1480., 973.),
        cx,
    );
    settle_frames(cx);
    assert!(
        cx.update(|window, _| region.is_focused(window)),
        "the region holds focus"
    );
    assert_eq!(
        held.max_offset().y,
        px(0.),
        "the region holds all of the reply"
    );
    let opened = *confirm_frames().last().expect("the confirmation draws");
    let room = opened.ring.top() - opened.body.top();
    assert!(
        opened.actions.bottom() <= opened.body.bottom() && room > px(0.),
        "the confirmation {:?} stands whole in the body {:?}",
        opened.ring,
        opened.body
    );
    let before = line(cx);
    cx.update(|_, cx| {
        panel.update(cx, |panel, cx| {
            panel.notice = Some([TOP_LINE_NOTICE; 10].join(" "));
            cx.notify();
        })
    });
    settle_frames(cx);
    let after = line(cx);
    assert!(
        after - before > room + px(10.),
        "the notice grows by more than the {room:?} above the ring: {before:?}, then {after:?}"
    );
    assert!(
        cx.update(|window, _| region.is_focused(window)),
        "the region keeps focus"
    );
    let settled = *confirm_frames().last().expect("the confirmation draws");
    assert!(
        settled.ring.top() >= settled.body.top() - px(0.5),
        "the region's ring {:?} stands whole below the body's top {:?}",
        settled.ring,
        settled.body
    );
    assert!(
        settled.actions.bottom() <= settled.body.bottom() + px(0.5),
        "Send and Keep editing {:?} stand whole in the body {:?}",
        settled.actions,
        settled.body
    );
    cx.update(|_, cx| {
        panel.update(cx, |panel, _| {
            panel.confirm = None;
            panel.notice = None;
        })
    });
    settle_frames(cx);
}

/// Runs what is waiting and draws four frames, as a reveal asked for in one frame moves the
/// body in the next.
fn settle_frames(cx: &mut VisualTestContext) {
    cx.executor().run_until_parked();
    for _ in 0..4 {
        crate::width_walk::frame(cx);
    }
}

/// The confirmation lays out the form it decides before layout
/// ([`conversations::ConfirmForm`]): at 13 and 18 pt in 1,480 × 973, 700 × 680 and 461 ×
/// 490 windows, for a comment and a long reply, with Send reading the offline fixture's
/// label and GitHub's, the region and the guidance are laid out at the width the form was
/// decided at, the guidance as tall as the form's, and the confirmation draws besides its
/// region and the guidance what the form leaves for the room around the region and Send and
/// Keep editing, which stand on one row in some of them and on two in others.
#[gpui::test]
async fn the_confirmation_lays_out_the_form_it_decides(cx: &mut TestAppContext) {
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let confirmations: [Confirming; 2] = [
        ("a comment", confirmed_comment),
        ("a long reply", || confirmed_long_reply(40)),
    ];
    let mut rows = std::collections::BTreeSet::new();
    for fixture in [true, false] {
        cx.update(|_, cx| panel.update(cx, |panel, _| panel.review.fixture = fixture));
        for (interface, width, height) in [
            (13, 1480., 973.),
            (18, 1480., 973.),
            (13, 700., 680.),
            (18, 700., 680.),
            (13, 461., 490.),
            (18, 461., 490.),
        ] {
            for (kind, confirmation) in confirmations {
                let at = format!(
                    "{kind} at {interface} pt in a {width} × {height} window, Send for {}",
                    if fixture { "the fixture" } else { "GitHub" }
                );
                open_confirmation(
                    (&panel, &pull),
                    confirmation(),
                    (interface, width, height),
                    cx,
                );
                for _ in 0..4 {
                    crate::width_walk::frame(cx);
                }
                let settled = *confirm_frames().last().expect("the confirmation draws");
                let form = panel
                    .read_with(cx, |panel, _| {
                        panel.conversations.confirm_form.borrow().clone()
                    })
                    .expect("the form decided");
                let mut place = |selector: &'static str| cx.debug_bounds(selector).expect(selector);
                let (guidance, region, send, keep) = (
                    place("github-confirm-guidance"),
                    place("github-confirm-region"),
                    place("github-confirm-send"),
                    place("github-edit-submission"),
                );
                for (name, laid) in [("guidance", guidance), ("region", region)] {
                    assert!(
                        (laid.size.width - form.width()).abs() <= px(0.01),
                        "{at}: the {name} {laid:?} is laid out at the {:?} its form was \
                         decided at",
                        form.width()
                    );
                }
                assert!(
                    (guidance.size.height - form.guidance).abs() <= px(0.5),
                    "{at}: the guidance {guidance:?} is as tall as its form's {:?}",
                    form.guidance
                );
                assert!(
                    (settled.chrome - form.chrome).abs() <= px(0.5),
                    "{at}: the confirmation draws {:?} besides its region and guidance, the \
                     {:?} its form leaves (Send {send:?}, Keep editing {keep:?})",
                    settled.chrome,
                    form.chrome
                );
                rows.insert(keep.top() > send.top() + px(0.5));
            }
        }
    }
    assert_eq!(
        rows.len(),
        2,
        "Send and Keep editing stand on one row in some windows and on two in others"
    );
    cx.update(|_, cx| {
        panel.update(cx, |panel, _| {
            panel.review.fixture = true;
            panel.confirm = None;
        })
    });
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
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

/// The confirmation's region cues what lies past its edges with the shared scroll cue's
/// edge fades in the dialog's surface (`tags::ScrollCue`): at 18 pt in a 461 × 490 window a
/// long reply's region, opened at its top, fades its foot and not its top, and after End
/// its top and not its foot; at 13 pt in a 1,480 × 973 window a comment's region, which
/// holds all of it, fades neither. No fade reaches the ring the region draws on the room
/// around it. Cut at its foot with no cue, the region gave no sign that the guidance and
/// the text Send sends lay below.
#[gpui::test]
async fn the_confirmation_region_fades_the_edges_more_lies_past(cx: &mut TestAppContext) {
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let stroke = appearance::BUTTON_FOCUS_RING.width;
    let fades = |cx: &mut VisualTestContext, at: &str, expected: (bool, bool)| {
        let region = cx
            .debug_bounds("github-confirm-region")
            .expect("the region");
        let (top, bottom) = crate::tags::tests::painted_fades(cx, region);
        assert_eq!(
            (top.is_some(), bottom.is_some()),
            expected,
            "{at}: the fades at the region's top and foot: {top:?}, {bottom:?}"
        );
        // The ring's stroke lies along the edge of the room around the region.
        let ring = cx
            .debug_bounds("github-confirm-ring")
            .expect("the ring's room")
            .dilate(-stroke);
        for band in [
            top.map(|height| Bounds::new(region.origin, size(region.size.width, height))),
            bottom.map(|height| {
                Bounds::new(
                    point(region.left(), region.bottom() - height),
                    size(region.size.width, height),
                )
            }),
        ]
        .into_iter()
        .flatten()
        {
            assert!(
                band.top() >= ring.top()
                    && band.bottom() <= ring.bottom()
                    && band.left() >= ring.left()
                    && band.right() <= ring.right(),
                "{at}: the fade {band:?} lies clear of the ring inside {ring:?}"
            );
        }
    };
    let frames = |cx: &mut VisualTestContext| {
        for _ in 0..4 {
            crate::width_walk::frame(cx);
        }
    };
    let at = "a long reply at 18 pt in a 461 × 490 window";
    open_confirmation(
        (&panel, &pull),
        confirmed_long_reply(60),
        (18, 461., 490.),
        cx,
    );
    frames(cx);
    fades(cx, &format!("{at}, at rest"), (false, true));
    cx.simulate_keystrokes("end");
    frames(cx);
    fades(cx, &format!("{at}, after End"), (true, false));
    open_confirmation((&panel, &pull), confirmed_comment(), (13, 1480., 973.), cx);
    frames(cx);
    fades(
        cx,
        "a comment at 13 pt in a 1,480 × 973 window",
        (false, false),
    );
    cx.update(|_, cx| panel.update(cx, |panel, _| panel.confirm = None));
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Reopening hands focus to the shown section's first stop, drawn whole, where the control
/// that held it as the panel closed lies out of the reopened body's view: Files' Source
/// editor, focused by Tab and whole in view beside the changed-file list at 13 pt in a
/// 1,480 × 973 window as Escape closes the panel, lies below the body's fold under that list
/// once the window is 461 × 490 and the text 18 pt, so the header's Pull requests reopens
/// the panel onto the list, whole in view, and not onto the editor out of view.
#[gpui::test]
async fn reopening_past_a_source_editor_out_of_view_focuses_the_file_list(cx: &mut TestAppContext) {
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let captured = pull.capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let files = Client(UiTransport::Fixture { moved: false })
        .files(&captured, 1, &OperationControl::default())
        .unwrap()
        .items;
    let frames = |cx: &mut VisualTestContext| {
        for _ in 0..4 {
            crate::width_walk::frame(cx);
        }
    };
    let room = cx.update(|_, cx| appearance::button_ring_room(cx));
    show_surface(
        (&app, &panel, &pull, &files),
        Surface::Source,
        (13, 1480., 973.),
        cx,
    )
    .await;
    let (list, source) = cx.read(|cx| {
        let panel = panel.read(cx);
        let source = panel.review.source.as_ref().expect("Source's editor");
        (
            panel.review.file_focus.clone(),
            source.read(cx).focus_handle(cx),
        )
    });
    let focused = |cx: &mut VisualTestContext, focus: &FocusHandle| {
        cx.update(|window, _| focus.is_focused(window))
    };
    for _ in 0..12 {
        if focused(cx, &source) {
            break;
        }
        cx.simulate_keystrokes("tab");
        frames(cx);
    }
    assert!(focused(cx, &source), "Tab reaches Source's editor");
    let body = cx.debug_bounds("github-panel").expect("the body");
    let editor = cx.debug_bounds("github-source-patch").expect("Source");
    assert!(
        editor.top() >= body.top() && editor.bottom() <= body.bottom(),
        "Source {editor:?} is whole in the body {body:?} as the panel closes"
    );
    escape(cx);
    crate::focus_ring::sweep::interface_size(cx, 18);
    cx.simulate_resize(size(px(461.), px(490.)));
    crate::copy_feedback::tests::click(cx, "pull-requests");
    settle_panel(&app, cx).await;
    assert!(
        cx.update(|window, cx| window.has_active_dialog(cx)),
        "the header's Pull requests reopens the panel"
    );
    frames(cx);
    let body = cx.debug_bounds("github-panel").expect("the body");
    assert!(
        focused(cx, &list),
        "the changed-file list, Files' first stop, takes focus"
    );
    let editor = cx.debug_bounds("github-source-patch").expect("Source");
    assert!(
        editor.top() >= body.bottom() || editor.bottom() <= body.top(),
        "Source {editor:?} lies out of the reopened body {body:?}"
    );
    let shown = cx.debug_bounds("github-file-focus").expect("the list");
    assert!(
        shown.top() - room >= body.top() - px(0.5)
            && shown.bottom() + room <= body.bottom() + px(0.5),
        "the list {shown:?} is whole in the body {body:?}"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Whether the last frame stood the file beside the changed-file list rather than below it.
fn files_beside(cx: &mut VisualTestContext) -> bool {
    let list = cx.debug_bounds("github-file-focus").expect("the file list");
    let column = cx.debug_bounds("github-file-column").expect("the file");
    column.left() > list.right()
}

/// The narrowest window 800 px tall, to `step`, in which Files stands the file beside the
/// list, between 400 px, where it stands below, and 1,480 px.
fn narrowest_beside(cx: &mut VisualTestContext, step: f32) -> f32 {
    let beside_at = |cx: &mut VisualTestContext, width: f32| {
        cx.simulate_resize(size(px(width), px(800.)));
        for _ in 0..3 {
            crate::width_walk::frame(cx);
        }
        files_beside(cx)
    };
    let (mut below, mut beside) = (400., 1480.);
    assert!(
        !beside_at(cx, below) && beside_at(cx, beside),
        "the file stands below the list in a 400 px window and beside it in a 1,480 px one"
    );
    while beside - below > step {
        let middle = below + ((beside - below) / step / 2.).floor() * step;
        if beside_at(cx, middle) {
            beside = middle;
        } else {
            below = middle;
        }
    }
    beside
}

/// Where the last frame stood the file beside the list, its mode row, Changes, Source,
/// Threads and the comment Button, lies on one line inside the file's column.
fn assert_mode_row_on_one_line(cx: &mut VisualTestContext, at: &str) {
    if !files_beside(cx) {
        return;
    }
    let column = cx.debug_bounds("github-file-column").expect("the file");
    let first = cx.debug_bounds("github-file-mode-0").expect("Changes");
    let last = cx
        .debug_bounds("github-inline-start")
        .expect("the comment Button");
    assert!(
        (last.top() - first.top()).abs() <= px(0.5) && last.right() <= column.right() + px(0.5),
        "{at}: beside the list, the mode row from {first:?} to {last:?} keeps one line in \
         the file's column {column:?}"
    );
}

/// Files stands the file beside the list where its mode row fits there on one line with
/// the label its last Button reads now, at 13 pt (`review::mode_row_width`): in the window
/// a pixel too narrow for Comment on selection beside the list, an open comment, whose
/// Button reads the narrower Continue comment, stands the file beside the list, its row on
/// one line, and as the comment closes the file stands below the list again, each in the
/// frames the change draws. The row's width measured with one label and kept for the other
/// would keep the other's layout.
#[gpui::test]
async fn files_mode_row_follows_its_last_label(cx: &mut TestAppContext) {
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    show_first_file(&app, &panel, &pull, cx).await;
    let beside = narrowest_beside(cx, 1.);
    let wide = cx
        .debug_bounds("github-inline-start")
        .expect("Comment on selection");
    let width = beside - 1.;
    cx.simulate_resize(size(px(width), px(800.)));
    for _ in 0..3 {
        crate::width_walk::frame(cx);
    }
    assert!(!files_beside(cx), "the file below the list at {width} px");
    let comment = cx.read(|cx| {
        let file = &panel.read(cx).review.files[0];
        let row = file
            .rows
            .iter()
            .position(|row| row.kind == b'+')
            .expect("an added line");
        file.selection(row, row).expect("an inline position")
    });
    for open in [true, false, true, false] {
        let label = if open {
            "Continue comment"
        } else {
            "Comment on selection"
        };
        let at = format!("{label} in a {width} px window");
        let comment = comment.clone();
        cx.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.review.composing = open.then_some(comment);
                cx.notify();
            })
        });
        assert_eq!(
            files_beside(cx),
            open,
            "{at}: the file beside the list only with the narrower label"
        );
        for _ in 0..2 {
            crate::width_walk::frame(cx);
        }
        assert_eq!(files_beside(cx), open, "{at}, two frames on");
        assert_mode_row_on_one_line(cx, &at);
        let button = cx.debug_bounds("github-inline-start").expect(label);
        assert!(
            !open || button.size.width < wide.size.width - px(1.),
            "{at}: the Button {button:?} is narrower than Comment on selection {wide:?} by \
             more than the pixel"
        );
    }
}

/// Files measures its mode row again as the display's scale changes between frames, at
/// 13 pt (`review::mode_row_width`): in the narrowest window at 2x in which the file stands
/// beside the list, to an eighth of a pixel, a scale at which the row's Buttons, each laid
/// out on whole device pixels, take more room than the file's column leaves stands the
/// file below the list, wherever the file stands beside the list its row keeps one line in
/// the column, and back at 2x it stands beside the list again. The row's width measured at
/// another scale and kept stood the file beside the list with its row wrapped.
#[gpui::test]
async fn files_mode_row_follows_the_display_scale(cx: &mut TestAppContext) {
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    show_first_file(&app, &panel, &pull, cx).await;
    let width = narrowest_beside(cx, 0.125);
    cx.simulate_resize(size(px(width), px(800.)));
    for _ in 0..3 {
        crate::width_walk::frame(cx);
    }
    let mut below = Vec::new();
    for scale in [1., 1.25, 1.5, 1.75] {
        cx.update(|window, _| window.set_scale_factor(scale));
        for _ in 0..3 {
            crate::width_walk::frame(cx);
        }
        assert_mode_row_on_one_line(cx, &format!("at {scale}x in a {width} px window"));
        if !files_beside(cx) {
            below.push(scale);
        }
        cx.update(|window, _| window.set_scale_factor(2.));
        for _ in 0..3 {
            crate::width_walk::frame(cx);
        }
        let at = format!("back at 2x from {scale}x in a {width} px window");
        assert!(files_beside(cx), "{at}: the file beside the list");
        assert_mode_row_on_one_line(cx, &at);
    }
    assert!(
        !below.is_empty(),
        "a scale's device pixels widen the row past the column at {width} px"
    );
}

/// Shift+Tab back onto a conversation's last action reveals it again in the conversation
/// list, at 13 pt in a 470 × 490 window, after Tab took focus on to the conversations'
/// pager and the list scrolled back to its top: the list kept the action as the focus it
/// had shown, so the reveal saw no change of focus, and the action stayed out of view with
/// its ring undrawn (FU18-F's sweep, Overview's stop 12).
#[gpui::test]
async fn a_conversation_action_focused_again_is_revealed_again(cx: &mut TestAppContext) {
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    show_overview(&panel, &pull, (13, 470., 490.), cx);
    let contexts = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            window
                .context_stack()
                .iter()
                .map(|context| format!("{context:?}"))
                .collect::<Vec<_>>()
                .join(" < ")
        })
    };
    let list = cx.read(|cx| panel.read(cx).conversations.list_scroll.clone());
    let mut last = String::new();
    for _ in 0..20 {
        cx.simulate_keystrokes("tab");
        for _ in 0..3 {
            crate::width_walk::frame(cx);
        }
        let now = contexts(cx);
        if now.contains("conversations-pager") {
            break;
        }
        last = now;
    }
    assert!(
        last.contains("GitTurtleGithubConversation=2") && list.offset().y < px(0.),
        "Tab reached the last conversation's last action, the list scrolled to it: {last}"
    );
    list.set_offset(point(px(0.), px(0.)));
    for _ in 0..3 {
        crate::width_walk::frame(cx);
    }
    cx.simulate_keystrokes("shift-tab");
    for _ in 0..3 {
        crate::width_walk::frame(cx);
    }
    assert_eq!(contexts(cx), last, "Shift+Tab returns to the action");
    let viewport = cx.debug_bounds("github-threads").expect("the list");
    let actions = cx
        .debug_bounds("github-thread-actions-2")
        .expect("the actions");
    assert!(
        actions.top() >= viewport.top() && actions.bottom() <= viewport.bottom(),
        "the list shows the actions {actions:?} again in {viewport:?}"
    );
}

/// Shift+Tab from Back to repository, below the body, back onto the body's last control
/// reveals it again with its ring, at 13 pt in a 470 × 490 window, after the wheel scrolled
/// the body back to its top: the body kept the control as the focus it had shown, so the
/// reveal saw no change of focus, and the control stayed below the body's foot with its
/// ring undrawn (coordinator's decision, 2026-11-05: a control focus returns to is revealed
/// again wherever its list has scrolled since).
#[gpui::test]
async fn the_bodys_last_control_focused_again_is_revealed_again(cx: &mut TestAppContext) {
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    show_overview(&panel, &pull, (13, 470., 490.), cx);
    let scroll = cx.read(|cx| panel.read(cx).review.body_scroll.clone());
    let stop = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let inside = window
                .context_stack()
                .iter()
                .any(|context| context.contains(review::BODY));
            (window.focused(cx), inside)
        })
    };
    // The Button rings the last frame drew whole inside the body.
    let rings = |cx: &mut VisualTestContext| {
        let body = cx.debug_bounds("github-panel").expect("the body");
        let (ring, color, scale) = cx.update(|window, cx| {
            let theme = gpui_kit::component::Theme::global(cx);
            let ring = theme.button_focus_ring;
            (ring, theme.ring.alpha(ring.opacity), window.scale_factor())
        });
        quads(cx)
            .into_iter()
            .filter(|(bounds, quad)| {
                quad.background.is_transparent()
                    && quad.border_color == color
                    && quad.border_widths.top.as_f32() == ring.width.as_f32() * scale
                    && bounds.top() >= body.top()
                    && bounds.bottom() <= body.bottom()
            })
            .map(|(bounds, _)| bounds)
            .collect::<Vec<_>>()
    };
    let mut last = None;
    for _ in 0..30 {
        cx.simulate_keystrokes("tab");
        for _ in 0..3 {
            crate::width_walk::frame(cx);
        }
        let (focused, inside) = stop(cx);
        if !inside && last.is_some() {
            break;
        }
        last = inside.then(|| (focused, scroll.offset().y, rings(cx)));
    }
    let Some((control, shown, ringed)) = last else {
        panic!("Tab reached a control in the body before one below it");
    };
    assert!(
        shown < px(0.) && !ringed.is_empty(),
        "Tab scrolled the body {shown:?} onto its last control, its ring drawn {ringed:?}"
    );
    assert!(
        rings(cx).is_empty(),
        "Tab moved on to Back to repository, below the body"
    );
    // The wheel, over the body's top corner, clear of the conversation list, takes the body
    // back to its top, the control out of view.
    let body = cx.debug_bounds("github-panel").expect("the body");
    cx.simulate_event(ScrollEvent {
        position: body.origin + point(px(2.), px(2.)),
        delta: ScrollDelta::Pixels(point(px(0.), -shown + px(100.))),
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
        source: Default::default(),
    });
    for _ in 0..3 {
        crate::width_walk::frame(cx);
    }
    assert_eq!(
        scroll.offset().y,
        px(0.),
        "the wheel scrolls the body to its top"
    );
    cx.simulate_keystrokes("shift-tab");
    for _ in 0..3 {
        crate::width_walk::frame(cx);
    }
    assert!(
        stop(cx) == (control, true),
        "Shift+Tab returns to the control"
    );
    let again = rings(cx);
    assert!(
        scroll.offset().y < px(0.) && !again.is_empty(),
        "the body {:?} shows the control again with its ring {again:?}",
        scroll.offset().y
    );
}

/// What Files' lists and clips hide is no line of the body, at 13 and 18 pt in a 461 × 490
/// window: the changed-file list, holding twelve files, scrolled half a row inside itself
/// and standing past the body's top edge, and Source's text, standing past the body's
/// foot, each tell the body their viewport ([`review::clipped`]), so the row the list's own
/// edge cuts, past that edge, and the part of a row under Source's clip, inside the
/// editor's bottom padding, are none of its lines: no line of the body crosses either
/// edge of either. Past the body's edge, where the clip around them is the body's, the
/// body once took such a row for a line, and a reveal could refuse a stop that cut nothing
/// a person sees (FU18-F's review).
#[gpui::test]
async fn rows_files_hides_past_its_edges_are_no_lines_of_the_body(cx: &mut TestAppContext) {
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let captured = pull.capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let listed = Client(UiTransport::Fixture { moved: false })
        .files(&captured, 1, &OperationControl::default())
        .unwrap()
        .items;
    // The fixture's files, and copies of them under other names, so the list scrolls.
    let files: Vec<_> = (0..12)
        .map(|index| {
            let mut file = listed[index % listed.len()].clone();
            if index >= listed.len() {
                file.filename = format!("copy-{index}/{}", file.filename);
            }
            file
        })
        .collect();
    let scroll = cx.read(|cx| panel.read(cx).review.body_scroll.clone());
    let slack = px(0.5);
    // Scrolls the body so `edge`, a place in the frame, lies at `at`.
    let place = |edge: Pixels, at: Pixels, cx: &mut VisualTestContext| {
        let offset = (scroll.offset().y + at - edge).clamp(-scroll.max_offset().y, px(0.));
        scroll.set_offset(point(px(0.), offset));
        for _ in 0..3 {
            crate::width_walk::frame(cx);
        }
    };
    // The lines of the body that cross the top or bottom edge of the clip `name` draws and
    // that `ours` takes for one of its rows, the text beside the clip apart.
    let crossing = |name: &'static str,
                    ours: &dyn Fn(&(Pixels, Pixels)) -> bool,
                    cx: &mut VisualTestContext| {
        let clip = cx.debug_bounds(name).expect("the clip");
        let lines = panel.read_with(cx, |panel, cx| panel.review.body_blocks.lines(cx));
        let crosses = |edge: Pixels, (top, bottom): &(Pixels, Pixels)| {
            *top < edge - slack && *bottom > edge + slack
        };
        lines
            .into_iter()
            .filter(|line| crosses(clip.top(), line) || crosses(clip.bottom(), line))
            .filter(|line| ours(line))
            .collect::<Vec<_>>()
    };
    for interface in [13, 18] {
        let at = format!("{interface} pt in 461 × 490");
        crate::focus_ring::sweep::interface_size(cx, interface);
        cx.simulate_resize(size(px(461.), px(490.)));
        let (pull, files) = (pull.clone(), files.clone());
        cx.update(|window, cx| {
            panel.update(cx, |panel, cx| {
                panel.pull = Some(pull);
                panel.review.show_list = false;
                panel.review.section = Section::Files;
                panel.review.files = files;
                panel.review.selected_file = None;
                panel.select_review_file(0, window, cx);
            })
        });
        settle_panel(&app, cx).await;
        for _ in 0..3 {
            crate::width_walk::frame(cx);
        }
        // The list scrolled half a row inside itself, its top edge 10 px above the body's.
        let row = cx.debug_bounds("github-file-row-0").expect("a file row");
        cx.update(|_, cx| {
            let panel = panel.read(cx);
            let handle = panel.review.file_scroll.0.borrow();
            handle
                .base_handle
                .set_offset(point(px(0.), -row.size.height / 2.));
        });
        for _ in 0..3 {
            crate::width_walk::frame(cx);
        }
        let list = cx.debug_bounds("github-file-rows").expect("the list");
        let body = cx.debug_bounds("github-panel").expect("the body");
        place(list.top(), body.top() - px(10.), cx);
        let list = cx.debug_bounds("github-file-rows").expect("the list");
        let body = cx.debug_bounds("github-panel").expect("the body");
        let rows: Vec<Bounds<Pixels>> = indexed("github-file-row-", 12)
            .into_iter()
            .filter_map(|name| cx.debug_bounds(name))
            .collect();
        let cut = rows
            .iter()
            .any(|row| row.top() < list.top() - slack && row.bottom() > list.top() + slack);
        assert!(
            cut && list.top() < body.top() - slack && list.bottom() > body.top(),
            "{at}: the list {list:?} cuts a row at its top, past the body's {body:?}"
        );
        let a_row = |(top, bottom): &(Pixels, Pixels)| {
            rows.iter().any(|row| {
                (row.top() - *top).abs() < px(0.01) && (row.bottom() - *bottom).abs() < px(0.01)
            })
        };
        assert_eq!(
            crossing("github-file-rows", &a_row, cx),
            Vec::new(),
            "{at}: no line of the body crosses the file list's edges"
        );
        // Source's text, its clip's foot 10 px below the body's.
        cx.update(|window, cx| panel.update(cx, |panel, cx| panel.review_source(1, window, cx)));
        settle_panel(&app, cx).await;
        for _ in 0..3 {
            crate::width_walk::frame(cx);
        }
        let clip = cx
            .debug_bounds("github-source-text")
            .expect("Source's clip");
        let body = cx.debug_bounds("github-panel").expect("the body");
        place(clip.bottom(), body.bottom() + px(10.), cx);
        let clip = cx
            .debug_bounds("github-source-text")
            .expect("Source's clip");
        let body = cx.debug_bounds("github-panel").expect("the body");
        let (view, line) = cx.read(|cx| {
            let source = panel.read(cx).review.source.clone().expect("Source");
            let source = source.read(cx);
            (
                source.input_bounds(),
                source.line_height().expect("Source has painted"),
            )
        });
        assert!(
            clip.bottom() > body.bottom() + slack
                && clip.top() < body.bottom()
                && view.bottom() >= clip.bottom() - slack,
            "{at}: Source's clip {clip:?} stands past the body's foot {body:?}, the editor \
             {view:?} to its foot"
        );
        assert_eq!(
            crossing(
                "github-source-text",
                &|(top, bottom)| *top >= clip.top() - slack && *bottom - *top <= line + slack,
                cx
            ),
            Vec::new(),
            "{at}: no line of the body crosses Source's clip"
        );
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}
