use super::super::*;
use super::helpers::*;
use core::prelude::v1::test;

/// The first frame after a resize lays each panel group out where it
/// settles. A group rescaled its panels for a new width only once it had
/// been laid out at it, so the first frame at a new width drew them at
/// their widths for the old one, held to their new ranges, and the
/// rescaled panels reached the screen only with the next input: with the
/// inspector dragged to 400 px in a 980 × 560 window, then narrowed to
/// 461 px, the first frame back at 980 px drew the inspector at its
/// 280 px minimum and the image comparison 656 px wide at 13 pt (531.5 px
/// at 18 pt), and only the next frame at 400 and 536 px (519 px). The
/// project pane's group moved the page beside it the same way, and
/// History's its navigation. At 13 and 18 pt, every frame of the preview
/// and the comparison after that jump, as the window narrows by 40 px
/// from 1,061 to 501 px and widens back, and from 1,200 to 1,000 px with
/// the project pane shown at 240 px, and every frame of History's
/// columns from 1,480 to 1,200 px with its navigation dragged to 300 px,
/// is laid out as the frame it settles in.
#[gpui::test]
async fn a_resize_lays_each_panel_group_out_where_it_settles(cx: &mut TestAppContext) {
    use crate::in_frame::probe;
    use crate::system_preview::tests::png;
    let (before, after) = (png(Some(b"before")), png(Some(b"after")));
    let input = file_commits(&[
        ("add", &[("image.png", &before)]),
        ("change", &[("image.png", &after)]),
    ]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    probe::watch();
    let regions = ["compare-preview", "image-comparison"];
    for text in [13, 18] {
        cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
        settle(&app, cx).await;
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(980.), px(560.)));
        draw(cx);
        // Where a drag of its edge leaves it.
        let panels = app.read_with(cx, |app, _| app.content_panels.clone());
        cx.update(|window, cx| {
            panels.update(cx, |panels, cx| {
                panels.resize_panel(1, px(400.), window, cx)
            })
        });
        draw(cx);
        let steps = [
            (461, 560),
            (980, 560),
            (1061, 980),
            (861, 980),
            (701, 980),
            (501, 980),
            (661, 980),
            (861, 980),
            (1061, 980),
        ];
        for (width, height) in steps {
            let at = format!("{text} pt, resized to {width} × {height}");
            let settled = regions_match_their_settled_frames(cx, &at, &regions, None, |cx| {
                cx.simulate_resize(size(px(width as f32), px(height as f32)));
                draw(cx);
            });
            if (width, height) == (980, 560) {
                assert_eq!(
                    settled[0].bounds.right(),
                    px(580.),
                    "{at}: the inspector as it was dragged"
                );
            }
        }
        // The project pane at 240 px in a 1,200 px window, which a
        // 1,000 px window rescales to 200 px.
        cx.simulate_resize(size(px(1200.), px(980.)));
        app.update(cx, |app, cx| {
            app.settings.project_pane_width = 240.;
            app.settings.project_pane = true;
            cx.notify();
        });
        draw(cx);
        probe::take();
        draw(cx);
        let wide = probe::take()
            .into_iter()
            .rfind(|frame| frame.region == regions[0])
            .expect("the preview beside the project pane");
        let at = format!("{text} pt, beside the project pane, resized to 1000 × 980");
        let settled = regions_match_their_settled_frames(cx, &at, &regions, None, |cx| {
            cx.simulate_resize(size(px(1000.), px(980.)));
            draw(cx);
        });
        assert_eq!(
            settled[0].bounds.left(),
            wide.bounds.left() - px(40.),
            "{at}: the pane rescaled to 200 px"
        );
        app.update(cx, |app, cx| {
            app.settings.project_pane = false;
            cx.notify();
        });
        // History's navigation dragged to 300 px in a 1,480 px window.
        cx.update(|window, cx| app.update(cx, |app, cx| app.back_to_history(window, cx)));
        cx.simulate_resize(size(px(1480.), px(980.)));
        draw(cx);
        let history = app.read_with(cx, |app, _| app.history_panels.clone());
        cx.update(|window, cx| {
            history.update(cx, |panels, cx| {
                panels.resize_panel(0, px(300.), window, cx)
            })
        });
        draw(cx);
        let at = format!("{text} pt, History resized to 1200 × 980");
        let settled =
            regions_match_their_settled_frames(cx, &at, &["history-columns"], None, |cx| {
                cx.simulate_resize(size(px(1200.), px(980.)));
                draw(cx);
            });
        let navigation = settled[0]
            .part("history-navigation")
            .expect("History's navigation");
        assert!(
            navigation.size.width < px(300.),
            "{at}: the navigation rescaled from 300 px: {navigation:?}"
        );
    }
    probe::stop();
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A Compare width step draws one frame, the one it settles in, and asks
/// for no other. The first frame at a new width lays the inspector out
/// at its new width ([`a_resize_lays_each_panel_group_out_where_it_settles`]),
/// and the changed files' viewport probe revealed the selected file as it
/// was painted, after the list, so it asked for the next frame to draw
/// the reveal: with the inspector at its 320 px default in a 1,480 px
/// window, which a 1,000 px window holds at 280 px, every step between
/// the two drew a second frame that redrew the first (3.6–5.3 ms on
/// Wayland). Text's review options, which fold into their menu at 13 pt
/// in the narrower window, asked for one too: the menu's trigger asked
/// for a frame as it was first drawn, although its menu was closed. At
/// 13 and 18 pt, each step between 1,480 and 1,000 px, for an image and
/// for text, draws one frame of the preview, that frame lays the preview,
/// the comparison and the selected file out where they settle, and the
/// next frame's callbacks draw nothing. So does a step from 980 to 700 px
/// tall, which brings the selected file, at the end of a long list, back
/// into the list's view in that frame.
#[gpui::test]
async fn a_compare_width_step_draws_one_frame_where_it_settles(cx: &mut TestAppContext) {
    use crate::in_frame::probe;
    use crate::system_preview::tests::png;
    /// A commit's files: the image, the text and forty more lines that
    /// sort before them, so the two end a long list of changed files.
    fn files<'a>(
        paths: &'a [String],
        image: &'a [u8],
        notes: &'a [u8],
        line: &'a [u8],
    ) -> Vec<(&'a str, &'a [u8])> {
        let mut files = vec![("image.png", image), ("notes.txt", notes)];
        files.extend(paths.iter().map(|path| (path.as_str(), line)));
        files
    }
    let (before, after) = (png(Some(b"before")), png(Some(b"after")));
    let paths: Vec<String> = (0..40).map(|index| format!("f-{index:02}.txt")).collect();
    let added = files(&paths, &before, b"one\ntwo\n", b"first\n");
    let changed = files(&paths, &after, b"one\nthree\n", b"second\n");
    let input = file_commits(&[("add", added.as_slice()), ("change", changed.as_slice())]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    probe::watch();
    let (mut folded, mut moved) = (false, false);
    for text in [13, 18] {
        for (path, regions) in [
            ("image.png", &["compare-preview", "image-comparison"][..]),
            ("notes.txt", &["compare-preview"][..]),
        ] {
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            cx.simulate_resize(size(px(1480.), px(980.)));
            draw(cx);
            let index = app.read_with(cx, |app, _| {
                app.files
                    .iter()
                    .position(|file| file.new_path.as_deref() == Some(std::path::Path::new(path)))
                    .expect("the file changed")
            });
            cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(index, window, cx)));
            settle(&app, cx).await;
            draw(cx);
            // The inspector at its default width in this window.
            let panels = app.read_with(cx, |app, _| app.content_panels.clone());
            cx.update(|window, cx| {
                panels.update(cx, |panels, cx| {
                    panels.resize_panel(1, px(320.), window, cx)
                })
            });
            draw(cx);
            let steps = [
                (1000, 980),
                (1480, 980),
                (1000, 980),
                (1480, 980),
                (1480, 700),
            ];
            let list = |cx: &mut VisualTestContext| {
                app.read_with(cx, |app, _| {
                    let scroll = &app.file_scroll.0.borrow().base_handle;
                    (scroll.bounds(), scroll.offset())
                })
            };
            for (width, height) in steps {
                let at = format!("{path} at {text} pt, resized to {width} × {height}");
                let menu = cx.debug_bounds("text-review-menu").is_some();
                let (_, offset) = list(cx);
                probe::take();
                cx.simulate_resize(size(px(width as f32), px(height as f32)));
                cx.run_until_parked();
                let first = probe::take();
                let selected = cx.debug_bounds("selected-changed-file");
                let (viewport, revealed) = list(cx);
                folded |= !menu && cx.debug_bounds("text-review-menu").is_some();
                moved |= height == 700 && revealed != offset;
                // What the next frame's callbacks ask to draw.
                cx.update(|window, cx| {
                    window.simulate_next_frame(cx);
                });
                cx.run_until_parked();
                let after = probe::take();
                assert!(
                    after.is_empty(),
                    "{at}: the step asks for no further frame, but it drew {} more",
                    after.len()
                );
                draw(cx);
                let settled = probe::take();
                for region in regions {
                    let drawn: Vec<_> = first
                        .iter()
                        .filter(|frame| frame.region == *region)
                        .collect();
                    let last = settled
                        .iter()
                        .rfind(|frame| frame.region == *region)
                        .unwrap_or_else(|| panic!("{at}: {region} is drawn"));
                    assert_eq!(drawn.len(), 1, "{at}: one frame of {region}: {drawn:?}");
                    assert_eq!(drawn[0], last, "{at}: {region} as it settles");
                }
                let selected =
                    selected.unwrap_or_else(|| panic!("{at}: the selected file is drawn"));
                assert_eq!(
                    Some(selected),
                    cx.debug_bounds("selected-changed-file"),
                    "{at}: the selected file where it settles"
                );
                assert!(
                    selected.top() >= viewport.top() - px(1.)
                        && selected.bottom() <= viewport.bottom() + px(1.),
                    "{at}: the selected file {selected:?} in the list's view {viewport:?}"
                );
            }
        }
    }
    probe::stop();
    assert!(
        folded,
        "a narrowing folds the review options into their menu"
    );
    assert!(moved, "the shorter window reveals the selected file");
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A hundred changed files in Compare in a 1,480 × 980 window, the
/// forty-first selected, with the app's keys bound. Keep the returned
/// directory until the test ends.
async fn a_hundred_files_in_compare(
    cx: &mut TestAppContext,
) -> (tempfile::TempDir, Entity<GitTurtle>, &mut VisualTestContext) {
    let paths: Vec<String> = (0..100).map(|index| format!("f-{index:03}.txt")).collect();
    let files: Vec<(&str, &[u8])> = paths
        .iter()
        .map(|path| (path.as_str(), &b"line\n"[..]))
        .collect();
    let input = file_commits(&[("files", files.as_slice())]);
    let (fixture, app, cx) = history_window_from(cx, &input).await;
    cx.update(|_, cx| shortcuts::bind_keys(cx));
    cx.simulate_resize(size(px(1480.), px(980.)));
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(40, window, cx)));
    settle(&app, cx).await;
    (fixture, app, cx)
}

/// Starts the changed files' view at row `top`, then makes `request` in
/// the update that steps the inspector to `width`, and returns the
/// list's view in the one frame that draws them, which lays the list
/// out at a new width.
fn request_as_the_file_list_resizes(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    top: usize,
    width: f32,
    request: impl FnOnce(&Entity<GitTurtle>, &mut Window, &mut App),
) -> Bounds<Pixels> {
    let list = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| app.file_scroll.0.borrow().base_handle.bounds())
    };
    app.update(cx, |app, _| {
        app.file_scroll.scroll_to_item(top, ScrollStrategy::Top)
    });
    draw(cx);
    let before = list(cx);
    let panels = app.read_with(cx, |app, _| app.content_panels.clone());
    cx.update(|window, cx| {
        request(app, window, cx);
        panels.update(cx, |panels, cx| {
            panels.resize_panel(1, px(width), window, cx)
        });
    });
    let after = list(cx);
    assert_ne!(
        before.size, after.size,
        "the frame lays the list out at a new size"
    );
    after
}

/// Asserts the selected changed file is drawn at the centre of `list`.
fn assert_file_centred(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    list: Bounds<Pixels>,
    at: &str,
) {
    let row = app.read_with(cx, |app, _| px(app.settings.density.file_row_height()));
    let selected = cx
        .debug_bounds("selected-changed-file")
        .unwrap_or_else(|| panic!("{at}: the selected file is drawn"));
    assert!(
        (selected.center().y - list.center().y).abs() <= row / 2.,
        "{at}: the selected file {selected:?} at the centre of the list's view {list:?}"
    );
}

/// A scroll the changed files' list has yet to apply wins over the
/// reveal its viewport probe makes when the list is laid out at a new
/// size in the same frame. The probe reveals the selected file as it is
/// prepainted, before the list, and the list applies only the last
/// request it was given, so the probe's Nearest replaced the request: a
/// file chosen with Up from the one that starts the list's view, which
/// the keyboard's Center brings from above the view to its centre,
/// started the view instead. The two tests after this one check a file
/// that arrives and a cleared path filter the same way.
#[gpui::test]
async fn a_file_chosen_with_the_keyboard_is_centred_in_the_frame_that_resizes_its_list(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, cx) = a_hundred_files_in_compare(cx).await;
    // Up in the list, which Tab or a click gives the keyboard.
    let list = request_as_the_file_list_resizes(&app, cx, 40, 360., |app, window, cx| {
        window.focus(&app.read(cx).file_focus.clone(), cx);
        window.dispatch_keystroke(Keystroke::parse("up").unwrap(), cx);
    });
    assert_eq!(app.read_with(cx, |app, _| app.selected_file), Some(39));
    assert_file_centred(&app, cx, list, "a file chosen with Up");
}

/// The commit's files arriving again, with a file below the list's view
/// preferred, select it at the list's centre in a frame that lays the
/// list out at a new size, where the probe's reveal left it at the
/// view's foot
/// ([`a_file_chosen_with_the_keyboard_is_centred_in_the_frame_that_resizes_its_list`]).
#[gpui::test]
async fn a_preferred_file_that_arrives_is_centred_in_the_frame_that_resizes_its_list(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, cx) = a_hundred_files_in_compare(cx).await;
    let list = request_as_the_file_list_resizes(&app, cx, 0, 360., |app, window, cx| {
        app.update(cx, |app, cx| {
            app.preferred_file = Some(app.files[70].path().to_owned());
            let files = app.files.clone();
            app.receive(
                Output::Changes(files, std::time::Duration::ZERO),
                window,
                cx,
            );
        })
    });
    assert_eq!(app.read_with(cx, |app, _| app.selected_file), Some(70));
    assert_file_centred(&app, cx, list, "a preferred file that arrives");
}

/// Clearing the path filter starts the list at its first file in a frame
/// that lays the list out at a new size, past the selection it showed,
/// where the probe's reveal kept the selection in view
/// ([`a_file_chosen_with_the_keyboard_is_centred_in_the_frame_that_resizes_its_list`]).
#[gpui::test]
async fn clearing_the_path_filter_starts_the_list_at_its_top_in_the_frame_that_resizes_it(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, cx) = a_hundred_files_in_compare(cx).await;
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.file_filter
                .update(cx, |input, cx| input.set_value("f-", window, cx));
            app.change_file_filter(window, cx);
        })
    });
    crate::path_filter::filters_land(&app, cx);
    let list = request_as_the_file_list_resizes(&app, cx, 35, 360., |app, window, cx| {
        app.update(cx, |app, cx| {
            app.file_filter
                .update(cx, |input, cx| input.set_value("", window, cx));
            app.change_file_filter(window, cx);
        })
    });
    let first = cx
        .debug_bounds("changed-file-0")
        .expect("the first file is drawn");
    assert!(
        (first.top() - list.top()).abs() <= px(0.5),
        "the first file {first:?} starts the list's view {list:?}"
    );
    assert!(
        cx.debug_bounds("selected-changed-file").is_none(),
        "the selection, below the list's view, is not revealed over the request"
    );
}

/// History narrowed from 1,480 to 1,000 px draws one frame where it
/// settles ([`assert_a_width_step_draws_one_frame`]).
#[gpui::test]
async fn history_narrowed_from_1480_to_1000_draws_one_frame_where_it_settles(
    cx: &mut TestAppContext,
) {
    let (wide, narrow) = (size(px(1480.), px(980.)), size(px(1000.), px(980.)));
    assert_a_width_step_draws_one_frame(cx, None, wide, narrow).await;
}

/// History widened from 1,000 to 1,480 px draws one frame where it
/// settles; at 18 pt the step also draws its navigation again.
#[gpui::test]
async fn history_widened_from_1000_to_1480_draws_one_frame_where_it_settles(
    cx: &mut TestAppContext,
) {
    let (narrow, wide) = (size(px(1000.), px(980.)), size(px(1480.), px(980.)));
    assert_a_width_step_draws_one_frame(cx, None, narrow, wide).await;
}

/// History narrowed from 980 px to a 461 × 490 half tile draws one frame
/// where it settles, its search field's placeholder shortened in it.
#[gpui::test]
async fn history_narrowed_from_980_to_461_draws_one_frame_where_it_settles(
    cx: &mut TestAppContext,
) {
    let (wide, tile) = (size(px(980.), px(490.)), size(px(461.), px(490.)));
    assert_a_width_step_draws_one_frame(cx, None, wide, tile).await;
}

/// History widened from a 461 × 490 half tile to 980 px draws one frame
/// where it settles, its navigation drawn again at 13 pt.
#[gpui::test]
async fn history_widened_from_461_to_980_draws_one_frame_where_it_settles(cx: &mut TestAppContext) {
    let (tile, wide) = (size(px(461.), px(490.)), size(px(980.), px(490.)));
    assert_a_width_step_draws_one_frame(cx, None, tile, wide).await;
}

/// History's navigation group, drawn again when a window widens past
/// History's narrow rail, notifies no one as the frame that draws it fits
/// it and lays its panels out. The window observes its panel groups, and
/// such a notify, made while the frame was drawn, reached that observer
/// once the frame was done, as the frame before had not drawn the group,
/// and asked for a second frame (`ResizableState::fit_container`).
#[gpui::test]
async fn history_navigation_drawn_again_by_a_widening_notifies_no_one(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window(cx).await;
    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
    assert!(
        cx.debug_bounds("history-sidebar").is_none(),
        "the half tile draws History's rail"
    );
    let notified = std::rc::Rc::new(std::cell::Cell::new(0));
    let panels = app.read_with(cx, |app, _| app.history_panels.clone());
    let _observing = cx.update(|_, cx| {
        let notified = notified.clone();
        cx.observe(&panels, move |_, _| notified.set(notified.get() + 1))
    });
    cx.simulate_resize(size(px(980.), px(490.)));
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("history-sidebar").is_some(),
        "980 px draws History's navigation"
    );
    assert_eq!(
        notified.get(),
        0,
        "the group's fit and layout notified no one"
    );
}

/// The frames that laid the repository page's columns out since the last
/// call, one each, while [`crate::in_frame::probe`] watches.
fn repository_frames() -> usize {
    crate::in_frame::probe::take()
        .iter()
        .filter(|frame| frame.region == "repository-columns")
        .count()
}

/// Asserts the last frame drew `row`'s graph node inside its graph cell,
/// among the lanes History shows: the selected commit's 10 px node, as
/// [`narrowing_history_keeps_the_selected_row_and_lane_in_view`] reads it.
fn assert_lane_shown(app: &Entity<GitTurtle>, row: usize, cx: &mut VisualTestContext, at: &str) {
    let (lane, offset, capacity) = app.read_with(cx, |app, cx| {
        let rows = app.history_rows(cx);
        (
            app.graph[row].lane,
            rows.lane_offset,
            app.layout_lane_capacity(&rows.columns),
        )
    });
    assert!(
        (offset..offset + capacity).contains(&lane),
        "{at}: lane {lane} among the {capacity} from {offset}"
    );
    let graph = bounds_of(
        cx,
        format!("history-cell-{row}-{}", ColumnId::Graph as usize),
    )
    .unwrap_or_else(|| panic!("{at}: row {row}'s graph cell is drawn"));
    let drawn = cx.update(|window, _| {
        let scale = window.scale_factor();
        window.painted_quads().into_iter().any(|quad| {
            let left = px(quad.bounds.left().as_f32() / scale);
            let right = px(quad.bounds.right().as_f32() / scale);
            let middle =
                px((quad.bounds.top().as_f32() + quad.bounds.bottom().as_f32()) / 2. / scale);
            (quad.bounds.size.width.as_f32() / scale - 10.).abs() < 0.01
                && (quad.corner_radii.top_left.as_f32() / scale - 5.).abs() < 0.01
                && graph.top() <= middle
                && middle < graph.bottom()
                && left >= graph.left() - px(0.5)
                && right <= graph.right() + px(0.5)
        })
    });
    assert!(
        drawn,
        "{at}: row {row}'s node is drawn in its graph cell {graph:?}"
    );
}

/// Narrowing History from 980 px to a 461 × 490 half tile, where narrow
/// History's graph holds one lane, draws the selected commit's lane in
/// the one frame the step draws, at 13 and 18 pt: the side commit, on
/// the second lane, which the wider graph showed from its first. History
/// reveals the lane as it takes the new width, before its header and
/// rows are built ([`GitTurtle::take_history_width`]).
#[gpui::test]
async fn narrowing_history_draws_the_selected_lane_in_the_step_frame(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &references_script(2)).await;
    let side = commit_index(&app, cx, SIDE_SUBJECT);
    crate::in_frame::probe::watch();
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(980.), px(490.)));
        draw(cx);
        cx.update(|window, cx| app.update(cx, |app, cx| app.select_commit(side, window, cx)));
        settle(&app, cx).await;
        draw(cx);
        cx.update(|_, cx| app.update(cx, |app, _| app.graph_offset = 0));
        draw(cx);
        assert_lane_shown(&app, side, cx, &format!("{text} pt at 980 × 490"));
        let held = quiet_reader(&app, cx).await;
        repository_frames();
        cx.simulate_resize(size(px(461.), px(490.)));
        cx.run_until_parked();
        let at = format!("{text} pt narrowed to 461 × 490");
        assert_eq!(repository_frames(), 1, "{at}: the step draws one frame");
        assert_lane_shown(&app, side, cx, &at);
        drop(held);
    }
    crate::in_frame::probe::stop();
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A warm tab shown again at a width the window took while another tab
/// showed draws its selected commit's lane in the first frame that draws
/// it: the side commit, on the second lane, selected in a tab left at
/// 1,480 × 980, then a second tab opened and the window narrowed to a
/// 461 × 490 half tile, where narrow History's graph holds one lane. The
/// tab came back with the layout and lanes it was left with, and History
/// revealed the lane only where the window's width changed, which the
/// second tab had already taken, so the lane stayed out of view.
#[gpui::test]
async fn a_warm_tab_shown_at_another_width_draws_its_selected_lane(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &references_script(2)).await;
    let side = commit_index(&app, cx, SIDE_SUBJECT);
    cx.simulate_resize(size(px(1480.), px(980.)));
    draw(cx);
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_commit(side, window, cx)));
    settle(&app, cx).await;
    draw(cx);
    assert_lane_shown(&app, side, cx, "the first tab at 1480 × 980");
    let other = tempfile::tempdir().unwrap();
    let second = fixture_repository(other.path().join("second"));
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_repository_tab(second.path().to_owned(), window, cx)
        })
    });
    settle(&app, cx).await;
    draw(cx);
    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
    let held = quiet_reader(&app, cx).await;
    HISTORY_LANES.with_borrow_mut(|lanes| *lanes = Some(Vec::new()));
    cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(0, window, cx)));
    cx.run_until_parked();
    let lanes = HISTORY_LANES
        .with_borrow_mut(Option::take)
        .unwrap_or_default();
    assert_eq!(app.read_with(cx, |app, _| app.selected_commit), Some(side));
    let lane = app.read_with(cx, |app, _| app.graph[side].lane);
    let (first, shown) = *lanes.first().expect("the switch draws History");
    assert!(
        (first..first + shown).contains(&lane),
        "the first frame after the switch shows lane {lane} among the {shown} from {first}"
    );
    assert_lane_shown(&app, side, cx, "the first tab shown again at 461 × 490");
    drop(held);
}

/// A tab as it is left: what holds focus, where its history is scrolled,
/// the commit selected and the first lane History's graph shows.
type TabState = (Option<FocusHandle>, Point<Pixels>, Option<usize>, usize);

fn tab_state(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) -> TabState {
    cx.update(|window, cx| {
        let app = app.read(cx);
        (
            window.focused(cx),
            app.history_scroll.0.borrow().base_handle.offset(),
            app.selected_commit,
            app.graph_offset,
        )
    })
}

/// Scrolls History's list `rows` rows down from its top.
fn scroll_history_rows(app: &Entity<GitTurtle>, rows: usize, cx: &mut VisualTestContext) {
    app.update(cx, |app, _| {
        let height = app.settings.density.history_row_height();
        app.history_scroll
            .0
            .borrow()
            .base_handle
            .set_offset(point(px(0.), px(-(rows as f32) * height)));
    });
}

/// Two tabs on History in a 461 × 490 half tile, the second shown, and
/// each tab's state as it was left with the row of its selected commit.
/// The first: the side commit, on the second of narrow History's lanes,
/// which shows one, selected and its lane shown, the list a row down and
/// History's list focused. The second, a clone of the first: a commit
/// twenty rows down selected, the list scrolled to it and the commit's
/// changed files focused. Neither tab is left in a field, whose caret
/// starts to blink in a frame of the field's own as it takes focus.
async fn two_history_tabs(
    cx: &mut TestAppContext,
) -> (
    [tempfile::TempDir; 2],
    Entity<GitTurtle>,
    &mut VisualTestContext,
    [(TabState, usize); 2],
) {
    let (fixture, app, cx) = history_window_from(cx, &references_script(40)).await;
    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
    let side = commit_index(&app, cx, SIDE_SUBJECT);
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_commit(side, window, cx)));
    settle(&app, cx).await;
    scroll_history_rows(&app, 1, cx);
    cx.update(|window, cx| app.read(cx).focus.clone().focus(window, cx));
    draw(cx);
    assert_lane_shown(&app, side, cx, "the first tab as it is left");
    let first = tab_state(&app, cx);
    assert_eq!(first.3, 1, "the first tab shows the side commit's lane");
    let other = tempfile::tempdir().unwrap();
    let origin = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    fixture_git(
        other.path(),
        &["clone", "--quiet", origin.to_str().unwrap(), "second"],
    );
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_repository_tab(other.path().join("second"), window, cx)
        })
    });
    settle(&app, cx).await;
    let linear = commit_index(&app, cx, "Linear 20");
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_commit(linear, window, cx)));
    settle(&app, cx).await;
    scroll_history_rows(&app, linear - 1, cx);
    cx.update(|window, cx| app.read(cx).file_focus.clone().focus(window, cx));
    draw(cx);
    assert_lane_shown(&app, linear, cx, "the second tab as it is left");
    assert!(
        cx.update(|window, cx| {
            let app = app.read(cx);
            app.app_focus.contains(&app.file_focus, window)
        }),
        "the second tab draws its changed files"
    );
    let second = tab_state(&app, cx);
    assert_ne!(first.0, second.0, "each tab is left with focus of its own");
    assert_ne!(
        first.1, second.1,
        "each tab is left scrolled to its own place"
    );
    ([fixture, other], app, cx, [(first, side), (second, linear)])
}

/// What [`switch_warm_tab`] counted and timed, holding the window's reader
/// and executors until it drops.
struct WarmSwitch {
    /// Frames drawn as the switch's update flushed.
    frames: usize,
    /// Frames the switch's frame callbacks drew after.
    next_frame_frames: usize,
    /// The switch's update, its frames included.
    handler_ms: f64,
    /// Delivering the frame callbacks the switch left, three times.
    next_frame_ms: f64,
    _held: (crate::worker::ReaderHeld, [crate::operations::Held; 3]),
}

/// Shows tab `index` again with the window's reader and the executors it
/// saves, watches and filters through held, once every earlier reply has
/// landed, so none lands among the frames counted or the time taken: a
/// reply draws what it brings, not the switch.
async fn switch_warm_tab(
    app: &Entity<GitTurtle>,
    index: usize,
    cx: &mut VisualTestContext,
) -> WarmSwitch {
    let reader = quiet_reader(app, cx).await;
    let (operations, preferences) = app.update(cx, |app, _| {
        app.file_paths.drain();
        (
            app.operations.submit_read(|| Ok(())),
            app.preferences_writer.submit_read(|| Ok(())),
        )
    });
    operations.await.unwrap().unwrap();
    preferences.await.unwrap().unwrap();
    cx.run_until_parked();
    draw(cx);
    let executors = app.update(cx, |app, _| {
        [
            app.operations.hold(),
            app.preferences_writer.hold(),
            app.file_paths.executor().hold(),
        ]
    });
    repository_frames();
    let started = std::time::Instant::now();
    cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(index, window, cx)));
    let handler_ms = started.elapsed().as_secs_f64() * 1000.;
    cx.run_until_parked();
    let frames = repository_frames();
    let started = std::time::Instant::now();
    for _ in 0..3 {
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
        });
        cx.run_until_parked();
    }
    WarmSwitch {
        frames,
        next_frame_frames: repository_frames(),
        handler_ms,
        next_frame_ms: started.elapsed().as_secs_f64() * 1000.,
        _held: (reader, executors),
    }
}

/// Showing a warm tab again draws one frame, each way between the two
/// tabs of [`two_history_tabs`]: the frame that draws the tab as it was
/// left, focus where the person left it, its history scrolled where it
/// was and its selected commit's lane shown, and it asks for no other. A
/// switch once drew two more, which changed nothing anyone could see but
/// focus: the page's repaint drew the tab again at the next frame, and
/// focus, left on the window's root for the frame that drew the tab, came
/// back from a frame callback two frames later, with a frame of its own
/// (`GitTurtle::return_tab_focus`). Each tab is left with focus on a list
/// of its own, so a switch that gave the other tab's focus, or the shown
/// mode's list, fails here.
#[gpui::test]
async fn a_warm_tab_switch_draws_one_frame_each_way(cx: &mut TestAppContext) {
    let (_fixtures, app, cx, tabs) = two_history_tabs(cx).await;
    crate::in_frame::probe::watch();
    for (index, (state, row), at) in [
        (0, &tabs[0], "the first tab shown again"),
        (1, &tabs[1], "the second tab shown again"),
    ] {
        let switch = switch_warm_tab(&app, index, cx).await;
        assert_eq!(switch.frames, 1, "{at}: the switch draws one frame");
        assert_eq!(
            switch.next_frame_frames, 0,
            "{at}: the switch asks for no further frame"
        );
        assert_eq!(
            &tab_state(&app, cx),
            state,
            "{at}: focus, scroll, selection and lane as the tab was left"
        );
        assert!(
            cx.update(|window, cx| {
                let app = app.read(cx);
                window
                    .focused(cx)
                    .is_some_and(|focus| app.app_focus.contains(&focus, window))
            }),
            "{at}: the frame drew the focused list"
        );
        assert_lane_shown(&app, *row, cx, at);
        drop(switch);
    }
    crate::in_frame::probe::stop();
}

/// A dialog opened by its shortcut right after a warm tab is shown
/// again, before any other frame, gives focus back as it closes to the
/// control the tab came back with: a person on the keyboard shows the
/// first tab of [`two_history_tabs`] by its keys and then the second,
/// left with its changed files focused, opens GitTurtle Activity by its
/// keys and closes it with Done, whose close waits for the kit's
/// animation before the kit gives focus back; the frames drawn
/// meanwhile focus the changed files, and so does the window once the
/// animation ends. Activity keeps no opener of its own, as the command
/// palette and Keyboard Shortcuts do, so its close returns where the
/// window last saw focus (`modal_return_focus`). A first key after the
/// pointer draws a frame before it acts, which sees the tab's control;
/// on the keyboard none does, so the window last saw focus in the
/// switch's frame, on the root where the switch left it until that
/// frame gave it back (`GitTurtle::return_tab_focus`), and without the
/// return noted there Done left focus on the root, where nothing draws
/// it, until the kit's animation ended.
#[gpui::test]
async fn a_dialog_opened_right_after_a_warm_switch_returns_to_the_tabs_control(
    cx: &mut TestAppContext,
) {
    let (_fixtures, app, cx, _tabs) = two_history_tabs(cx).await;
    cx.update(|_, cx| crate::shortcuts::bind_keys(cx));
    // The first tab by its keys, as a person on the keyboard switches:
    // the window's input stays the keyboard's, so the shortcut below
    // draws no frame of its own before it acts, as a first key after
    // the pointer does.
    #[cfg(target_os = "macos")]
    cx.simulate_keystrokes("cmd-alt-1");
    #[cfg(not(target_os = "macos"))]
    cx.simulate_keystrokes("ctrl-alt-1");
    settle(&app, cx).await;
    assert_eq!(
        app.read_with(cx, |app, _| app.repository_tabs.active),
        Some(0),
        "the first tab's keys show it"
    );
    // Held through the dialog's life, so no reply draws a frame between
    // the switch and the shortcut.
    let switch = switch_warm_tab(&app, 1, cx).await;
    let files = app.read_with(cx, |app, _| app.file_focus.clone());
    let focused = |cx: &mut VisualTestContext| cx.update(|window, _| files.is_focused(window));
    assert!(
        focused(cx),
        "the tab comes back with its changed files focused"
    );
    #[cfg(target_os = "macos")]
    cx.simulate_keystrokes("cmd-shift-a");
    #[cfg(not(target_os = "macos"))]
    cx.simulate_keystrokes("ctrl-shift-a");
    assert!(
        cx.update(|window, cx| window.has_active_dialog(cx)),
        "GitTurtle Activity opens"
    );
    cx.simulate_keystrokes("enter");
    assert!(
        !cx.update(|window, cx| window.has_active_dialog(cx)),
        "Done closes it"
    );
    draw(cx);
    assert!(
        focused(cx),
        "the frames after Done focus the changed files, before the kit's animation ends"
    );
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(400));
    cx.run_until_parked();
    draw(cx);
    assert!(focused(cx), "the changed files keep focus once it ends");
    drop(switch);
}

/// The carets the last frame painted: quads in the kit's caret colour,
/// as wide as its caret.
fn painted_carets(cx: &mut VisualTestContext) -> usize {
    let caret =
        cx.read(|cx| gpui_kit::Background::from(gpui_kit::component::Theme::global(cx).caret));
    cx.update(|window, _| {
        let width = 1. * window.scale_factor();
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| {
                quad.background == caret && (quad.bounds.size.width.as_f32() - width).abs() < 0.01
            })
            .count()
    })
}

/// A warm tab left with focus in a text field comes back in one frame,
/// the field's caret drawn in it: the second tab of [`two_history_tabs`]
/// left in History's search field, with its caret shown and then hidden
/// in its blink, the first tab shown and the second shown again, before
/// the blur's last blink lands where the caret was hidden. Each return
/// draws one frame and asks for no other, the field focused and its
/// caret drawn in that frame. The kit toggled the caret as focus, given
/// back as the frame is drawn, was reported after it, so a return drew
/// a second frame that only showed the caret, or hid it
/// (`vendor/gpui-base`, `BlinkCursor::start`).
#[gpui::test]
async fn a_warm_tab_left_in_a_field_draws_one_frame_with_its_caret(cx: &mut TestAppContext) {
    let (_fixtures, app, cx, _tabs) = two_history_tabs(cx).await;
    // The caret is drawn only in the active window.
    cx.update(|window, _| window.activate_window());
    let search = app.read_with(cx, |app, cx| app.search.read(cx).focus_handle(cx));
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.search.update(cx, |search, cx| search.focus(window, cx))
        })
    });
    draw(cx);
    assert_eq!(painted_carets(cx), 1, "the focused field draws its caret");
    for left in ["shown", "hidden"] {
        if left == "hidden" {
            for _ in 0..10 {
                if painted_carets(cx) == 0 {
                    break;
                }
                cx.executor()
                    .advance_clock(std::time::Duration::from_millis(100));
                cx.run_until_parked();
                draw(cx);
            }
            assert_eq!(
                painted_carets(cx),
                0,
                "the caret is left hidden in its blink"
            );
        }
        let away = switch_warm_tab(&app, 0, cx).await;
        drop(away);
        settle(&app, cx).await;
        crate::in_frame::probe::watch();
        let back = switch_warm_tab(&app, 1, cx).await;
        crate::in_frame::probe::stop();
        let at = format!("a tab left with its caret {left}");
        assert_eq!(back.frames, 1, "{at}: the return draws one frame");
        assert_eq!(back.next_frame_frames, 0, "{at}: and asks for no other");
        assert!(
            cx.update(|window, _| search.is_focused(window)),
            "{at}: the field holds focus"
        );
        assert_eq!(painted_carets(cx), 1, "{at}: the frame draws the caret");
        drop(back);
    }
}

/// A field focused by its keys or by a click blinks its caret as it
/// did before the caret showed at once on focus (`vendor/gpui-base`,
/// `BlinkCursor::start`): History's search field, focused from the
/// commit list by Primary+F and then by a click, draws its caret in the
/// frame that focuses it, and over the next second and a half hides it
/// and shows it again. A click pauses the blink as it places the caret,
/// and a start that took the pause's end with it held the caret shown
/// for good.
#[gpui::test]
async fn a_field_focused_by_its_keys_or_a_click_blinks_its_caret(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window(cx).await;
    cx.update(|_, cx| crate::shortcuts::bind_keys(cx));
    // The caret is drawn only in the active window.
    cx.update(|window, _| window.activate_window());
    let list = app.read_with(cx, |app, _| app.focus.clone());
    let search = app.read_with(cx, |app, cx| app.search.read(cx).focus_handle(cx));
    for by in ["its keys", "a click"] {
        cx.update(|window, cx| window.focus(&list, cx));
        draw(cx);
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
        draw(cx);
        if by == "its keys" {
            #[cfg(target_os = "macos")]
            cx.simulate_keystrokes("cmd-f");
            #[cfg(not(target_os = "macos"))]
            cx.simulate_keystrokes("ctrl-f");
        } else {
            let field = app.read_with(cx, |app, cx| app.search.read(cx).input_bounds());
            cx.simulate_click(field.center(), Modifiers::default());
        }
        draw(cx);
        assert!(
            cx.update(|window, _| search.is_focused(window)),
            "{by} focuses the field"
        );
        assert_eq!(painted_carets(cx), 1, "{by}: the frame draws the caret");
        // The caret every 100 ms for a second and a half.
        let blink: Vec<usize> = (0..15)
            .map(|_| {
                cx.executor()
                    .advance_clock(std::time::Duration::from_millis(100));
                cx.run_until_parked();
                draw(cx);
                painted_carets(cx)
            })
            .collect();
        let hidden = blink.iter().position(|caret| *caret == 0);
        assert!(
            hidden.is_some_and(|hidden| blink[hidden..].contains(&1)),
            "{by}: the caret hides and shows again: {blink:?}"
        );
    }
}

/// A warm tab gives each field back the selection it was left with:
/// the second tab of [`two_history_tabs`] left with "fixture" in
/// History's search field, selected forward from its third character
/// to its fifth, then backward over the same characters, then with the
/// caret between its third and fourth and nothing selected, the first
/// tab shown and the second shown again: the field reads "fixture",
/// its selection and its caret as they were left each time. Restored
/// from its text alone, the field came back with the caret at its end
/// and nothing selected.
#[gpui::test]
async fn a_warm_tab_gives_its_fields_back_their_selection(cx: &mut TestAppContext) {
    let (_fixtures, app, cx, _tabs) = two_history_tabs(cx).await;
    let field = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, cx| {
            let search = app.search.read(cx);
            (
                search.value().to_string(),
                search.selected_range(),
                search.cursor(),
            )
        })
    };
    for (anchor, caret, at) in [
        (2, 5, "selected forward"),
        (5, 2, "selected backward"),
        (3, 3, "the caret inside the text"),
    ] {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.search.update(cx, |search, cx| {
                    search.set_value("fixture", window, cx);
                    search.set_selected_range_with_direction(
                        anchor.min(caret)..anchor.max(caret),
                        anchor > caret,
                        cx,
                    );
                })
            })
        });
        draw(cx);
        let left = field(cx);
        assert_eq!(
            left,
            (
                "fixture".to_owned(),
                anchor.min(caret)..anchor.max(caret),
                caret
            ),
            "{at}: as the tab is left"
        );
        let away = switch_warm_tab(&app, 0, cx).await;
        drop(away);
        settle(&app, cx).await;
        assert_eq!(field(cx).0, "", "{at}: the first tab's own field");
        let back = switch_warm_tab(&app, 1, cx).await;
        drop(back);
        assert_eq!(field(cx), left, "{at}: as it was left");
    }
}

/// A long search typed in History's search field comes back after a tab
/// switch with its caret where it was, at the end, in view: the second
/// tab of [`two_history_tabs`] left with a query far wider than the
/// field typed into it, the first tab shown and the second shown again,
/// the frames the return draws show the field's caret where the
/// tab left it, inside the field, with the text scrolled as it was. The
/// return gives the field its text, which a single-line field shows
/// from its start, and then its caret, whose scroll measured against
/// the text from before: the field showed its start and the caret was
/// clipped past its end until the next key (QA-87 #7; the kit's
/// `set_selected_range`, `vendor/gpui-base`).
#[gpui::test]
async fn a_long_search_keeps_its_caret_and_scroll_across_a_tab_switch(cx: &mut TestAppContext) {
    let (_fixtures, app, cx, _tabs) = two_history_tabs(cx).await;
    // The caret is drawn only in the active window.
    cx.update(|window, _| window.activate_window());
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.search.update(cx, |search, cx| search.focus(window, cx))
        })
    });
    draw(cx);
    let query = "a search for the words a commit message might hold, typed until it runs far past the end of the field";
    cx.simulate_input(query);
    settle(&app, cx).await;
    draw(cx);
    // The field's caret as drawn, and the text's scroll.
    let caret = |cx: &mut VisualTestContext| {
        let color =
            cx.read(|cx| gpui_kit::Background::from(gpui_kit::component::Theme::global(cx).caret));
        let carets: Vec<_> = cx.update(|window, _| {
            let scale = window.scale_factor();
            let width = 1. * scale;
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| {
                    quad.background == color
                        && (quad.bounds.size.width.as_f32() - width).abs() < 0.01
                })
                .map(|quad| quad.bounds.origin.x.as_f32() / scale)
                .collect()
        });
        let scroll = app.read_with(cx, |app, cx| app.search.read(cx).scroll_offset().x);
        (carets, scroll)
    };
    let window_width = cx.update(|window, _| f32::from(window.viewport_size().width));
    let (left, scrolled) = caret(cx);
    assert_eq!(left.len(), 1, "the focused field draws its caret: {left:?}");
    assert!(
        scrolled < px(0.),
        "the query runs past the field, which scrolls to its caret: {scrolled:?}"
    );
    assert!(
        left[0] > 0. && left[0] < window_width,
        "the caret {left:?} lies in the window as the tab is left"
    );
    let away = switch_warm_tab(&app, 0, cx).await;
    drop(away);
    settle(&app, cx).await;
    let back = switch_warm_tab(&app, 1, cx).await;
    let (carets, scroll) = caret(cx);
    assert_eq!(
        app.read_with(cx, |app, cx| {
            let search = app.search.read(cx);
            (search.value().to_string(), search.cursor())
        }),
        (query.to_owned(), query.len()),
        "the field reads the query, its caret at the end"
    );
    assert_eq!(carets.len(), 1, "the return draws the caret: {carets:?}");
    assert!(
        (carets[0] - left[0]).abs() < 0.5 && (scroll - scrolled).abs() < px(0.5),
        "the caret at {carets:?} and the scroll {scroll:?} are where the tab left them, at \
         {left:?} and {scrolled:?}"
    );
    drop(back);
}

/// A warm tab left while an input method composes in a field gives the
/// field back its text with the caret after it and nothing selected:
/// the second tab of [`two_history_tabs`] left with "fix" in History's
/// search field and "ing" composed after it, the input method
/// selecting the first two composed characters, the first tab shown and
/// the second shown again: the field reads "fixing", its caret at its
/// end, nothing selected. The selection was the composition's, which the
/// switch ends; given back, it selected part of the composed text.
#[gpui::test]
async fn a_warm_tab_left_mid_composition_gives_its_field_back_its_caret(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler as _;
    let (_fixtures, app, cx, _tabs) = two_history_tabs(cx).await;
    let field = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, cx| {
            let search = app.search.read(cx);
            (
                search.value().to_string(),
                search.selected_range(),
                search.cursor(),
            )
        })
    };
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.search.update(cx, |search, cx| {
                search.set_value("fix", window, cx);
                search.replace_and_mark_text_in_range(None, "ing", Some(0..2), window, cx);
            })
        })
    });
    draw(cx);
    assert_eq!(
        field(cx),
        ("fixing".to_owned(), 3..5, 6),
        "the input method selects within its composition"
    );
    let away = switch_warm_tab(&app, 0, cx).await;
    drop(away);
    settle(&app, cx).await;
    assert_eq!(field(cx).0, "", "the first tab's own field");
    let back = switch_warm_tab(&app, 1, cx).await;
    drop(back);
    assert_eq!(
        field(cx),
        ("fixing".to_owned(), 6..6, 6),
        "the composed text kept, the caret after it, nothing selected"
    );
}

/// A multi-line field gets back the caret and selection its tab left:
/// a test-only multi-line field reading "one\ntwo", left with its caret
/// at its end, with "ne\ntw" selected forward and then backward, each
/// time captured as a warm tab captures its fields, emptied as a new tab
/// empties them and given back what was captured. A multi-line field's
/// text puts its caret at its start, so a caret left at the end, which
/// the text alone was trusted to put back, returned at the start.
#[gpui::test]
fn a_multi_line_field_gets_back_its_caret_and_selection(cx: &mut TestAppContext) {
    use crate::repository_tabs::FieldSnapshot;
    cx.update(gpui_kit::init);
    let cx = cx.add_empty_window();
    let field = cx.update(|window, cx| cx.new(|cx| TextareaState::new(window, cx)));
    for (anchor, caret, at) in [
        (7, 7, "the caret at its end"),
        (1, 6, "selected forward"),
        (6, 1, "selected backward"),
    ] {
        cx.update(|window, cx| {
            let read = |cx: &App| {
                let field = field.read(cx);
                (
                    field.value().to_string(),
                    field.selected_range(),
                    field.cursor(),
                )
            };
            field.update(cx, |field, cx| {
                field.set_value("one\ntwo", window, cx);
                field.set_selected_range_with_direction(
                    anchor.min(caret)..anchor.max(caret),
                    anchor > caret,
                    cx,
                );
            });
            let left = (
                "one\ntwo".to_owned(),
                anchor.min(caret)..anchor.max(caret),
                caret,
            );
            assert_eq!(read(cx), left, "{at}: as the tab is left");
            let snapshot = FieldSnapshot::capture(&field, window, cx);
            FieldSnapshot::default().restore(&field, window, cx);
            assert_eq!(read(cx), (String::new(), 0..0, 0), "{at}: emptied");
            snapshot.restore(&field, window, cx);
            assert_eq!(read(cx), left, "{at}: as it was left");
        });
    }
}

/// A field given text while unfocused stays still: History's search
/// field, unfocused with the commit list focused, given "abc" draws the
/// frame that shows it, and over the next five seconds the field
/// notifies nothing and the window draws nothing. With the caret left
/// shown for the next focus, the edit paused the shown caret, which set
/// an unfocused field blinking, notifying it twice a second until it was
/// focused and left, as a warm tab's return, which gives each of its
/// fields its text, did on every switch (`vendor/gpui-base`,
/// `BlinkCursor::pause`).
#[gpui::test]
async fn an_unfocused_field_given_text_stays_still(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window(cx).await;
    cx.update(|window, _| window.activate_window());
    let list = app.read_with(cx, |app, _| app.focus.clone());
    cx.update(|window, cx| window.focus(&list, cx));
    draw(cx);
    let search = app.read_with(cx, |app, _| app.search.clone());
    let notified = std::rc::Rc::new(std::cell::Cell::new(0_usize));
    let counted = notified.clone();
    cx.update(|_, cx| {
        cx.observe(&search, move |_, _| counted.set(counted.get() + 1))
            .detach()
    });
    cx.update(|window, cx| search.update(cx, |search, cx| search.set_value("abc", window, cx)));
    draw(cx);
    let frames = |cx: &mut VisualTestContext| app.read_with(cx, |app, _| app.draws.len());
    let (notifies, drawn) = (notified.get(), frames(cx));
    for _ in 0..10 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(500));
        cx.run_until_parked();
    }
    assert_eq!(
        notified.get(),
        notifies,
        "the unfocused field notifies nothing more"
    );
    assert_eq!(frames(cx), drawn, "the window draws nothing more");
}

/// A focused field holds its caret while typing and blinks again after:
/// History's search field, focused by its keys and left until its
/// caret is hidden in its blink, shows the caret as "abc" is typed,
/// keeps it through the pause that follows the typing, and then blinks
/// it off and on again (`vendor/gpui-base`, `BlinkCursor::pause`).
#[gpui::test]
async fn a_focused_field_holds_its_caret_while_typing_and_blinks_after(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window(cx).await;
    cx.update(|_, cx| crate::shortcuts::bind_keys(cx));
    cx.update(|window, _| window.activate_window());
    let list = app.read_with(cx, |app, _| app.focus.clone());
    cx.update(|window, cx| window.focus(&list, cx));
    draw(cx);
    #[cfg(target_os = "macos")]
    cx.simulate_keystrokes("cmd-f");
    #[cfg(not(target_os = "macos"))]
    cx.simulate_keystrokes("ctrl-f");
    draw(cx);
    let step = |cx: &mut VisualTestContext, millis: u64| {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(millis));
        cx.run_until_parked();
        draw(cx);
        painted_carets(cx)
    };
    let mut hidden = false;
    for _ in 0..10 {
        if step(cx, 100) == 0 {
            hidden = true;
            break;
        }
    }
    assert!(hidden, "the focused field's caret blinks off");
    cx.simulate_input("abc");
    draw(cx);
    assert_eq!(
        app.read_with(cx, |app, cx| app.search.read(cx).value().to_string()),
        "abc",
        "the field takes the typing"
    );
    assert_eq!(painted_carets(cx), 1, "typing shows the caret");
    assert_eq!(step(cx, 200), 1, "the caret holds through the pause");
    let blink: Vec<usize> = (0..15).map(|_| step(cx, 100)).collect();
    let off = blink.iter().position(|caret| *caret == 0);
    assert!(
        off.is_some_and(|off| blink[off..].contains(&1)),
        "after the pause the caret blinks off and on again: {blink:?}"
    );
}

/// A field focused from code blinks only while it holds focus:
/// History's search field, focused from code (`InputState::focus`, as
/// the project hub focuses its name field when the folder picker
/// returns), draws its caret in the frame that focuses it and first
/// blinks it off one interval later; focused from code again and left
/// for the commit list before any frame is drawn, it notifies nothing
/// and the window draws nothing over the next five seconds. The kit
/// started the blink as the focus was asked for, before any frame
/// reported it, so a field left before a frame never had the blur that
/// stops it and blinked, redrawing the window twice a second, until it
/// was next focused and left (`vendor/gpui-base`, `InputState::focus`).
#[gpui::test]
async fn a_field_focused_from_code_blinks_only_while_it_holds_focus(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window(cx).await;
    // The caret is drawn only in the active window.
    cx.update(|window, _| window.activate_window());
    let list = app.read_with(cx, |app, _| app.focus.clone());
    let search = app.read_with(cx, |app, _| app.search.clone());
    let field = search.read_with(cx, |search, cx| search.focus_handle(cx));
    cx.update(|window, cx| window.focus(&list, cx));
    draw(cx);
    cx.update(|window, cx| search.update(cx, |search, cx| search.focus(window, cx)));
    draw(cx);
    assert!(
        cx.update(|window, _| field.is_focused(window)),
        "the field takes focus"
    );
    assert_eq!(
        painted_carets(cx),
        1,
        "the frame that focuses it draws the caret"
    );
    let step = |cx: &mut VisualTestContext, millis: u64| {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(millis));
        cx.run_until_parked();
        draw(cx);
        painted_carets(cx)
    };
    assert_eq!(step(cx, 499), 1, "shown until an interval has passed");
    assert_eq!(step(cx, 1), 0, "blinks off an interval after the focus");
    assert_eq!(step(cx, 500), 1, "and on again an interval later");
    cx.update(|window, cx| window.focus(&list, cx));
    draw(cx);
    let notified = std::rc::Rc::new(std::cell::Cell::new(0_usize));
    let counted = notified.clone();
    cx.update(|_, cx| {
        cx.observe(&search, move |_, _| counted.set(counted.get() + 1))
            .detach()
    });
    cx.update(|window, cx| {
        search.update(cx, |search, cx| search.focus(window, cx));
        window.focus(&list, cx);
    });
    draw(cx);
    assert!(
        cx.update(|window, _| list.is_focused(window)),
        "the commit list holds focus"
    );
    let frames = |cx: &mut VisualTestContext| app.read_with(cx, |app, _| app.draws.len());
    let (notifies, drawn) = (notified.get(), frames(cx));
    for _ in 0..10 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(500));
        cx.run_until_parked();
    }
    assert_eq!(
        notified.get(),
        notifies,
        "the field left before a frame notifies nothing more"
    );
    assert_eq!(frames(cx), drawn, "the window draws nothing more");
}

/// A focused field emptied and focused again from code, as the kit's
/// clear button does (`clean`, then `focus`), draws its caret in the
/// next frame: History's search field, focused by its keys, given "abc"
/// and left until its caret is hidden in its blink, then emptied and
/// focused from code, shows its caret at once and blinks again after.
/// An edit pauses the blink only while the caret is shown, and focus on
/// a field that holds it already is not reported again, so with the
/// blink started only by that report the caret stayed hidden for up to
/// an interval (`vendor/gpui-base`, `InputState::focus`).
#[gpui::test]
async fn a_focused_field_emptied_and_focused_from_code_shows_its_caret(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window(cx).await;
    cx.update(|_, cx| crate::shortcuts::bind_keys(cx));
    // The caret is drawn only in the active window.
    cx.update(|window, _| window.activate_window());
    let list = app.read_with(cx, |app, _| app.focus.clone());
    let search = app.read_with(cx, |app, _| app.search.clone());
    cx.update(|window, cx| window.focus(&list, cx));
    draw(cx);
    #[cfg(target_os = "macos")]
    cx.simulate_keystrokes("cmd-f");
    #[cfg(not(target_os = "macos"))]
    cx.simulate_keystrokes("ctrl-f");
    draw(cx);
    cx.simulate_input("abc");
    draw(cx);
    let step = |cx: &mut VisualTestContext, millis: u64| {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(millis));
        cx.run_until_parked();
        draw(cx);
        painted_carets(cx)
    };
    let mut hidden = false;
    for _ in 0..10 {
        if step(cx, 100) == 0 {
            hidden = true;
            break;
        }
    }
    assert!(hidden, "the focused field's caret blinks off");
    cx.update(|window, cx| {
        search.update(cx, |search, cx| {
            search.clean(window, cx);
            search.focus(window, cx);
        })
    });
    draw(cx);
    assert_eq!(
        search.read_with(cx, |search, _| search.value().to_string()),
        "",
        "the field is emptied"
    );
    assert_eq!(painted_carets(cx), 1, "the next frame draws the caret");
    let blink: Vec<usize> = (0..15).map(|_| step(cx, 100)).collect();
    let off = blink.iter().position(|caret| *caret == 0);
    assert!(
        off.is_some_and(|off| blink[off..].contains(&1)),
        "the caret blinks off and on again after: {blink:?}"
    );
}

/// A Changes tab as it is left: where its list is scrolled, the staged
/// and unstaged rows selected, the row the cursor is on, what holds
/// focus, and where the cursor's row is drawn.
type ChangesState = (
    Point<Pixels>,
    (usize, usize),
    Option<(usize, gitturtle_core::ChangeArea)>,
    Option<FocusHandle>,
    Bounds<Pixels>,
);

fn changes_state(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) -> ChangesState {
    let (offset, selected, cursor, focus, position) = cx.update(|window, cx| {
        let app = app.read(cx);
        let cursor = app.working_selected;
        let position = app.working_rows.iter().position(|row| {
            matches!(row, crate::workspace::WorkingRow::File(index, area)
                if Some((*index, *area)) == cursor)
        });
        (
            app.working_scroll.0.borrow().base_handle.offset(),
            app.selection_counts(),
            cursor,
            window.focused(cx),
            position,
        )
    });
    let position = position.expect("the cursor's row is listed");
    let row = cx
        .debug_bounds(format!("working-row-{position}").leak())
        .expect("the cursor's row is drawn");
    (offset, selected, cursor, focus, row)
}

/// Leaves the shown tab, whose worktree is `root`, on Changes listing
/// forty new files, in a 1,480 × 980 window: the list scrolled twelve
/// rows down, three rows from its thirteenth file selected, the cursor on
/// the last of them and the list focused.
async fn leave_changes_tab(
    app: &Entity<GitTurtle>,
    root: &std::path::Path,
    cx: &mut VisualTestContext,
) -> ChangesState {
    for index in 0..40 {
        std::fs::write(root.join(format!("new-{index:02}.txt")), "new\n").unwrap();
    }
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    settle(app, cx).await;
    crate::path_filter::filters_land(app, cx);
    let files: Vec<_> = app.read_with(cx, |app, _| {
        app.working_rows
            .iter()
            .filter_map(|row| match row {
                crate::workspace::WorkingRow::File(index, area) => Some((*index, *area)),
                _ => None,
            })
            .collect()
    });
    assert!(
        files.len() >= 40,
        "every new file is listed: {}",
        files.len()
    );
    cx.update(|window, cx| {
        let height =
            f32::from(window.pixel_snap(px(app.read(cx).settings.density.file_row_height())));
        app.update(cx, |app, cx| {
            app.working_scroll
                .0
                .borrow()
                .base_handle
                .set_offset(point(px(0.), px(-12. * height)));
            let (first, area) = files[12];
            app.choose_working_selection(first, area, false, false, window, cx);
            let (last, area) = files[14];
            app.choose_working_selection(last, area, false, true, window, cx);
            app.file_focus.clone().focus(window, cx);
        })
    });
    settle(app, cx).await;
    land_every_reply(app, cx);
    draw(cx);
    let state = changes_state(app, cx);
    let focus = app.read_with(cx, |app, _| app.file_focus.clone());
    assert_eq!(state.1, (0, 3), "three new files are selected");
    assert_ne!(state.0.y, px(0.), "the list is scrolled");
    assert_eq!(state.3, Some(focus), "the list is focused");
    state
}

/// A Changes tab shown again comes back as it was left, nothing drawn
/// moved: its list scrolled where it was, the rows selected and the
/// cursor on its row, drawn where it was, and the list focused. Each
/// return prepared the tab's rows again as a filter query's are, which
/// clears the selection and scrolls to the first row, so the tab came
/// back at its top with nothing selected (`GitTurtle::restore_warm_tab`).
#[gpui::test]
async fn a_warm_changes_tab_comes_back_scrolled_and_selected_as_left(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &history_script(40, 3)).await;
    cx.simulate_resize(size(px(1480.), px(980.)));
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let left = leave_changes_tab(&app, &root, cx).await;
    let other = tempfile::tempdir().unwrap();
    fixture_git(
        other.path(),
        &["clone", "--quiet", root.to_str().unwrap(), "second"],
    );
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_repository_tab(other.path().join("second"), window, cx)
        })
    });
    settle(&app, cx).await;
    for round in ["once", "again"] {
        cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(0, window, cx)));
        land_every_reply(&app, cx);
        draw(cx);
        assert_eq!(
            changes_state(&app, cx),
            left,
            "shown {round}: scroll, selection, cursor, focus and the cursor's row as left"
        );
        cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(1, window, cx)));
        land_every_reply(&app, cx);
        draw(cx);
    }
}

/// What a tab shows as it is left, in whichever mode: the mode, what
/// holds focus, History's scroll offset, selected commit and first lane
/// shown, the file compared, and Changes' scroll offset, staged and
/// unstaged rows selected and cursor.
#[derive(Debug, PartialEq)]
struct LeftTab {
    mode: &'static str,
    focus: Option<FocusHandle>,
    history: (Point<Pixels>, Option<usize>, usize),
    file: Option<usize>,
    working: (Point<Pixels>, (usize, usize), Option<WorkingCursor>),
}

type WorkingCursor = (usize, gitturtle_core::ChangeArea);

fn left_tab(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) -> LeftTab {
    cx.update(|window, cx| {
        let app = app.read(cx);
        LeftTab {
            mode: match app.mode {
                WorkspaceMode::History => "History",
                WorkspaceMode::Compare => "Compare",
                WorkspaceMode::Working => "Changes",
            },
            focus: window.focused(cx),
            history: (
                app.history_scroll.0.borrow().base_handle.offset(),
                app.selected_commit,
                app.graph_offset,
            ),
            file: app.selected_file,
            working: (
                app.working_scroll.0.borrow().base_handle.offset(),
                app.selection_counts(),
                app.working_selected,
            ),
        }
    })
}

/// Opens a clone of the shown repository, `name` in `clones`, in a tab
/// of its own, every reply landed, and returns its worktree.
async fn open_clone(
    app: &Entity<GitTurtle>,
    clones: &std::path::Path,
    name: &str,
    cx: &mut VisualTestContext,
) -> std::path::PathBuf {
    let origin = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    fixture_git(
        clones,
        &["clone", "--quiet", origin.to_str().unwrap(), name],
    );
    let root = clones.join(name);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_repository_tab(root.clone(), window, cx)
        })
    });
    settle(app, cx).await;
    land_every_reply(app, cx);
    root
}

/// Three tabs in a 1,480 × 980 window, each left in a mode of its own,
/// the third shown, and what each showed as it was left. The first on
/// History, its fifth
/// commit selected, the list a row down and focused; the second, a
/// clone of the first, on Changes as [`leave_changes_tab`] leaves it, its
/// list focused; the third, another clone, comparing its newest commit's
/// file, the diff focused. None is left in a field, whose caret starts to
/// blink in a frame of the field's own as it takes focus.
async fn tabs_in_each_mode(
    cx: &mut TestAppContext,
) -> (
    [tempfile::TempDir; 2],
    Entity<GitTurtle>,
    &mut VisualTestContext,
    [LeftTab; 3],
) {
    let (fixture, app, cx) = history_window_from(cx, &history_script(40, 3)).await;
    cx.simulate_resize(size(px(1480.), px(980.)));
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_commit(4, window, cx)));
    settle(&app, cx).await;
    scroll_history_rows(&app, 1, cx);
    cx.update(|window, cx| app.read(cx).focus.clone().focus(window, cx));
    land_every_reply(&app, cx);
    draw(cx);
    let history = left_tab(&app, cx);
    let clones = tempfile::tempdir().unwrap();
    let root = open_clone(&app, clones.path(), "changes", cx).await;
    leave_changes_tab(&app, &root, cx).await;
    let changes = left_tab(&app, cx);
    open_clone(&app, clones.path(), "compare", cx).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_commit(0, window, cx)));
    settle(&app, cx).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    cx.update(|window, cx| {
        let diff = app
            .read(cx)
            .patch_view
            .as_ref()
            .expect("the comparison shows its patch")
            .read(cx)
            .focus_handle(cx);
        diff.focus(window, cx);
    });
    land_every_reply(&app, cx);
    draw(cx);
    let compare = left_tab(&app, cx);
    assert_eq!(
        (history.mode, changes.mode, compare.mode),
        ("History", "Changes", "Compare")
    );
    for (one, other) in [
        (&history, &changes),
        (&changes, &compare),
        (&compare, &history),
    ] {
        assert_ne!(
            one.focus, other.focus,
            "each tab is left with focus of its own"
        );
    }
    ([fixture, clones], app, cx, [history, changes, compare])
}

/// Shows tab `index` again with nothing held and counts the frames the
/// window draws until every reply its return asks for has landed, and
/// the frame callbacks after them, three times, have run.
fn switch_and_land(app: &Entity<GitTurtle>, index: usize, cx: &mut VisualTestContext) -> usize {
    land_every_reply(app, cx);
    repository_frames();
    cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(index, window, cx)));
    land_every_reply(app, cx);
    for _ in 0..3 {
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
        });
        land_every_reply(app, cx);
    }
    repository_frames()
}

/// Showing a warm tab again draws one frame with nothing held, every
/// reply it asks for landed, when nothing changed on disk: each of three
/// tabs, left on History, Changes and Compare, shown again from each of
/// the others, comes back as it was left, focus where it was. The
/// replies a return asks for each drew a frame as they landed, all
/// alike: the commit draft's save, the watcher's setup, the rescan the
/// return asks for and the one the watcher asks for once registered,
/// and the watcher's check after each rescan.
#[gpui::test]
async fn a_warm_tab_switch_draws_one_frame_as_its_replies_land(cx: &mut TestAppContext) {
    let (_fixtures, app, cx, left) = tabs_in_each_mode(cx).await;
    crate::in_frame::probe::watch();
    let mut shown = 2;
    for index in [0, 1, 2, 1, 0, 2] {
        let at = format!("{} shown again from {}", left[index].mode, left[shown].mode);
        shown = index;
        assert_eq!(
            switch_and_land(&app, index, cx),
            1,
            "{at}: one frame, every reply landed"
        );
        assert_eq!(left_tab(&app, cx), left[index], "{at}: as it was left");
        assert!(
            cx.update(|window, cx| {
                let app = app.read(cx);
                window
                    .focused(cx)
                    .is_some_and(|focus| app.app_focus.contains(&focus, window))
            }),
            "{at}: the frame drew the focused control"
        );
    }
    crate::in_frame::probe::stop();
}

/// A Changes tab shown again after the window was resized while another
/// showed draws no more frames than a resize draws while Changes shows:
/// the Working inspector measures its list and composer once laid out
/// and lays them out again in a second frame where they changed. The tab
/// keeps the layout it last drew, which a resize leaves nearer than the
/// estimates a layout starts from: started again from them, the return
/// drew three frames (`GitTurtle::working_inspector_layout`).
#[gpui::test]
async fn a_changes_tab_shown_again_after_a_resize_draws_as_a_resize_does(cx: &mut TestAppContext) {
    let (_fixtures, app, cx, left) = tabs_in_each_mode(cx).await;
    crate::in_frame::probe::watch();
    assert_eq!(switch_and_land(&app, 0, cx), 1, "History shown again");
    cx.simulate_resize(size(px(1200.), px(900.)));
    land_every_reply(&app, cx);
    draw(cx);
    let returned = switch_and_land(&app, 1, cx);
    assert_eq!(
        left_tab(&app, cx).focus,
        left[1].focus,
        "focus as it was left"
    );
    repository_frames();
    cx.simulate_resize(size(px(1480.), px(980.)));
    land_every_reply(&app, cx);
    for _ in 0..3 {
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
        });
        land_every_reply(&app, cx);
    }
    let resized = repository_frames();
    crate::in_frame::probe::stop();
    assert!(
        returned <= resized,
        "the return after a resize draws {returned} frames, a resize while shown {resized}"
    );
}

/// A History tab left at its newest commits, which History follows, has
/// its rescan install the page it reads as it is shown again: the same
/// rows draw no frame of their own, and new ones, a commit made outside
/// while another tab showed, draw in one, on top. Every page installed
/// once counted as new (`history_updates::State::installed`).
#[gpui::test]
async fn a_followed_history_tab_draws_its_rescan_only_where_its_rows_change(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, cx) = history_window_from(cx, &history_script(40, 3)).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let clones = tempfile::tempdir().unwrap();
    open_clone(&app, clones.path(), "second", cx).await;
    let installed =
        |cx: &mut VisualTestContext| app.read_with(cx, |app, _| app.history_updates.installed);
    crate::in_frame::probe::watch();
    let before = installed(cx);
    assert_eq!(switch_and_land(&app, 0, cx), 1, "the same rows: one frame");
    assert_eq!(installed(cx), before, "no history that differs installed");
    assert_eq!(
        app.read_with(cx, |app, _| app
            .history_scroll
            .0
            .borrow()
            .base_handle
            .offset()
            .y),
        px(0.),
        "History follows its newest commits"
    );
    switch_and_land(&app, 1, cx);
    let commit = fixture_git_output(
        &root,
        &[
            "commit-tree",
            "HEAD^{tree}",
            "-p",
            "HEAD",
            "-m",
            "Made outside",
        ],
    );
    assert!(commit.status.success());
    let oid = String::from_utf8(commit.stdout).unwrap();
    fixture_git(&root, &["update-ref", "HEAD", oid.trim()]);
    assert_eq!(
        switch_and_land(&app, 0, cx),
        2,
        "the new commit: the switch's frame, and the rescan's"
    );
    crate::in_frame::probe::stop();
    assert_eq!(
        app.read_with(cx, |app, _| app.commits[0].oid.clone()),
        oid.trim(),
        "the new commit is on top"
    );
}

/// A followed History tab whose history changes outside the app with
/// no branch, tag or HEAD moved draws its new rows as it is shown again:
/// a reference of its own (`refs/custom/x`) made at a new commit, and then
/// deleted, adds the commit to the history and takes it away, which only
/// the history installed shows, as the references the landing compares
/// stay as they were (`history_updates::State::installed`).
#[gpui::test]
async fn a_followed_history_tab_draws_rows_a_reference_outside_its_branches_changes(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, cx) = history_window_from(cx, &history_script(40, 3)).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let clones = tempfile::tempdir().unwrap();
    open_clone(&app, clones.path(), "second", cx).await;
    let commit = fixture_git_output(
        &root,
        &[
            "commit-tree",
            "HEAD^{tree}",
            "-p",
            "HEAD",
            "-m",
            "Kept outside",
        ],
    );
    assert!(commit.status.success());
    let oid = String::from_utf8(commit.stdout).unwrap().trim().to_owned();
    let shown = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| {
            (
                app.history_updates.installed,
                app.commits.iter().any(|commit| commit.oid == oid),
                app.branches.len(),
            )
        })
    };
    crate::in_frame::probe::watch();
    switch_and_land(&app, 0, cx);
    let (installed, listed, branches) = shown(cx);
    assert!(!listed, "the commit is not in the history yet");
    for (args, at, listed) in [
        (
            vec!["update-ref", "refs/custom/x", oid.as_str()],
            "made",
            true,
        ),
        (vec!["update-ref", "-d", "refs/custom/x"], "deleted", false),
    ] {
        switch_and_land(&app, 1, cx);
        fixture_git(&root, &args);
        assert_eq!(
            switch_and_land(&app, 0, cx),
            2,
            "the reference {at}: the switch's frame, and the rescan's"
        );
        let (now, shown_now, branches_now) = shown(cx);
        assert_ne!(now, installed, "the reference {at}: a history that differs");
        assert_eq!(shown_now, listed, "the reference {at}: the rows drawn");
        assert_eq!(
            branches_now, branches,
            "the reference {at}: no branch moved"
        );
    }
    crate::in_frame::probe::stop();
}

/// A followed History tab of a shallow repository draws each rescan's
/// page as it is shown again, though the page is the one shown: a fetch
/// that deepens it outside the app gives commits new parents, and can
/// bring rows in, while every reference, the page and its length stay as
/// they were, so its page never counts as the same, and the return draws
/// a frame for its own rescan and one for the watcher's.
#[gpui::test]
async fn a_shallow_history_tab_draws_its_rescan_whatever_it_finds(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &history_script(40, 3)).await;
    let origin = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let clones = tempfile::tempdir().unwrap();
    open_clone(&app, clones.path(), "full", cx).await;
    let url = format!("file://{}", origin.display());
    fixture_git(
        clones.path(),
        &["clone", "--quiet", "--depth", "5", url.as_str(), "shallow"],
    );
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_repository_tab(clones.path().join("shallow"), window, cx)
        })
    });
    settle(&app, cx).await;
    land_every_reply(&app, cx);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.watch_through(local_refresh::Backend::InertWithRescan, window, cx)
        })
    });
    land_every_reply(&app, cx);
    assert_eq!(app.read_with(cx, |app, _| app.commits.len()), 5);
    switch_and_land(&app, 1, cx);
    crate::in_frame::probe::watch();
    let installed = app.read_with(cx, |app, _| app.history_updates.installed);
    assert_eq!(
        switch_and_land(&app, 2, cx),
        3,
        "the switch's frame, and one for each rescan: the return's and the watcher's"
    );
    assert_ne!(
        app.read_with(cx, |app, _| app.history_updates.installed),
        installed,
        "a shallow page counts as differing"
    );
    crate::in_frame::probe::stop();
}

/// A reply a warm tab's return asks for that brings something the tab
/// does not show draws it, in one frame of its own beside the switch's,
/// while the tab keeps its place: of the first tab's repository, changed
/// outside while the second showed, a branch made at HEAD, which only
/// the rescan's branches and references show, then a commit on `main`
/// that leaves the working state as it was, cued beside History's count
/// with its list kept where it was left a row down.
#[gpui::test]
async fn a_warm_tab_draws_what_its_rescan_finds_in_a_frame_of_its_own(cx: &mut TestAppContext) {
    let (_fixtures, app, cx, tabs) = two_history_tabs(cx).await;
    let root = app.read_with(cx, |app, _| app.repository_tabs.tabs[0].path.clone());
    let branches = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| {
            app.branches
                .iter()
                .map(|branch| branch.name.clone())
                .collect::<Vec<_>>()
        })
    };
    assert!(!branches(cx).contains(&"outside".to_owned()));
    fixture_git(&root, &["branch", "outside"]);
    crate::in_frame::probe::watch();
    assert_eq!(
        switch_and_land(&app, 0, cx),
        2,
        "the branch made outside: the switch's frame, and the rescan's"
    );
    assert!(branches(cx).contains(&"outside".to_owned()));
    assert_eq!(
        app.read_with(cx, |app, _| app.history_updates.pending),
        None
    );
    assert_eq!(&tab_state(&app, cx), &tabs[0].0, "the tab as it was left");
    switch_and_land(&app, 1, cx);
    let commit = fixture_git_output(
        &root,
        &[
            "commit-tree",
            "HEAD^{tree}",
            "-p",
            "HEAD",
            "-m",
            "Made outside",
        ],
    );
    assert!(commit.status.success());
    let oid = String::from_utf8(commit.stdout).unwrap();
    fixture_git(&root, &["update-ref", "HEAD", oid.trim()]);
    assert_eq!(
        switch_and_land(&app, 0, cx),
        2,
        "the commit made outside: the switch's frame, and the rescan's"
    );
    crate::in_frame::probe::stop();
    assert_eq!(
        app.read_with(cx, |app, _| app.history_updates.pending),
        Some(crate::history_updates::Update::New(1))
    );
    assert!(
        cx.debug_bounds("history-update-status").is_some(),
        "the new commit is cued"
    );
    assert_eq!(&tab_state(&app, cx), &tabs[0].0, "the tab as it was left");
}

/// A text comparison narrowed from 980 px to a 461 × 490 half tile draws
/// one frame where it settles, the changed files' filter shortened to
/// "Filter" in it at 18 pt.
#[gpui::test]
async fn a_text_comparison_narrowed_from_980_to_461_draws_one_frame_where_it_settles(
    cx: &mut TestAppContext,
) {
    let (wide, tile) = (size(px(980.), px(490.)), size(px(461.), px(490.)));
    assert_a_width_step_draws_one_frame(cx, Some("notes.txt"), wide, tile).await;
}

/// A text comparison widened from a 461 × 490 half tile to 980 px draws
/// one frame where it settles.
#[gpui::test]
async fn a_text_comparison_widened_from_461_to_980_draws_one_frame_where_it_settles(
    cx: &mut TestAppContext,
) {
    let (tile, wide) = (size(px(461.), px(490.)), size(px(980.), px(490.)));
    assert_a_width_step_draws_one_frame(cx, Some("notes.txt"), tile, wide).await;
}

/// An image comparison narrowed from 980 px to a 461 × 490 half tile
/// draws one frame where it settles.
#[gpui::test]
async fn an_image_comparison_narrowed_from_980_to_461_draws_one_frame_where_it_settles(
    cx: &mut TestAppContext,
) {
    let (wide, tile) = (size(px(980.), px(490.)), size(px(461.), px(490.)));
    assert_a_width_step_draws_one_frame(cx, Some("image.png"), wide, tile).await;
}

/// An image comparison widened from a 461 × 490 half tile to 980 px draws
/// one frame where it settles.
#[gpui::test]
async fn an_image_comparison_widened_from_461_to_980_draws_one_frame_where_it_settles(
    cx: &mut TestAppContext,
) {
    let (tile, wide) = (size(px(461.), px(490.)), size(px(980.), px(490.)));
    assert_a_width_step_draws_one_frame(cx, Some("image.png"), tile, wide).await;
}

/// The UI thread's handling of a real resize sequence, for a release
/// build: forty width steps from a 461 px half tile to 1,480 px and forty
/// back, 980 px tall, in History and comparing text and an image, at 13
/// and 18 pt, after one untimed pass of the same steps. Each step times
/// one `simulate_resize`, from before the call to its return: the
/// window's new bounds, its bounds observers and every frame drawn as the
/// update's effects flush, layout, prepaint and paint included, on the
/// test platform, with no GPU, compositor or display link. Its frames are
/// counted by the repository columns' `InFrame` record, and the frame
/// callbacks the step leaves are delivered afterwards, untimed in
/// `handler_ms` and timed apart in `next_frame_ms`, with any frame they
/// draw counted in `next_frame_frames`. The per-window width caches the
/// header and status bar keep are warm after the first pass.
#[gpui::test]
#[ignore = "Opt-in release benchmark: set GITTURTLE_WIDTH_STEPS_BENCH_OUTPUT and run with --release --ignored"]
async fn width_steps_release_benchmark(cx: &mut TestAppContext) {
    use crate::in_frame::probe;
    use crate::system_preview::tests::png;
    const STEPS: usize = 40;
    const HEIGHT: f32 = 980.;
    assert!(
        !std::hint::black_box(cfg!(debug_assertions)),
        "performance evidence requires --release"
    );
    let output = std::env::var_os("GITTURTLE_WIDTH_STEPS_BENCH_OUTPUT")
        .expect("the runner supplies the result destination");
    let (before, after) = (png(Some(b"before")), png(Some(b"after")));
    let paths: Vec<String> = (0..40).map(|index| format!("f-{index:02}.txt")).collect();
    let mut added: Vec<(&str, &[u8])> = vec![("image.png", &before), ("notes.txt", b"one\ntwo\n")];
    added.extend(paths.iter().map(|path| (path.as_str(), &b"first\n"[..])));
    let mut changed: Vec<(&str, &[u8])> =
        vec![("image.png", &after), ("notes.txt", b"one\nthree\n")];
    changed.extend(paths.iter().map(|path| (path.as_str(), &b"second\n"[..])));
    let input = file_commits(&[("add", added.as_slice()), ("change", changed.as_slice())]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    // 461 px to 1,480 px in forty steps, and back.
    let widths: Vec<f32> = (0..=STEPS)
        .map(|step| (461. + (1480. - 461.) * step as f32 / STEPS as f32).round())
        .collect();
    let sequence: Vec<f32> = widths[1..]
        .iter()
        .chain(widths.iter().rev().skip(1))
        .copied()
        .collect();
    let frames = || {
        probe::take()
            .iter()
            .filter(|frame| frame.region == "repository-columns")
            .count()
    };
    probe::watch();
    let mut series = Vec::new();
    for text in [13, 18] {
        for (surface, path) in [
            ("history", None),
            ("text_compare", Some("notes.txt")),
            ("image_compare", Some("image.png")),
        ] {
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            cx.simulate_resize(size(px(widths[0]), px(HEIGHT)));
            draw(cx);
            match path {
                None => cx
                    .update(|window, cx| app.update(cx, |app, cx| app.back_to_history(window, cx))),
                Some(path) => {
                    let index = app.read_with(cx, |app, _| {
                        app.files
                            .iter()
                            .position(|file| {
                                file.new_path.as_deref() == Some(std::path::Path::new(path))
                            })
                            .expect("the file changed")
                    });
                    cx.update(|window, cx| {
                        app.update(cx, |app, cx| app.select_file(index, window, cx))
                    });
                }
            }
            settle(&app, cx).await;
            draw(cx);
            let mut handler_ms = Vec::new();
            let mut next_frame_ms = Vec::new();
            let mut step_frames = Vec::new();
            let mut next_frame_frames = Vec::new();
            for pass in 0..2 {
                for &width in &sequence {
                    frames();
                    let started = std::time::Instant::now();
                    cx.simulate_resize(size(px(width), px(HEIGHT)));
                    let handled = started.elapsed().as_secs_f64() * 1000.;
                    cx.run_until_parked();
                    let drawn = frames();
                    let started = std::time::Instant::now();
                    cx.update(|window, cx| {
                        window.simulate_next_frame(cx);
                    });
                    cx.run_until_parked();
                    let delivered = started.elapsed().as_secs_f64() * 1000.;
                    if pass == 1 {
                        handler_ms.push(handled);
                        next_frame_ms.push(delivered);
                        step_frames.push(drawn);
                        next_frame_frames.push(frames());
                    } else {
                        frames();
                    }
                }
            }
            series.push(serde_json::json!({
                "surface": surface,
                "text_pt": text,
                "widths": sequence,
                "handler_ms": handler_ms,
                "next_frame_ms": next_frame_ms,
                "frames": step_frames,
                "next_frame_frames": next_frame_frames,
            }));
        }
    }
    probe::stop();
    let result = serde_json::json!({
        "schema": 1,
        "steps_each_way": STEPS,
        "height": HEIGHT,
        "warmup_passes": 1,
        "boundary": "One `simulate_resize` on the UI thread, from before the call to its return: the window's new bounds, its bounds observers and every frame drawn as its effects flush (layout, prepaint and paint on the test platform; no GPU, compositor or display link). `next_frame_ms` times delivering the frame callbacks the step left, and any frame they draw, separately.",
        "series": series,
    });
    std::fs::write(output, serde_json::to_vec_pretty(&result).unwrap()).unwrap();
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The UI thread's handling of a warm-tab switch, for a release build:
/// forty switches between the two tabs of [`two_history_tabs`], twenty
/// each way, at 13 and 18 pt, in their 461 × 490 half tile and in a
/// 1,480 × 980 window, after one untimed pass of the same switches. Each
/// switch times one `switch_repository_tab`, from before the call to its
/// return: the tab's state handed back and every frame drawn as the
/// update's effects flush, layout, prepaint and paint included, on the
/// test platform, with no GPU, compositor or display link. The window's
/// reader and the executors it saves, watches and filters through are
/// held through each switch, so no reply is timed or drawn
/// ([`switch_warm_tab`]). Its frames are counted by the repository
/// columns' `InFrame` record, and the frame callbacks the switch leaves
/// are delivered afterwards, three times, untimed in `handler_ms` and
/// timed apart in `next_frame_ms`, with any frame they draw counted in
/// `next_frame_frames`.
#[gpui::test]
#[ignore = "Opt-in release benchmark: set GITTURTLE_TAB_SWITCH_BENCH_OUTPUT and run with --release --ignored"]
async fn warm_tab_switch_release_benchmark(cx: &mut TestAppContext) {
    const SWITCHES: usize = 40;
    assert!(
        !std::hint::black_box(cfg!(debug_assertions)),
        "performance evidence requires --release"
    );
    let output = std::env::var_os("GITTURTLE_TAB_SWITCH_BENCH_OUTPUT")
        .expect("the runner supplies the result destination");
    let (_fixtures, app, cx, _) = two_history_tabs(cx).await;
    crate::in_frame::probe::watch();
    let mut series = Vec::new();
    for text in [13, 18] {
        for window in [size(px(461.), px(490.)), size(px(1480.), px(980.))] {
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            cx.simulate_resize(window);
            settle(&app, cx).await;
            let mut handler_ms = Vec::new();
            let mut next_frame_ms = Vec::new();
            let mut frames = Vec::new();
            let mut next_frame_frames = Vec::new();
            let mut targets = Vec::new();
            for pass in 0..2 {
                // The second tab is shown as each pass starts and ends.
                for switch in 0..SWITCHES {
                    let index = (switch + 1) % 2;
                    let timed = switch_warm_tab(&app, index, cx).await;
                    if pass == 1 {
                        handler_ms.push(timed.handler_ms);
                        next_frame_ms.push(timed.next_frame_ms);
                        frames.push(timed.frames);
                        next_frame_frames.push(timed.next_frame_frames);
                        targets.push(index);
                    }
                }
            }
            series.push(serde_json::json!({
                "text_pt": text,
                "window": [f32::from(window.width), f32::from(window.height)],
                "tabs": targets,
                "handler_ms": handler_ms,
                "next_frame_ms": next_frame_ms,
                "frames": frames,
                "next_frame_frames": next_frame_frames,
            }));
        }
    }
    crate::in_frame::probe::stop();
    let result = serde_json::json!({
        "schema": 1,
        "switches": SWITCHES,
        "warmup_passes": 1,
        "boundary": "One `switch_repository_tab` on the UI thread, from before the call to its return: the warm tab's state handed back and every frame drawn as its effects flush (layout, prepaint and paint on the test platform; no GPU, compositor or display link), with the reader and the operation, preferences and path-filter executors held. `next_frame_ms` times delivering the frame callbacks the switch left, three times, and any frame they draw, separately.",
        "series": series,
    });
    std::fs::write(output, serde_json::to_vec_pretty(&result).unwrap()).unwrap();
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A linear history of `commits` commits on `main`, with `branches` more
/// branches spread along it, for fast-import.
fn many_refs_script(commits: usize, branches: usize) -> String {
    let mut input = String::new();
    for commit in 0..commits {
        let message = format!("commit {commit}");
        let notes = format!("{commit}\n");
        input.push_str(&format!(
            "commit refs/heads/main\nmark :{}\ncommitter Fixture <fixture@example.invalid> {} +0000\ndata {}\n{message}\nM 100644 inline notes.txt\ndata {}\n{notes}\n",
            commit + 1,
            1_700_000_000 + commit,
            message.len(),
            notes.len(),
        ));
    }
    for branch in 0..branches {
        input.push_str(&format!(
            "reset refs/heads/branch-{branch:04}\nfrom :{}\n\n",
            commits - branch * commits / branches,
        ));
    }
    input + "done\n"
}

/// The UI thread's handling of a quiet read's landing that finds the
/// repository as History shows it, for a release build: a 5,000-commit
/// history with 3,000 branches, in a 1,480 × 980 window at 13 pt, its
/// first page of 500 rows shown at the top, which History follows, so
/// each landing installs the page it read again, and then all 5,000
/// rows, read as Older reads them, which it does not: a read is one page
/// of at most 500 rows (`MAX_HISTORY_PAGE`), whatever the window's
/// `limit`, so a deeper History is only ever paged to. Each landing is
/// asked for as a local change
/// asks for one, its read answered on the reader's thread off the
/// clock, then timed from before the window handles the reply to its
/// return (`run_until_parked`): the reply's comparison, applying the
/// working state, references, branches and worktrees and, where it
/// follows, the page, and any frame drawn, which a landing that finds
/// nothing new does not draw (`frames`). Forty landings each, after one
/// untimed pass of forty.
#[gpui::test]
#[ignore = "Opt-in release benchmark: set GITTURTLE_QUIET_LANDING_BENCH_OUTPUT and run with --release --ignored"]
async fn quiet_landing_release_benchmark(cx: &mut TestAppContext) {
    const LANDINGS: usize = 40;
    assert!(
        !std::hint::black_box(cfg!(debug_assertions)),
        "performance evidence requires --release"
    );
    let output = std::env::var_os("GITTURTLE_QUIET_LANDING_BENCH_OUTPUT")
        .expect("the runner supplies the result destination");
    let (_fixture, app, cx) = history_window_from(cx, &many_refs_script(5_000, 3_000)).await;
    cx.simulate_resize(size(px(1480.), px(980.)));
    land_every_reply(&app, cx);
    draw(cx);
    let rescan = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.queue_automatic_refresh(
                    crate::local_refresh::LocalChange {
                        rescan: true,
                        ..Default::default()
                    },
                    window,
                    cx,
                )
            })
        });
        app.read_with(cx, |app, _| app.worker.wait_idle());
    };
    crate::in_frame::probe::watch();
    let mut series = Vec::new();
    for (case, limit) in [("500_rows_followed", 500), ("5000_rows", 5_000)] {
        // The rows this case shows: the first page, which a rescan
        // installs, then each page Older reads after it.
        rescan(cx);
        land_every_reply(&app, cx);
        while let Some(offset) = app.read_with(cx, |app, _| {
            app.history_paging
                .next_offset
                .filter(|_| app.commits.len() < limit)
        }) {
            cx.update(|window, cx| {
                app.update(cx, |app, cx| app.request_history_page(offset, window, cx))
            });
            land_every_reply(&app, cx);
        }
        draw(cx);
        let (rows, refs) = app.read_with(cx, |app, _| (app.commits.len(), app.branches.len()));
        assert_eq!(rows, limit, "{case}: the rows shown");
        assert!(refs > 3_000, "{case}: every branch listed");
        let mut landing_ms = Vec::new();
        let mut frames = Vec::new();
        for pass in 0..2 {
            for _ in 0..LANDINGS {
                rescan(cx);
                repository_frames();
                let started = std::time::Instant::now();
                cx.run_until_parked();
                let landed = started.elapsed().as_secs_f64() * 1000.;
                let drawn = repository_frames();
                // The watcher's check after the read, untimed.
                land_every_reply(&app, cx);
                if pass == 1 {
                    landing_ms.push(landed);
                    frames.push(drawn + repository_frames());
                } else {
                    repository_frames();
                }
            }
        }
        series.push(serde_json::json!({
            "case": case,
            "rows": rows,
            "branches": refs,
            "landing_ms": landing_ms,
            "frames": frames,
        }));
    }
    crate::in_frame::probe::stop();
    let result = serde_json::json!({
        "schema": 1,
        "landings": LANDINGS,
        "warmup_passes": 1,
        "boundary": "One quiet read's landing on the UI thread, its read already answered on the reader's thread: from before `run_until_parked` hands the window the reply to its return, the comparison, applying the working state, references, branches and worktrees and, where History follows its newest, the page, and any frame drawn (layout, prepaint and paint on the test platform; no GPU, compositor or display link). The watcher's check the landing asks for is answered and landed afterwards, untimed; `frames` counts any frame either drew.",
        "series": series,
    });
    std::fs::write(output, serde_json::to_vec_pretty(&result).unwrap()).unwrap();
}

/// The UI thread's frame at rest, for a release build: the repository
/// page of [`working_window`] (its branch, three working files and forty
/// commits) in History, whose scope toolbar lays out its count, and in
/// Changes, whose action bar draws the branch's edge, an empty state
/// (`branch-edge`), and on the Projects page with four recent projects,
/// each in a 1,480 × 800 window and a 461 × 490 half tile at 13 pt, with
/// quiet reads held so nothing it shows changes. Each frame times one
/// `app.update` that notifies the app, as a hover or a caret's
/// blink does, from before the call to its return: the effects it
/// flushes draw the window it dirtied, once (the test app's
/// `flush_effects`), with the root render, the chrome's header and
/// action bar with the widths they lay out, the page, layout, prepaint
/// and paint, on the test platform, with no GPU, compositor or display
/// link. `cpu_ms` is the UI thread's CPU time (`CLOCK_THREAD_CPUTIME_ID`)
/// and `wall_ms` the elapsed time, each for 300 frames after 30 untimed,
/// with each series' median, p95 and p99 (nearest rank); `allocations`
/// counts the heap allocations the UI thread made across the same call
/// (the test binary's counting allocator, `test_support::allocations`),
/// which a chrome that formats nothing at rest lowers by each string it
/// stopped building; `frames` counts the repository columns each timed
/// update's draw laid out, which the benchmark asserts is one on the
/// repository page and none on Projects.
///
/// Built and run from the workspace root (the app crate has no library
/// target, so the test binary is built alone and run by its path),
/// pinned to performance cores (`lscpu -e`; cores 4–11 on the Asahi M2
/// Pro host):
///
/// ```text
/// cargo test --locked --release -p gitturtle --bin gitturtle --no-run
/// GITTURTLE_CHROME_REST_BENCH_OUTPUT=/absolute/path/chrome-rest.json \
///     taskset -c 4-11 <the executable the build printed> \
///     --ignored --exact views::tests::chrome_at_rest_release_benchmark \
///     --test-threads=1
/// ```
#[gpui::test]
#[ignore = "Opt-in release benchmark: set GITTURTLE_CHROME_REST_BENCH_OUTPUT and run with --release --ignored"]
async fn chrome_at_rest_release_benchmark(cx: &mut TestAppContext) {
    const FRAMES: usize = 300;
    const WARMUP: usize = 30;
    assert!(
        !std::hint::black_box(cfg!(debug_assertions)),
        "performance evidence requires --release"
    );
    let output = std::env::var_os("GITTURTLE_CHROME_REST_BENCH_OUTPUT")
        .expect("the runner supplies the result destination");
    let thread_cpu_ms = || {
        let mut time = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: writes into a local.
        let rc = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut time) };
        assert_eq!(rc, 0);
        time.tv_sec as f64 * 1000. + time.tv_nsec as f64 / 1_000_000.
    };
    let summary = |samples: &[f64]| {
        let mut sorted = samples.to_vec();
        sorted.sort_by(f64::total_cmp);
        let rank = |quantile: f64| {
            let rank = (quantile * sorted.len() as f64).ceil() as usize;
            sorted[rank.clamp(1, sorted.len()) - 1]
        };
        serde_json::json!({ "median": rank(0.5), "p95": rank(0.95), "p99": rank(0.99) })
    };
    let (_fixture, app, cx) = working_window(cx).await;
    hold_quiet_reads_for_test(&app, cx);
    crate::in_frame::probe::watch();
    let mut series = Vec::new();
    for surface in ["history", "changes", "projects"] {
        for window_size in [size(px(1480.), px(800.)), size(px(461.), px(490.))] {
            cx.update(|window, cx| {
                appearance::apply_text_sizes(13, 12, window, cx);
                app.update(cx, |app, cx| match surface {
                    "history" => app.show_history(window, cx),
                    "changes" => app.show_working(window, cx),
                    _ => {
                        if app.page != AppPage::Projects {
                            // Four recent projects, so the series
                            // cover the recent rows.
                            let recent = ["narrow", "turtle-core", "turtle-docs", "turtle-site"]
                                .map(|name| _fixture.path().join(name))
                                .to_vec();
                            app.hub.update(cx, |hub, cx| hub.set_recent(recent, cx));
                            app.show_projects(window, cx)
                        }
                    }
                });
            });
            cx.simulate_resize(window_size);
            settle(&app, cx).await;
            let shown = app.read_with(cx, |app, _| match surface {
                "history" => app.page == AppPage::Repository && app.mode == WorkspaceMode::History,
                "changes" => app.page == AppPage::Repository && app.mode == WorkspaceMode::Working,
                _ => app.page == AppPage::Projects,
            });
            assert!(shown, "{surface}: the page shown");
            if surface == "changes" {
                // In the last frame's bounds, which no earlier page's
                // frame can answer for.
                assert!(
                    cx.debug_bounds("branch-edge-line").is_some(),
                    "changes: the action bar draws the branch's edge"
                );
            }
            let mut cpu_ms = Vec::new();
            let mut wall_ms = Vec::new();
            let mut allocations = Vec::new();
            let mut frames = Vec::new();
            // Whether each timed update drew the hub's recent panel, its
            // count's node written again (the written nodes' order
            // advancing), and left a recent row in its frame, so a
            // Projects page whose flush drew nothing cannot pass for one
            // at rest.
            let mut hub_drawn = Vec::new();
            let count_written = || {
                crate::native_accessibility::written::get("recent-projects-count")
                    .map(|written| written.order)
            };
            for frame in 0..WARMUP + FRAMES {
                cx.update(|window, cx| window.simulate_next_frame(cx));
                cx.run_until_parked();
                repository_frames();
                let written = count_written();
                // The update's effects draw the window it dirtied, once,
                // before it returns (the test app's `flush_effects`).
                let allocated = crate::test_support::allocations();
                let (cpu, wall) = (thread_cpu_ms(), std::time::Instant::now());
                app.update(cx, |_, cx| cx.notify());
                let (cpu, wall) = (thread_cpu_ms() - cpu, wall.elapsed().as_secs_f64() * 1000.);
                let allocated = crate::test_support::allocations() - allocated;
                let drawn =
                    count_written() > written && cx.debug_bounds("recent-project-0").is_some();
                cx.run_until_parked();
                if frame >= WARMUP {
                    cpu_ms.push(cpu);
                    wall_ms.push(wall);
                    allocations.push(allocated);
                    frames.push(repository_frames());
                    hub_drawn.push(drawn);
                }
            }
            let columns = usize::from(surface != "projects");
            assert!(
                frames.iter().all(|&drawn| drawn == columns),
                "{surface}: every timed update draws the page once: {frames:?}"
            );
            if surface == "projects" {
                assert!(
                    hub_drawn.iter().all(|&drawn| drawn),
                    "projects: every timed update draws the recent rows and their count: \
                     {hub_drawn:?}"
                );
            }
            series.push(serde_json::json!({
                "surface": surface,
                "text_pt": 13,
                "window": [f32::from(window_size.width), f32::from(window_size.height)],
                "cpu_ms_summary": summary(&cpu_ms),
                "wall_ms_summary": summary(&wall_ms),
                "allocations_summary": summary(
                    &allocations.iter().map(|&made| made as f64).collect::<Vec<_>>()
                ),
                "cpu_ms": cpu_ms,
                "wall_ms": wall_ms,
                "allocations": allocations,
                "frames": frames,
            }));
        }
    }
    crate::in_frame::probe::stop();
    let result = serde_json::json!({
        "schema": 2,
        "frames": FRAMES,
        "warmup_frames": WARMUP,
        "boundary": "One `app.update` on the UI thread that notifies the app with nothing it shows changed, from before the call to its return: the notification and the effects it flushes, which draw the window it dirtied once (the root render, the repository chrome and page or the Projects page, layout, prepaint and paint on the test platform; no GPU, compositor or display link), quiet reads held. `cpu_ms` is the UI thread's CPU time across the call, `wall_ms` its elapsed time, `allocations` the UI thread's heap allocations across it (the test binary's counting allocator); `frames` counts the repository columns that draw laid out (none on Projects). The frame callbacks before it and any work it leaves queued are delivered untimed.",
        "series": series,
    });
    std::fs::write(output, serde_json::to_vec_pretty(&result).unwrap()).unwrap();
}

/// Every choice the repository page's width makes reads one width: the
/// window's less the project pane as its group draws it. The page drew
/// its rail from its width in the frame, while Toggle Sidebar, the
/// palette's entry and the width a drag of the inspector saves read the
/// window less the pane's saved width: with the pane dragged to 300 px
/// in a 1,200 px window, then narrowed to 1,000 px, the page had 750 px
/// and drew the narrow rail, but they read 800 px, so Toggle Sidebar
/// changed the choice with nothing drawn differently, the palette
/// offered it, and a drag that drew the inspector 400 px wide saved
/// 280 px, the end of the range a wide page gives it.
#[gpui::test]
async fn the_page_beside_the_project_pane_takes_one_width(cx: &mut TestAppContext) {
    use crate::command_palette::CommandId;
    let (_fixture, app, cx) = history_window(cx).await;
    cx.simulate_resize(size(px(1200.), px(980.)));
    app.update(cx, |app, cx| {
        app.settings.project_pane = true;
        cx.notify();
    });
    draw(cx);
    // As a drag of the pane's edge leaves it and saves it.
    let pane = app.read_with(cx, |app, _| app.project_panels.clone());
    cx.update(|window, cx| {
        pane.update(cx, |panels, cx| {
            panels.resize_panel(0, px(300.), window, cx)
        })
    });
    app.update(cx, |app, _| app.settings.project_pane_width = 300.);
    draw(cx);
    cx.simulate_resize(size(px(1000.), px(980.)));
    draw(cx);
    assert!(
        cx.debug_bounds("history-sidebar").is_none(),
        "the 750 px page draws the narrow rail"
    );
    assert!(
        cx.debug_bounds("repository-rail").is_some(),
        "the 750 px page draws the narrow rail"
    );
    let narrow = Some("Widen the window to show branches and worktrees");
    let state = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let app = app.read(cx);
            (
                app.sidebar,
                app.menu_command_reason(CommandId::Sidebar, window, cx),
            )
        })
    };
    assert_eq!(state(cx), (true, narrow), "the palette refuses it");
    cx.update(|window, cx| app.update(cx, |app, cx| app.toggle_sidebar(window, cx)));
    draw(cx);
    assert_eq!(state(cx), (true, narrow), "Toggle Sidebar keeps the choice");
    assert_eq!(app.read_with(cx, |app, _| app.navigation_refusals), 1);
    // A drag of the inspector's edge, and the width its end saves.
    let content = app.read_with(cx, |app, _| app.content_panels.clone());
    cx.update(|window, cx| {
        content.update(cx, |panels, cx| {
            panels.resize_panel(1, px(400.), window, cx)
        })
    });
    draw(cx);
    let drawn = app.read_with(cx, |app, cx| app.content_panels.read(cx).sizes()[1]);
    assert_eq!(drawn, px(400.), "the inspector drawn as dragged");
    let saved = cx.update(|window, cx| {
        app.read(cx)
            .bounded_inspector_width(f32::from(drawn), window, cx)
    });
    assert_eq!(saved, 400., "the drag saves the width it drew");
}

/// The page's one width reads the project pane and the page at the
/// device pixels their edges are drawn on. The group fits the pane to a
/// fraction of a pixel and the panel is laid out at a device pixel: with
/// the pane at 240 px in a 1,200 px window narrowed to 1,061 px, it is
/// drawn 212 px wide beside an 849 px page, where the page's width once
/// read the 212.2 px it was fitted to, 848.8 px. At a fractional scale
/// factor the body is laid out at whole device pixels too, and its group
/// is fitted to that width: at 1.5, 1,060.67 px in a 1,061 px window,
/// where a 250 px pane narrowed from 1,200 px is drawn at 331 device
/// pixels beside an 840 px page (1,260), which the page's width once read
/// as the window's 1,061 px less the pane, 840.33 px. The group is fitted
/// already only at exactly the body's width: narrowed by one pixel, from
/// 1,002 to 1,001 px at 1.25 and from 1,061 to 1,060 px at 1.5, the body
/// loses 0.8 and 0.67 px, and a pane dragged to 240.5 and 240.4 px is
/// rescaled to 300 and 360 device pixels. Within a device pixel of the
/// window's content, the group was taken as fitted and the pane expected
/// at 301 and 361. Each pane is also read as the frame before the
/// narrowing expects the narrower window to draw it, before its group is
/// fitted to the new width. Without the pane the page is the body, at
/// 1.5 in a 1,061 px window 1,060.67 px, the width its content columns
/// are laid out at, which the page's width once read as 1,061 px.
#[gpui::test]
async fn the_page_reads_the_project_pane_at_the_pixel_it_is_drawn(cx: &mut TestAppContext) {
    use crate::in_frame::probe;
    let (_fixture, app, cx) = history_window(cx).await;
    app.update(cx, |app, cx| {
        app.settings.project_pane = true;
        cx.notify();
    });
    let panels = app.read_with(cx, |app, _| app.project_panels.clone());
    // The pane and the page as a window `viewport` wide draws them, and
    // this window's page.
    let read = |viewport: f32, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let app = app.read(cx);
            (
                app.drawn_project_pane_width(px(viewport), window, cx),
                app.repository_width(window, cx),
            )
        })
    };
    probe::watch();
    // The scale factor, the window's widths before and after, the width
    // the pane is dragged to, and the pane and the page drawn after, in
    // device pixels.
    for (scale, from, to, dragged, pane, page) in [
        (2., 1200., 1061., 240., 424., 1698.),
        (1.5, 1200., 1061., 250., 331., 1260.),
        (1.25, 1002., 1001., 240.5, 300., 951.),
        (1.5, 1061., 1060., 240.4, 360., 1230.),
    ] {
        let at = format!(
            "at scale factor {scale}, the pane dragged to {dragged} px at {from} px \
             and narrowed to {to} px"
        );
        let (pane, page) = (px(pane / scale), px(page / scale));
        // A resize takes the test window's own factor, 2.
        let resize = |width: f32, cx: &mut VisualTestContext| {
            cx.simulate_resize(size(px(width), px(980.)));
            cx.update(|window, _| window.set_scale_factor(scale));
            draw(cx);
        };
        resize(from, cx);
        cx.update(|window, cx| {
            panels.update(cx, |panels, cx| {
                panels.resize_panel(0, px(dragged), window, cx)
            })
        });
        draw(cx);
        let before = read(to, cx).0;
        resize(to, cx);
        let drawn = probe::take()
            .into_iter()
            .rfind(|frame| frame.region == "workspace-columns")
            .expect("the project pane beside the page");
        let part = |name: &str| drawn.part(name).expect(name).size.width;
        assert_eq!(part("project-pane-panel"), pane, "{at}: the pane drawn");
        assert_eq!(part("page-panel"), page, "{at}: the page drawn");
        assert_eq!(before, pane, "{at}: the pane expected before as drawn");
        assert_eq!(read(to, cx), (pane, page), "{at}: the pane and page read");
    }
    probe::stop();
    // Without the pane the page is the body as the layout draws it, the
    // width its content columns are laid out at: at scale factor 1.5,
    // 1,591 device pixels in a 1,061 px window.
    app.update(cx, |app, cx| {
        app.settings.project_pane = false;
        cx.notify();
    });
    cx.simulate_resize(size(px(1061.), px(980.)));
    cx.update(|window, _| window.set_scale_factor(1.5));
    draw(cx);
    let page = cx.update(|window, cx| {
        let app = app.read(cx);
        (
            app.repository_width(window, cx),
            app.content_panels.read(cx).container_size(),
        )
    });
    let body = px(1591. / 1.5);
    assert_eq!(page, (body, body), "the page without the pane");
    cx.update(|window, _| window.set_scale_factor(2.));
}

/// The body's size is predicted at the size the layout draws it
/// ([`laid_out_size`]), with the platform's own decorations and inside
/// a client-decorated frame, which a test window cannot have: the frame
/// is laid out here as the toolkit's `window_border` lays it out, its
/// 20 px shadow padding, then its 1 px border, on each untiled side. At
/// scale factor 1.5 the layout rounds the padding to 30 device pixels and
/// the border, a stroke, to 1, so a 1,061 px window's body is drawn at
/// 1,529 device pixels; its content less 42 px and snapped, 1,528. The
/// scale factors include Wayland's 1.2 and 4/3 (n/120), where the
/// padding is not a whole number of device pixels until rounded: 26.67
/// at 4/3, laid out at 27. The window's height changes with its width,
/// so both of the body's far edges are snapped from every fraction of a
/// device pixel the scale factors give.
#[gpui::test]
fn the_body_is_predicted_at_the_size_it_is_laid_out(cx: &mut TestAppContext) {
    struct Frame {
        decorations: Decorations,
        paddings: Edges<Pixels>,
    }
    impl Render for Frame {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let tiling = match self.decorations {
                Decorations::Server => None,
                Decorations::Client { tiling } => Some(tiling),
            };
            let untiled = |side: fn(&Tiling) -> bool| tiling.is_some_and(|t| !side(&t));
            div()
                .size_full()
                .flex()
                .flex_col()
                .pt(self.paddings.top)
                .pr(self.paddings.right)
                .pb(self.paddings.bottom)
                .pl(self.paddings.left)
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .when(untiled(|t| t.top), |frame| frame.border_t(px(1.)))
                        .when(untiled(|t| t.right), |frame| frame.border_r(px(1.)))
                        .when(untiled(|t| t.bottom), |frame| frame.border_b(px(1.)))
                        .when(untiled(|t| t.left), |frame| frame.border_l(px(1.)))
                        .child(div().size_full().debug_selector(|| "body".into())),
                )
        }
    }
    let untiled = Decorations::Client {
        tiling: Tiling::default(),
    };
    // A window snapped into a screen's top-left corner: the toolkit
    // gives it no padding on those sides either.
    let tiled = Decorations::Client {
        tiling: Tiling {
            top: true,
            left: true,
            ..Tiling::default()
        },
    };
    let paddings = Edges::all(px(20.));
    let frames = [
        (Decorations::Server, Edges::default()),
        (untiled, paddings),
        (
            tiled,
            Edges {
                top: px(0.),
                left: px(0.),
                ..paddings
            },
        ),
    ];
    let (view, cx) = cx.add_window_view(|_, _| Frame {
        decorations: Decorations::Server,
        paddings: Edges::default(),
    });
    for (decorations, paddings) in frames {
        view.update(cx, |frame, cx| {
            frame.decorations = decorations;
            frame.paddings = paddings;
            cx.notify();
        });
        for scale in [1., 1.2, 1.25, 4. / 3., 1.5, 1.75, 2.] {
            for width in [1000., 1001., 1002., 1060., 1061.] {
                let viewport = size(px(width), px(width - 400.));
                cx.simulate_resize(viewport);
                cx.update(|window, cx| {
                    window.set_scale_factor(scale);
                    window.draw(cx).clear(cx);
                });
                let drawn = cx.debug_bounds("body").expect("the body").size;
                assert_eq!(
                    laid_out_size(viewport, scale, decorations, paddings),
                    drawn,
                    "a {viewport:?} window at scale factor {scale} in {decorations:?}"
                );
            }
        }
    }
    assert_eq!(
        laid_out_size(size(px(1061.), px(661.)), 1.5, untiled, paddings),
        size(px(1529. / 1.5), px(929. / 1.5))
    );
}

/// The full header and the status bar choose their forms for the width
/// they are drawn at, the body's as it is laid out ([`body_size`]), in a
/// client-decorated frame at a fractional scale factor too. The window is
/// laid out in a copy of the toolkit's untiled frame, its 20 px padding
/// and 1 px border, which the app takes for its own ([`TEST_FRAME`]), at
/// scale factor 1.5, where the frame takes 31 device pixels a side. It is
/// taken a device pixel at a time across a breakpoint of the header's
/// trailing controls and, with the local watch unable to start, one of
/// the status bar beside its warning. At every step the header's height,
/// its trailing controls and History's Projects slot, and the bar's hints
/// and Details…, are the forms a header and a bar as wide as they are
/// drawn have room for. Decided from the window less the frame's insets
/// unrounded, as the window's content once was, a device pixel narrower
/// than the body is drawn, each kept its narrower form at its breakpoint,
/// where the wider one fit.
#[gpui::test]
async fn the_header_and_status_bar_fit_the_body_they_are_drawn_in(cx: &mut TestAppContext) {
    let paddings = Edges::all(px(20.));
    let frame = (
        Decorations::Client {
            tiling: Tiling::default(),
        },
        paddings,
    );
    let (_fixture, app, cx) =
        styled_history_window(cx, history_script(2, 3).as_bytes(), move |root| {
            root.p(paddings.left).border_1()
        })
        .await;
    let _frame = Seam::new(&TEST_FRAME, Some(frame));
    let scale = 1.5;
    // The window whose body is laid out `device` device pixels wide: the
    // frame's insets are whole device pixels.
    let insets =
        px(1000.) - laid_out_size(size(px(1000.), px(980.)), scale, frame.0, frame.1).width;
    let viewport = move |device: u32| size(px(device as f32 / scale) + insets, px(980.));
    // The header's narrow form, as the body `device` device pixels wide
    // decides it.
    let narrow =
        move |device: u32| px(device as f32 / scale) < appearance::ui_size(COMPACT_HEADER_WIDTH);
    let step = move |device: u32, cx: &mut VisualTestContext| {
        cx.simulate_resize(viewport(device));
        cx.update(|window, _| window.set_scale_factor(scale));
        draw(cx);
        let body = px(device as f32 / scale);
        assert_eq!(
            cx.update(|window, _| body_size(window).width),
            body,
            "the body predicted at {device} device pixels"
        );
        (body, format!("a body {device} device pixels wide"))
    };

    // The full header's height, its trailing controls and whether
    // History's root keeps the Projects slot, for a header `width` wide.
    let header = |app: &GitTurtle, width: Pixels, narrow: bool, window: &Window| {
        let widths = app.chrome_widths(window);
        let height =
            |projects| app.full_header_height(width, narrow, projects, false, &widths, window);
        (
            height(app.back_label() != "Back to Projects"),
            app.full_header_layout(width, narrow, true, false, &widths, window)
                .trailing,
            height(true) <= height(false),
        )
    };
    // The narrowest body from 461 px whose trailing controls are laid out
    // unlike a body's a device pixel narrower, measured at this scale.
    step(1500, cx);
    let breakpoint = cx
        .update(|window, cx| {
            let app = app.read(cx);
            let trailing =
                |device: u32| header(app, px(device as f32 / scale), narrow(device), window).1;
            (692..2220).find(|&device| {
                narrow(device) == narrow(device - 1) && trailing(device) != trailing(device - 1)
            })
        })
        .expect("the trailing controls change between 461 and 1,480 px");
    let mut seen = Vec::new();
    for device in breakpoint - 2..breakpoint + 2 {
        let (body, at) = step(device, cx);
        let drawn = cx.debug_bounds("repository-header").expect("the header");
        assert_eq!(drawn.size.width, body, "{at}: the header spans the body");
        let (chosen, fits) = cx.update(|window, cx| {
            let app = app.read(cx);
            let widths = app.chrome_widths(window);
            assert!(!app.chrome(window, cx).is_compact(), "{at}");
            (
                (
                    app.full_chrome_heights(&widths, window, cx).0,
                    app.trailing(body_size(window).width, narrow(device), &widths, window),
                    app.keeps_projects_slot(
                        body_size(window).width,
                        narrow(device),
                        &widths,
                        window,
                    ),
                ),
                header(app, drawn.size.width, narrow(device), window),
            )
        });
        assert_eq!(chosen, fits, "{at}: the header");
        seen.push(chosen.1);
    }
    seen.dedup();
    assert!(seen.len() > 1, "the walk crosses a breakpoint: {seen:?}");

    crate::width_walk::unwatch(&app, cx);
    step(1500, cx);
    // The bar `width` wide, keeping Cancel's room where a full header
    // as wide sends the widest label's status there.
    let bar = |app: &GitTurtle, width: Pixels, window: &mut Window, cx: &mut App| {
        let widths = app.chrome_widths(window);
        let narrow = width < appearance::ui_size(COMPACT_HEADER_WIDTH);
        let room = app
            .header_arrangement(width, narrow, &widths, window)
            .bar_room;
        app.fit_status_bar_in(width, room, false, window, cx)
    };
    let breakpoint = cx
        .update(|window, cx| {
            app.update(cx, |app, cx| {
                let mut fit = |device: u32| bar(app, px(device as f32 / scale), window, cx);
                let mut narrower = fit(691);
                (692..2220).find(|&device| {
                    let wider = fit(device);
                    let changed = wider != narrower;
                    narrower = wider;
                    changed
                })
            })
        })
        .expect("the status bar changes form between 461 and 1,480 px");
    let mut seen = Vec::new();
    for device in breakpoint - 2..breakpoint + 2 {
        let (body, at) = step(device, cx);
        let drawn = cx.debug_bounds("status-bar").expect("the status bar");
        assert_eq!(
            drawn.size.width, body,
            "{at}: the status bar spans the body"
        );
        let (chosen, fits) = cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                let plan = app.frame_plan(window, cx);
                (
                    app.fit_status_bar(plan, window, cx),
                    bar(app, drawn.size.width, window, cx),
                )
            })
        });
        assert_eq!(chosen, fits, "{at}: the status bar");
        seen.push(chosen);
    }
    seen.dedup();
    assert!(seen.len() > 1, "the walk crosses a breakpoint: {seen:?}");
}

/// The tab strip's labels, the compact header's name and turtle and the
/// chrome's full or compact form are decided for the body they are drawn
/// in and drawn in the first frame after a resize: one frame, one form
/// and one size per width. In the client-decorated frame
/// ([`TEST_FRAME`]) at scale factors 1, 1.25, 1.5 and 2 the body is taken
/// a device pixel at a time across
/// each width at which a form of the tab strip's labels starts to fit, at
/// 13 and 18 pt, across the compact header's turtle breakpoint at 18 pt
/// in a 490 px tall window, and across the height at which the full
/// chrome leaves History its minimum at 13 pt. At every step the first
/// frame draws the chrome where the settled frame does. Menu, Workspaces
/// and the tab list are as wide as predicted, the tab whole beside a
/// label and a label gone only where the list could not hold it, and
/// from the narrowest width walked to the widest each label changes
/// once at most (ranked by the room each form labels, Menu's went off,
/// on and off again); the compact header keeps one row, its name in exactly the room predicted
/// for it and the turtle where that keeps the name 100 px; the full
/// chrome's tab strip, header, action bar and status bar take the
/// heights predicted for them, so History keeps its minimum, and the
/// compact chrome comes where they would not leave it. With labels
/// measured to whole pixels alone, as a whole scale factor lays them out,
/// a 71 px Menu was drawn 71⅓ px wide at 1.5 and a tab predicted whole
/// beside a label was cut. The strip holds two tabs, each at its 220 px
/// cap: one tab beside Workspaces' label fits from 425 device pixels at
/// 13 pt and 1x in macOS's strip, which holds no Menu, below every body
/// walked, so hosted macOS 15 crossed no breakpoint there.
#[gpui::test]
async fn the_tab_strip_and_the_chrome_fit_the_body_they_are_drawn_in(cx: &mut TestAppContext) {
    use std::collections::BTreeSet;
    let paddings = Edges::all(px(20.));
    let frame = (
        Decorations::Client {
            tiling: Tiling::default(),
        },
        paddings,
    );
    let (_fixture, app, cx) =
        styled_history_window(cx, history_script(2, 3).as_bytes(), move |root| {
            root.p(paddings.left).border_1()
        })
        .await;
    let _frame = Seam::new(&TEST_FRAME, Some(frame));
    const DRAWN: [&str; 11] = [
        "repository-tab-strip",
        "main-menu",
        "repository-tabs",
        "repository-tab-0",
        "repository-workspaces",
        "repository-header",
        "page-back",
        "repository-heading",
        "settings",
        "git-actions",
        "status-bar",
    ];
    let drawn = |cx: &mut VisualTestContext| DRAWN.map(|selector| cx.debug_bounds(selector));
    let snapped = |cx: &mut VisualTestContext, base: f32| {
        cx.update(|window, _| window.pixel_snap(appearance::ui_size(base)))
    };
    let path = app.read_with(cx, |app, _| app.path.clone().expect("the repository"));
    // A second tab beside the first, which stays active, so the tabs need
    // the room that puts a breakpoint of each text size inside the bodies
    // walked whether or not Menu stands in the strip.
    let other = tempfile::tempdir().unwrap();
    let second = fixture_repository(other.path().join("second"));
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_repository_tab(second.path().to_owned(), window, cx)
        })
    });
    settle(&app, cx).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(0, window, cx)));
    settle(&app, cx).await;
    draw(cx);
    let paths = [path.clone(), second.path().to_owned()];
    let name = |name: &'static str, app: &Entity<GitTurtle>, cx: &mut VisualTestContext| {
        let paths = paths.clone();
        app.update(cx, |app, cx| {
            for path in paths {
                app.project_names.insert(path, name.into());
            }
            cx.notify();
        });
    };
    for scale in [1., 1.25, 1.5, 2.] {
        // The frame's insets are whole device pixels on either axis.
        let body = laid_out_size(size(px(1000.), px(980.)), scale, frame.0, frame.1);
        let insets = size(px(1000.) - body.width, px(980.) - body.height);
        // A body `width` × `height` device pixels, drawn once and then
        // settled: the chrome stands in the first frame where it settles.
        let step = move |width: u32, height: u32, cx: &mut VisualTestContext| {
            let body = size(px(width as f32 / scale), px(height as f32 / scale));
            cx.simulate_resize(size(body.width + insets.width, body.height + insets.height));
            cx.update(|window, _| window.set_scale_factor(scale));
            crate::width_walk::frame(cx);
            let first = drawn(cx);
            draw(cx);
            let at = format!("a body {width} × {height} device pixels at {scale}x");
            assert_eq!(first, drawn(cx), "{at}: the first frame draws the chrome");
            let laid_out = cx.update(|window, _| body_size(window));
            assert!(
                (laid_out.width - body.width).abs() < px(0.001)
                    && (laid_out.height - body.height).abs() < px(0.001),
                "{at}: the body {laid_out:?}"
            );
            at
        };
        // 1,000 × 980 and 490 px tall bodies, and the widths walked, from
        // 461 px (with room for the steps below a breakpoint) to 1,480.
        let device = |logical: f32| (logical * scale).round() as u32;
        let (wide, tall, short) = (device(1000.), device(980.), device(490.));
        let (narrowest, widest) = (device(461.) + 2, device(1480.));

        // The tab strip, its tab named as the strip's tests name it: each
        // form of its labels fits from the body width at which its list
        // holds the whole tab.
        name("a much longer repository name", &app, cx);
        for text in [13, 18] {
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            step(wide, tall, cx);
            let fits: Vec<u32> = cx.update(|window, cx| {
                let app = app.read(cx);
                let (body, whole) = (body_size(window).width, app.tabs_whole_width(window));
                let actions = app.tab_strip_labelled_actions(window);
                TabStripLabels::ORDER
                    .iter()
                    .map(|labels| body + whole - app.tab_list_room(*labels, actions, window, cx))
                    .map(|fits| (f32::from(fits) * scale).ceil() as u32)
                    .collect()
            });
            let breakpoints: BTreeSet<u32> = fits
                .iter()
                .copied()
                .filter(|device| (narrowest..widest).contains(device))
                .collect();
            let mut seen = BTreeSet::new();
            let mut walked = std::collections::BTreeMap::new();
            for breakpoint in breakpoints {
                for device in breakpoint - 2..=breakpoint + 1 {
                    let at = format!("{} at {text} pt", step(device, tall, cx));
                    let icon = snapped(cx, 28.);
                    let (labels, room, whole, (menu, workspaces), tab, ring) =
                        cx.update(|window, cx| {
                            let app = app.read(cx);
                            let labels = app.tab_strip_labels(window, cx);
                            (
                                labels,
                                app.tab_list_room(
                                    labels,
                                    app.tab_strip_labelled_actions(window),
                                    window,
                                    cx,
                                ),
                                app.tabs_whole_width(window),
                                app.tab_strip_labelled_actions(window),
                                app.tab_whole_widths(window)[0],
                                // The list's padding for a focused tab's ring,
                                // rounded up to a device pixel: 5 for 3 px at 1.5.
                                repository_tabs::tab_list_ring_room(window, cx),
                            )
                        });
                    seen.insert(labels);
                    walked.insert(device, labels);
                    let width = |cx: &mut VisualTestContext, selector: &'static str| {
                        cx.debug_bounds(selector).map(|bounds| bounds.size.width)
                    };
                    for (selector, labelled, wide) in [
                        ("main-menu", labels.menu, menu),
                        ("repository-workspaces", labels.workspaces, workspaces),
                    ] {
                        // Menu stands in the strip on Linux only.
                        let Some(drawn) = width(cx, selector) else {
                            continue;
                        };
                        let predicted = if labelled { wide } else { icon };
                        assert!(
                            (drawn - predicted).abs() < px(0.01),
                            "{at}: {selector} is {drawn:?}, predicted {predicted:?} wide"
                        );
                        assert!(
                            labelled || room - whole < wide - icon,
                            "{at}: {selector} is its icon beside {:?} of empty list",
                            room - whole
                        );
                    }
                    let list = width(cx, "repository-tabs").expect("the tab list") - ring * 2.;
                    assert!(
                        (list - room).abs() < px(0.01),
                        "{at}: the tab list takes {list:?}, predicted {room:?}"
                    );
                    let drawn = width(cx, "repository-tab-0").expect("the tab");
                    assert!(
                        !labels.any() || (drawn - tab).abs() < px(0.01),
                        "{at}: the tab is {drawn:?} beside a label, {tab:?} whole"
                    );
                }
            }
            assert!(
                seen.len() > 1,
                "{text} pt at {scale}x crosses a breakpoint: its forms fit from {fits:?} \
                 device pixels, the bodies walked span {narrowest}..{widest}, and it drew \
                 {seen:?}"
            );
            // From the narrowest body walked to the widest, each label
            // changes once at most: none comes back after giving way.
            let changes = |of: fn(&TabStripLabels) -> bool| {
                let shown: Vec<bool> = walked.values().map(of).collect();
                shown.windows(2).filter(|pair| pair[0] != pair[1]).count()
            };
            let (menu, workspaces) = (changes(|l| l.menu), changes(|l| l.workspaces));
            assert!(
                menu <= 1 && workspaces <= 1,
                "{text} pt at {scale}x: Menu's label changes {menu} times and Workspaces' {workspaces} \
                 from the narrowest body to the widest: {walked:?}"
            );
        }

        // The compact header at 18 pt in a 490 px tall window, its name too
        // long for any row: the turtle shows from the body width at which
        // the name keeps its 100 px beside it.
        name(
            "a repository name longer than any compact row has room for",
            &app,
            cx,
        );
        cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
        step(wide, short, cx);
        let breakpoint = cx.update(|window, cx| {
            let Chrome::Compact { app_icon, name } = app.read(cx).chrome(window, cx) else {
                panic!("the compact chrome at 18 pt in a 490 px tall window at {scale}x");
            };
            let control = window.pixel_snap(appearance::ui_size(28.));
            let gap = window.pixel_snap(window.rem_size() * 0.5);
            let room = if app_icon { name + control + gap } else { name };
            let least = window.pixel_snap(appearance::ui_size(100.)) + control + gap;
            (f32::from(body_size(window).width + least - room) * scale).ceil() as u32
        });
        let mut seen = BTreeSet::new();
        for device in breakpoint - 2..=breakpoint + 1 {
            let at = format!("{} at 18 pt", step(device, short, cx));
            let chrome = cx.update(|window, cx| app.read(cx).chrome(window, cx));
            let Chrome::Compact { app_icon, name } = chrome else {
                panic!("{at}: the compact chrome");
            };
            seen.insert(app_icon);
            let bounds = |cx: &mut VisualTestContext, selector: &'static str| {
                cx.debug_bounds(selector)
                    .unwrap_or_else(|| panic!("{at}: {selector}"))
            };
            let [header, back, heading, settings] = [
                "repository-header",
                "page-back",
                "repository-heading",
                "settings",
            ]
            .map(|selector| bounds(cx, selector));
            assert!(
                (settings.top() - back.top()).abs() < px(0.01)
                    && settings.right() <= header.right() + px(0.01),
                "{at}: one row, Settings {settings:?} beside Back {back:?} in {header:?}"
            );
            assert!(
                (heading.size.width - name).abs() < px(0.01),
                "{at}: the name takes {:?} of its {name:?}",
                heading.size.width
            );
            assert_eq!(
                heading.left() - back.right() > snapped(cx, 28.),
                app_icon,
                "{at}: the turtle between Back {back:?} and the name {heading:?}"
            );
        }
        assert_eq!(
            seen.len(),
            2,
            "at {scale}x the turtle comes and goes at its breakpoint"
        );

        // The chrome's form at 13 pt in a 1,000 px wide body: full from the
        // body height at which the full forms leave History its minimum.
        cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
        step(wide, tall, cx);
        let (breakpoint, [tabs, header, actions, status, need]) = cx.update(|window, cx| {
            let app = app.read(cx);
            let widths = app.chrome_widths(window);
            let (header, actions) = app.full_chrome_heights(&widths, window, cx);
            let tabs = window.pixel_snap(repository_tabs::tab_strip_height(window, cx));
            let status = window.pixel_snap(appearance::ui_size(26.));
            let need = app
                .history_minimum(window)
                .max(app.compare_minimum(window, cx));
            let least = tabs + header + actions + status + need;
            (
                (f32::from(least) * scale).ceil() as u32,
                [tabs, header, actions, status, need],
            )
        });
        let mut seen = BTreeSet::new();
        for device in breakpoint - 2..=breakpoint + 1 {
            let at = format!("{} at 13 pt", step(wide, device, cx));
            let compact = cx.update(|window, cx| app.read(cx).chrome(window, cx).is_compact());
            seen.insert(compact);
            let left = px(device as f32 / scale) - tabs - header - actions - status;
            if compact {
                assert!(
                    left < need,
                    "{at}: compact where the full forms leave {left:?}"
                );
                continue;
            }
            for (selector, predicted) in [
                ("repository-tab-strip", tabs),
                ("repository-header", header),
                ("git-actions", actions),
                ("status-bar", status),
            ] {
                let drawn = cx
                    .debug_bounds(selector)
                    .unwrap_or_else(|| panic!("{at}: {selector}"))
                    .size
                    .height;
                assert!(
                    (drawn - predicted).abs() < px(0.01),
                    "{at}: {selector} is {drawn:?} tall, predicted {predicted:?}"
                );
            }
            assert!(
                left >= need - px(0.01),
                "{at}: History keeps {left:?} of {need:?}"
            );
        }
        assert_eq!(
            seen.len(),
            2,
            "at {scale}x the chrome changes form at its breakpoint"
        );
    }
}

/// The breakpoints decided from a width read the body as it is laid out
/// ([`body_size`]), and the status bar's top edge, which dialogs and
/// menus keep above, is where the bar is drawn. In the client-decorated
/// frame at scale factor 1.5 ([`TEST_FRAME`]), whose insets take 41⅓ px
/// of the window's width and 31 device pixels at its foot, a body a
/// device pixel narrower than the header's `COMPACT_HEADER_WIDTH`, or
/// than the project hub's 900 or 640 px, takes the narrower form and one
/// at the breakpoint the wider, though both windows are wider than it.
/// Decided from the window, the header kept its labels, and the hub its
/// columns side by side and its wider inset, in a body up to the insets
/// narrower, and the bar's top, taken from the frame's unrounded insets,
/// was a third of a pixel above the bar.
#[gpui::test]
async fn breakpoints_read_the_body_inside_the_frame(cx: &mut TestAppContext) {
    let paddings = Edges::all(px(20.));
    let frame = (
        Decorations::Client {
            tiling: Tiling::default(),
        },
        paddings,
    );
    let (_fixture, app, cx) =
        styled_history_window(cx, history_script(2, 3).as_bytes(), move |root| {
            root.p(paddings.left).border_1()
        })
        .await;
    let _frame = Seam::new(&TEST_FRAME, Some(frame));
    let scale = 1.5;
    let insets =
        px(1000.) - laid_out_size(size(px(1000.), px(980.)), scale, frame.0, frame.1).width;
    // The window whose body is laid out `device` device pixels wide: the
    // frame's insets are whole device pixels.
    let step = move |device: u32, cx: &mut VisualTestContext| {
        let body = px(device as f32 / scale);
        cx.simulate_resize(size(body + insets, px(980.)));
        cx.update(|window, _| window.set_scale_factor(scale));
        draw(cx);
        assert_eq!(
            cx.update(|window, _| body_size(window).width),
            body,
            "the body at {device} device pixels"
        );
        let at = format!(
            "a body {device} device pixels wide in a {:?} window",
            body + insets
        );
        (body, at)
    };
    let status_bar = |cx: &mut VisualTestContext, at: &str| {
        let bar = cx.debug_bounds("status-bar").expect("the status bar");
        assert_eq!(
            cx.update(|window, _| crate::theme_editor::status_bar_top(window)),
            bar.top(),
            "{at}: the status bar's top edge"
        );
    };
    // The bodies a device pixel under `breakpoint` and at it.
    let across = |breakpoint: Pixels| {
        let device = (f32::from(breakpoint) * scale).ceil() as u32;
        [device - 1, device]
    };
    let header = appearance::ui_size(COMPACT_HEADER_WIDTH);
    for device in across(header) {
        let (body, at) = step(device, cx);
        assert!(body + insets >= header, "{at}: wider than the breakpoint");
        let narrow = body < header;
        assert_eq!(
            predicted_chrome(&app, cx).1,
            Chrome::Full { narrow },
            "{at}"
        );
        let profile = cx.debug_bounds("profile-button").expect("the profile");
        assert_eq!(
            profile.size.width == appearance::ui_size(28.),
            narrow,
            "{at}: the profile {profile:?}"
        );
        status_bar(cx, &at);
    }
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_projects(window, cx)));
    settle(&app, cx).await;
    for device in across(px(900.)) {
        let (body, at) = step(device, cx);
        assert!(body + insets >= px(900.), "{at}: wider than the breakpoint");
        let action = cx
            .debug_bounds("project-hub-action")
            .expect("the hub's actions");
        let recent = cx
            .debug_bounds("project-hub-recent")
            .expect("the hub's projects");
        assert_eq!(
            action.bottom() <= recent.top(),
            body < px(900.),
            "{at}: the hub's actions {action:?} above its projects {recent:?}"
        );
        status_bar(cx, &at);
    }
    for device in across(px(640.)) {
        let (body, at) = step(device, cx);
        assert!(body + insets >= px(640.), "{at}: wider than the breakpoint");
        let edge = cx
            .debug_bounds("status-bar")
            .expect("the status bar")
            .left();
        let action = cx
            .debug_bounds("project-hub-action")
            .expect("the hub's actions");
        let rem = cx.update(|window, _| window.rem_size());
        let inset = if body < px(640.) { rem } else { rem * 1.5 };
        assert!(
            (action.left() - edge - inset).abs() < px(0.5),
            "{at}: the hub's inset {:?}, not {inset:?}",
            action.left() - edge
        );
    }
}

/// The project pane's group is fitted to the width its body is drawn at,
/// in the frame it is drawn ([`crate::in_frame`]), not to the window's
/// content, which a test window draws the body exactly as wide as. With
/// the body inset 100 px ([`BODY_INSET`]), the pane dragged to 240 px in
/// a 1,200 px window keeps 240 px of the body's 1,100, and narrowed to
/// 1,000 px every frame draws it at its share of the 900 px body,
/// 196.5 px. Fitted to the window's content as the frame is built, the
/// group was laid out for 1,200 px in a body 1,100 px wide, and the pane
/// dragged to 240 px was drawn 286 px wide.
#[gpui::test]
async fn the_project_pane_is_fitted_to_the_body_it_is_drawn_in(cx: &mut TestAppContext) {
    use crate::in_frame::probe;
    let (_fixture, app, cx) = history_window(cx).await;
    let _inset = Seam::new(&BODY_INSET, 100.);
    cx.simulate_resize(size(px(1200.), px(980.)));
    app.update(cx, |app, cx| {
        app.settings.project_pane = true;
        cx.notify();
    });
    draw(cx);
    let panels = app.read_with(cx, |app, _| app.project_panels.clone());
    cx.update(|window, cx| {
        panels.update(cx, |panels, cx| {
            panels.resize_panel(0, px(240.), window, cx)
        })
    });
    probe::watch();
    let widths = |frame: &probe::Frame| {
        let pane = frame.part("project-pane-panel").expect("the pane");
        (frame.bounds.size.width, pane.size.width)
    };
    let at = "dragged in a 1,100 px body";
    let settled = frames_match_their_settled_frame(cx, at, "workspace-columns", None, draw);
    assert_eq!(widths(&settled), (px(1100.), px(240.)), "{at}");
    let at = "resized to 1000 × 980";
    let settled = frames_match_their_settled_frame(cx, at, "workspace-columns", None, |cx| {
        cx.simulate_resize(size(px(1000.), px(980.)));
        draw(cx);
    });
    let share = cx.update(|window, _| window.pixel_snap(px(900.) * (px(240.) / px(1100.))));
    assert_eq!(share, px(196.5));
    assert_eq!(
        widths(&settled),
        (px(900.), share),
        "{at}: the pane's share"
    );
    probe::stop();
}

/// The page's regions and controls, and a paused merge's banner's
/// actions, that a frame lays out, by debug selector, with their bounds.
/// History's table runs sideways inside its viewport by design, so the
/// list is read by the edge drawn over what the viewport shows.
fn page_parts(cx: &mut VisualTestContext) -> Vec<(&'static str, Bounds<Pixels>)> {
    [
        "git-actions",
        "branch-sync-state",
        "git-operation-state",
        "continue-operation",
        "abort-operation",
        "stop-operation",
        "repository-rail",
        "history-sidebar",
        "history-scope-toolbar",
        "history-search-controls",
        "history-list-edge",
        "files-pane",
        "changed-files-header",
        "commit-message-viewport",
        "commit-inspector-files",
    ]
    .into_iter()
    .filter_map(|part| cx.debug_bounds(part).map(|bounds| (part, bounds)))
    .collect()
}

/// Nothing is laid out past the window's edge. In a 461 × 490 half tile
/// the window cannot give the project pane its least 180 px and the page
/// its 520 px floor side by side, so the pane is held back: the setting
/// stays on, the page takes the body's whole width, as with the pane
/// closed, and every control of the page and of a paused merge's banner
/// lies inside the window. Laid out at its floor beside the pane, the
/// page ran 239 px past the window's right edge, the banner's actions
/// with it. Widened to 1480 × 973, the window draws the pane again with
/// the page beside it.
#[gpui::test]
async fn the_project_pane_is_held_back_where_the_page_cannot_fit_beside_it(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, cx) = history_window(cx).await;
    pause_a_merge(&app, cx).await;
    app.update(cx, |app, cx| {
        app.settings.project_pane = true;
        cx.notify();
    });
    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
    let parts = page_parts(cx);
    for part in ["git-actions", "continue-operation", "stop-operation"] {
        assert!(
            parts.iter().any(|(drawn, _)| *drawn == part),
            "461 × 490: {part} is drawn"
        );
    }
    for (part, bounds) in &parts {
        assert!(
            bounds.right() <= px(461.),
            "461 × 490: {part} lies inside the window, at {bounds:?}"
        );
    }
    assert!(
        cx.debug_bounds("project-pane").is_none(),
        "461 × 490: the pane is held back"
    );
    assert!(
        app.read_with(cx, |app, _| app.settings.project_pane),
        "461 × 490: the setting stays on"
    );
    let actions = cx.debug_bounds("git-actions").expect("the page's actions");
    assert_eq!(
        (actions.left(), actions.size.width),
        (px(0.), px(461.)),
        "461 × 490: the page takes the body's whole width"
    );
    cx.simulate_resize(size(px(1480.), px(973.)));
    draw(cx);
    let pane = cx
        .debug_bounds("project-pane")
        .expect("1480 × 973: the pane is drawn");
    let actions = cx.debug_bounds("git-actions").expect("the page's actions");
    assert_eq!(
        (actions.left(), actions.right()),
        (pane.right(), px(1480.)),
        "1480 × 973: the page beside the pane"
    );
    for (part, bounds) in page_parts(cx) {
        assert!(
            bounds.right() <= px(1480.),
            "1480 × 973: {part} lies inside the window, at {bounds:?}"
        );
    }
}

/// Beside the pane the page keeps its 520 px floor: the pane is drawn no
/// wider than the floor leaves it. Dragged to 360 px in a 1,000 px window
/// and narrowed to 750 px, the pane kept its share of the body, 270 px,
/// and pushed the 520 px page 40 px past the window's edge; every frame
/// draws it 230 px wide beside the page, read so before layout, and
/// widened again it takes its share back.
#[gpui::test]
async fn the_project_pane_yields_to_the_page_s_floor(cx: &mut TestAppContext) {
    use crate::in_frame::probe;
    let (_fixture, app, cx) = history_window(cx).await;
    cx.simulate_resize(size(px(1000.), px(980.)));
    app.update(cx, |app, cx| {
        app.settings.project_pane = true;
        cx.notify();
    });
    draw(cx);
    let panels = app.read_with(cx, |app, _| app.project_panels.clone());
    cx.update(|window, cx| {
        panels.update(cx, |panels, cx| {
            panels.resize_panel(0, px(360.), window, cx)
        })
    });
    draw(cx);
    probe::watch();
    let at = "dragged to 360 px and narrowed to 750 px";
    let settled = frames_match_their_settled_frame(cx, at, "workspace-columns", None, |cx| {
        cx.simulate_resize(size(px(750.), px(980.)));
        draw(cx);
    });
    let pane = settled.part("project-pane-panel").expect("the pane");
    let page = settled.part("page-panel").expect("the page");
    assert_eq!(
        (pane.size.width, page.size.width, page.right()),
        (px(230.), px(520.), px(750.)),
        "{at}: the pane leaves the page its floor inside the window"
    );
    let read = cx.update(|window, cx| {
        let app = app.read(cx);
        (
            app.drawn_project_pane_width(px(750.), window, cx),
            app.repository_width(window, cx),
        )
    });
    assert_eq!(read, (px(230.), px(520.)), "{at}: read as drawn");
    let at = "widened to 1,000 px";
    let settled = frames_match_their_settled_frame(cx, at, "workspace-columns", None, |cx| {
        cx.simulate_resize(size(px(1000.), px(980.)));
        draw(cx);
    });
    assert_eq!(
        settled
            .part("project-pane-panel")
            .expect("the pane")
            .size
            .width,
        px(360.),
        "{at}: the pane takes its share back"
    );
    probe::stop();
}

/// Whether the pane is held back is decided from the window's size
/// before layout, so the first frame at a width on either side of the
/// threshold, the pane's least 180 px beside the page's 520 px floor,
/// lays out the form it settles in: at 699 px the page alone across the
/// body, at 700 px the pane at 180 px beside the page at 520 px, and no
/// frame drawn after the resize draws the other form. At scale factor
/// 1.25 a 699 px window's body is laid out 874 device pixels, 699.2 px,
/// wide, and a 699.7 px window's 875, 700 px, which has room for the
/// pane: the choice reads the body as the layout draws it, not the
/// window. Decided from the width the pane's group was last laid out at,
/// the first frame after each step drew the form of the width before.
#[gpui::test]
async fn the_held_back_project_pane_takes_its_form_in_the_first_frame(cx: &mut TestAppContext) {
    use crate::in_frame::probe;
    let (_fixture, app, cx) = history_window(cx).await;
    cx.simulate_resize(size(px(1480.), px(973.)));
    app.update(cx, |app, cx| {
        app.settings.project_pane = true;
        cx.notify();
    });
    draw(cx);
    probe::watch();
    // The scale factor the steps below draw at.
    let scale = std::cell::Cell::new(2.);
    // Every frame drawn after a resize to `width`, as the pane's width
    // where the frame draws it and the width of the page's columns. The
    // test window's resize restores its own scale factor, 2, and draws
    // there, so at another factor the frames read start once it is set.
    let frames = |width: f32, cx: &mut VisualTestContext| {
        probe::take();
        cx.simulate_resize(size(px(width), px(973.)));
        if scale.get() != 2. {
            cx.update(|window, _| window.set_scale_factor(scale.get()));
            probe::take();
        }
        draw(cx);
        probe::take()
            .into_iter()
            .filter_map(|frame| match frame.region {
                "workspace-columns" => {
                    let pane = frame.part("project-pane-panel").expect("the pane");
                    Some(("pane", pane.size.width))
                }
                "repository-columns" => Some(("page", frame.bounds.size.width)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    for (factor, steps) in [
        (
            2.,
            [(700., true), (699., false), (700., true), (699., false)],
        ),
        (
            1.25,
            [(700., true), (699., false), (699.7, true), (699., false)],
        ),
    ] {
        scale.set(factor);
        for (width, pane) in steps {
            let drawn = frames(width, cx);
            let at = format!("{width} px at scale factor {factor}");
            let body = cx.update(|window, _| body_size(window).width);
            let expected: &[(&str, Pixels)] = if pane {
                &[("pane", px(180.)), ("page", px(520.))]
            } else {
                &[("page", body)]
            };
            assert_eq!(body >= px(700.), pane, "{at}: the body is {body:?}");
            assert!(!drawn.is_empty(), "{at}: the page is drawn");
            for (index, form) in drawn.iter().enumerate() {
                assert!(
                    expected.contains(form),
                    "{at}: frame {index} of {drawn:?} lays out {expected:?}"
                );
            }
            assert_eq!(
                drawn.iter().any(|(part, _)| *part == "pane"),
                pane,
                "{at}: {drawn:?}"
            );
        }
    }
    probe::stop();
}

/// Accent outlines the last frame painted with `focus` focused that a
/// blurred frame does not paint: its ring, which the next frame draws
/// with `focus` focused again.
fn ring_of(
    cx: &mut VisualTestContext,
    focus: &FocusHandle,
) -> Vec<crate::focus_ring::PaintedOutline> {
    let accent: Hsla = cx.read(|cx| rgb(palette(cx).accent).into());
    let outlines = |cx: &mut VisualTestContext| {
        crate::focus_ring::painted_outlines_where(cx, move |color| {
            color.a > 0.
                && Hsla {
                    a: accent.a,
                    ..color
                } == accent
        })
    };
    let focused = outlines(cx);
    cx.update(|window, cx| window.blur(cx));
    draw(cx);
    let blurred = outlines(cx);
    cx.update(|window, cx| window.focus(focus, cx));
    draw(cx);
    focused
        .into_iter()
        .filter(|outline| {
            outline.drawn
                && !blurred
                    .iter()
                    .any(|other| other.bounds == outline.bounds && other.color == outline.color)
        })
        .collect()
}

/// Focus in the project pane as the window narrows past it moves to the
/// page's first stop, its ring whole, rather than staying on the list a
/// held-back pane no longer draws, where no key reached the page. The
/// stop lies in the page's actions, and the stop before it lies in the
/// header above the page. Closing the pane with focus in it moves focus
/// the same way.
#[gpui::test]
async fn focus_in_the_project_pane_moves_to_the_page_as_the_pane_leaves(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window(cx).await;
    crate::focus_ring::sweep::prepare(&app, cx);
    let (tree, root) = app.read_with(cx, |app, _| {
        (app.project_pane.focus.clone(), app.app_focus.clone())
    });
    for (step, close) in [("narrowed to 461 × 490", false), ("closed", true)] {
        cx.simulate_resize(size(px(1480.), px(973.)));
        app.update(cx, |app, cx| {
            app.settings.project_pane = true;
            cx.notify();
        });
        draw(cx);
        cx.update(|window, cx| window.focus(&tree, cx));
        draw(cx);
        assert!(cx.update(|window, _| tree.is_focused(window)), "{step}");
        if close {
            cx.update(|window, cx| app.update(cx, |app, cx| app.toggle_project_pane(window, cx)));
        } else {
            cx.simulate_resize(size(px(461.), px(490.)));
        }
        draw(cx);
        assert!(
            cx.debug_bounds("project-pane").is_none(),
            "{step}: the pane is gone"
        );
        let focused = cx
            .update(|window, cx| window.focused(cx))
            .unwrap_or_else(|| panic!("{step}: focus stays in the window"));
        assert!(
            cx.update(|window, _| focused != root && root.contains(&focused, window)),
            "{step}: focus is on a control the frame draws"
        );
        let ring = ring_of(cx, &focused);
        let actions = cx.debug_bounds("git-actions").expect("the page's actions");
        assert!(
            !ring.is_empty(),
            "{step}: the page's first stop draws its ring"
        );
        for outline in &ring {
            assert!(outline.whole, "{step}: its ring is whole, {outline:?}");
            assert!(
                actions.contains(&outline.bounds.center()),
                "{step}: the stop lies in the page's actions, {outline:?} in {actions:?}"
            );
        }
        cx.update(|window, cx| window.focus_prev(cx));
        draw(cx);
        let before = cx
            .update(|window, cx| window.focused(cx))
            .expect("the stop before");
        let header = cx.debug_bounds("repository-header").expect("the header");
        let ring = ring_of(cx, &before);
        assert!(
            ring.iter()
                .any(|outline| header.contains(&outline.bounds.center())),
            "{step}: the stop before the page's first lies in the header, {ring:?}"
        );
    }
}

/// Focuses the window's first control, then moves focus along the Tab
/// order until the Button at `selector` draws its ring.
fn tab_onto(cx: &mut VisualTestContext, selector: &'static str) -> FocusHandle {
    cx.update(|window, cx| {
        window.blur(cx);
        window.focus_next(cx);
    });
    draw(cx);
    for _ in 0..96 {
        let bounds = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is drawn"));
        if !appearance::painted_button(cx, bounds).1.is_empty() {
            return cx
                .update(|window, cx| window.focused(cx))
                .expect("the focused Button");
        }
        cx.update(|window, cx| window.focus_next(cx));
        draw(cx);
    }
    panic!("Tab never reaches {selector}");
}

/// The page keeps its controls whether the project pane is drawn beside
/// it or held back, each control's element ID the same in both forms
/// (`page_alone`): a focused page Button, Targets in the page's actions,
/// Continue in a paused merge's banner or Import… in Settings' Your
/// themes, keeps focus, drawn with its ring, as the window narrows from
/// 1480 × 973 to 461 × 490 and widens again, and as the pane is turned
/// off and on. Drawn alone, the page gave its controls other IDs and so
/// other focus handles: narrowed with
/// Continue focused, focus jumped to the page's first stop, and widened
/// or turned on with a control focused, focus stayed on a handle no
/// frame drew, where no key reached the page. Focus in the pane's tree
/// at 1480 px moves to the page's first stop as the window narrows and
/// stays there, drawn, as it widens, on Repository and on Settings.
#[gpui::test]
async fn the_page_keeps_focus_as_the_project_pane_comes_and_goes(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window(cx).await;
    pause_a_merge(&app, cx).await;
    crate::focus_ring::sweep::prepare(&app, cx);
    let (tree, root) = app.read_with(cx, |app, _| {
        (app.project_pane.focus.clone(), app.app_focus.clone())
    });
    let (wide, narrow) = (size(px(1480.), px(973.)), size(px(461.), px(490.)));
    cx.simulate_resize(wide);
    app.update(cx, |app, cx| {
        app.settings.project_pane = true;
        cx.notify();
    });
    draw(cx);
    // The element ID path the page is drawn under: beside the pane, held
    // back and with the pane turned off, the same.
    let path = |cx: &mut VisualTestContext| {
        PAGE_PATH.take();
        draw(cx);
        PAGE_PATH.take().expect("the page's element path")
    };
    let beside = path(cx);
    assert!(cx.debug_bounds("project-pane").is_some());
    cx.simulate_resize(narrow);
    assert_eq!(
        path(cx),
        beside,
        "held back, the page keeps its element path"
    );
    cx.simulate_resize(wide);
    cx.update(|window, cx| app.update(cx, |app, cx| app.toggle_project_pane(window, cx)));
    assert_eq!(
        path(cx),
        beside,
        "turned off, the page keeps its element path"
    );
    cx.update(|window, cx| app.update(cx, |app, cx| app.toggle_project_pane(window, cx)));
    assert_eq!(path(cx), beside);
    // Focus stays on `focus`, a control the frame draws with its ring.
    let keeps = |cx: &mut VisualTestContext, focus: &FocusHandle, at: &str| {
        let focused = cx.update(|window, cx| window.focused(cx));
        assert!(focused.as_ref() == Some(focus), "{at}: focus stays put");
        assert!(
            cx.update(|window, _| root.contains(focus, window)),
            "{at}: on a control the frame draws"
        );
        assert!(!ring_of(cx, focus).is_empty(), "{at}: with its ring");
    };
    // The Button at `control`, focused, keeps its focus and its ring as
    // the window crosses the threshold and the pane is turned off and on.
    let crosses = |cx: &mut VisualTestContext, control: &'static str, focus: FocusHandle| {
        for (step, resize) in [
            ("narrowed to 461 × 490", Some(narrow)),
            ("widened to 1480 × 973", Some(wide)),
            ("with the pane turned off", None),
            ("with the pane turned on", None),
        ] {
            match resize {
                Some(window) => cx.simulate_resize(window),
                None => cx.update(|window, cx| {
                    app.update(cx, |app, cx| app.toggle_project_pane(window, cx))
                }),
            }
            draw(cx);
            let at = format!("{control} {step}");
            keeps(cx, &focus, &at);
            let bounds = crate::settings::shown(cx, control).expect("the control");
            assert!(
                !appearance::painted_button(cx, bounds).1.is_empty(),
                "{at}: its ring is drawn around it"
            );
        }
        assert!(cx.debug_bounds("project-pane").is_some(), "{control}");
    };
    for control in ["git-actions-toggle", "continue-operation"] {
        let focus = tab_onto(cx, control);
        crosses(cx, control, focus);
    }
    for page in ["Repository", "Settings"] {
        if page == "Settings" {
            cx.update(|window, cx| app.update(cx, |app, cx| app.show_settings(window, cx)));
            settle(&app, cx).await;
        }
        cx.simulate_resize(wide);
        draw(cx);
        cx.update(|window, cx| window.focus(&tree, cx));
        draw(cx);
        cx.simulate_resize(narrow);
        draw(cx);
        let first = cx
            .update(|window, cx| window.focused(cx))
            .unwrap_or_else(|| panic!("{page}: the page's first stop"));
        assert!(first != tree, "{page}: focus left the pane");
        keeps(cx, &first, &format!("{page} narrowed"));
        cx.simulate_resize(wide);
        draw(cx);
        assert!(cx.debug_bounds("project-pane").is_some(), "{page}");
        keeps(cx, &first, &format!("{page} widened"));
    }
    // On Settings, still shown: its Buttons have handles of their own,
    // and the page reveals one focused from the keyboard.
    let import = "custom-themes-import";
    let focus = cx.update(|_, cx| app.update(cx, |app, cx| app.page_focus(import, cx)));
    cx.simulate_keystrokes("f13");
    cx.update(|window, cx| window.focus(&focus, cx));
    draw(cx);
    crosses(cx, import, focus);
}

/// Toggle Project List in a window that holds the pane back turns the
/// setting on and says so in the status bar, announced politely, since
/// nothing else on screen changes, on Repository and on Settings, and
/// turning it off there says "Project list off" in the same polite node,
/// a fresh one. The note is fresh for as long as a write's outcome, and
/// goes once the window draws the pane or the toggle turns it off;
/// turning it on or off where the pane fits says nothing.
#[gpui::test]
async fn turning_on_a_held_back_project_pane_says_why_in_the_status_bar(cx: &mut TestAppContext) {
    use crate::native_accessibility::written;
    use crate::project_pane::{HELD_BACK_NOTE, HELD_BACK_OFF_NOTE};
    let (_fixture, app, cx) = history_window(cx).await;
    let toggle = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| app.update(cx, |app, cx| app.toggle_project_pane(window, cx)));
        draw(cx);
    };
    let line = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| app.update(cx, |app, cx| app.status_line_drawn(window, cx)))
    };
    let announced = || {
        written::announced_from("project-pane-held-back")
            .into_iter()
            .map(|(id, live)| (id, live.live))
            .collect::<Vec<_>>()
    };
    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
    for page in ["Repository", "Settings"] {
        toggle(cx);
        assert!(
            app.read_with(cx, |app, _| app.settings.project_pane),
            "{page}"
        );
        assert!(
            cx.debug_bounds("project-pane").is_none(),
            "{page}: held back"
        );
        assert_eq!(line(cx), HELD_BACK_NOTE, "{page}: the status bar says why");
        let heard = announced();
        assert_eq!(heard.len(), 1, "{page}: {heard:?}");
        assert_eq!(heard[0].1, gpui::accesskit::Live::Polite, "{page}");
        toggle(cx);
        assert!(
            !app.read_with(cx, |app, _| app.settings.project_pane),
            "{page}"
        );
        assert_eq!(
            line(cx),
            HELD_BACK_OFF_NOTE,
            "{page}: turned off, it says so"
        );
        let off = announced();
        assert_eq!(off.len(), 1, "{page}: {off:?}");
        assert_eq!(off[0].1, gpui::accesskit::Live::Polite, "{page}");
        assert_ne!(off[0].0, heard[0].0, "{page}: a fresh node");
        // Each turning on is announced again.
        toggle(cx);
        let again = announced();
        assert_eq!(again.len(), 1, "{page}: {again:?}");
        assert_ne!(again[0].0, heard[0].0, "{page}: a fresh node");
        // Fresh for as long as a write's outcome.
        cx.executor()
            .advance_clock(crate::copy_feedback::RESTORE_AFTER);
        draw(cx);
        assert_ne!(line(cx), HELD_BACK_NOTE, "{page}: it ends");
        toggle(cx);
        if page == "Repository" {
            cx.update(|window, cx| app.update(cx, |app, cx| app.show_settings(window, cx)));
            settle(&app, cx).await;
        }
    }
    // The window gives the pane room: it comes, and the note goes.
    toggle(cx);
    assert_eq!(line(cx), HELD_BACK_NOTE);
    cx.simulate_resize(size(px(1480.), px(973.)));
    draw(cx);
    assert!(
        cx.debug_bounds("project-pane").is_some(),
        "widened, the pane comes"
    );
    assert_ne!(line(cx), HELD_BACK_NOTE, "widened, the note goes");
    // Where the pane fits, turning it on says nothing.
    toggle(cx);
    toggle(cx);
    assert!(cx.debug_bounds("project-pane").is_some());
    assert_ne!(line(cx), HELD_BACK_NOTE, "turned on where it fits");
    assert!(announced().is_empty());
}

/// On the Projects hub, which never draws the project list, every route
/// that changes its setting shows the same note the held-back pane
/// shows, so a setting never changes with nothing visible: the key, the
/// View menu's action and the command palette. Wide enough to draw the
/// pane on any other page, the hub still does not.
#[gpui::test]
async fn toggling_the_project_list_on_the_hub_is_never_silent(cx: &mut TestAppContext) {
    use crate::command_palette::CommandId;
    use crate::native_accessibility::written;
    use crate::project_pane::{HELD_BACK_OFF_NOTE, HUB_ON_NOTE};
    let (_fixture, app, cx) = history_window(cx).await;
    cx.update(|_, cx| crate::shortcuts::bind_keys(cx));
    cx.simulate_resize(size(px(1480.), px(973.)));
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_projects(window, cx)));
    settle(&app, cx).await;
    draw(cx);
    assert_eq!(app.read_with(cx, |app, _| app.page), AppPage::Projects);
    let line = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| app.update(cx, |app, cx| app.status_line_drawn(window, cx)))
    };
    let heard = || {
        written::announced_from("project-pane-held-back")
            .into_iter()
            .map(|(id, announced)| (id, announced.live))
            .collect::<Vec<_>>()
    };
    let by_key = |cx: &mut VisualTestContext| {
        cx.simulate_keystrokes(if cfg!(target_os = "macos") {
            "cmd-shift-b"
        } else {
            "ctrl-shift-b"
        });
    };
    let by_menu = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| window.dispatch_action(Box::new(ToggleProjectPane), cx));
    };
    let by_palette = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.run_palette_command(CommandId::ProjectPane, window, cx)
            })
        });
    };
    type Route<'a> = (&'a str, &'a dyn Fn(&mut VisualTestContext));
    let routes: [Route; 3] = [
        ("key", &by_key),
        ("menu", &by_menu),
        ("palette", &by_palette),
    ];
    for (route, press) in routes {
        let was = app.read_with(cx, |app, _| app.settings.project_pane);
        press(cx);
        draw(cx);
        let on = app.read_with(cx, |app, _| app.settings.project_pane);
        assert_eq!(on, !was, "{route}: the setting changes");
        assert!(
            cx.debug_bounds("project-pane").is_none(),
            "{route}: no pane"
        );
        assert_eq!(
            line(cx),
            if on { HUB_ON_NOTE } else { HELD_BACK_OFF_NOTE },
            "{route}: the status bar says so"
        );
        let said = heard();
        assert_eq!(said.len(), 1, "{route}: {said:?}");
        assert_eq!(said[0].1, gpui::accesskit::Live::Polite, "{route}");
    }

    // Too narrow to draw the pane on a repository page, the note made on
    // the hub does not follow there.
    assert!(app.read_with(cx, |app, _| app.settings.project_pane));
    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
    assert_eq!(line(cx), HUB_ON_NOTE, "the hub's note is fresh");
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_history(window, cx)));
    settle(&app, cx).await;
    draw(cx);
    assert_eq!(app.read_with(cx, |app, _| app.page), AppPage::Repository);
    assert_ne!(line(cx), HUB_ON_NOTE, "it stays on the hub");
}

/// The held-back notes are whole in a 461 × 490 half tile at 13 and
/// 18 pt: the status line lays "Project list hidden: widen the window"
/// and "Project list off" out uncut ([`StatusLaidOut`]), where "Project
/// list hidden: the window is too narrow to show it beside the page" was
/// cut at 18 pt. Each is announced politely whatever holds the line: a
/// read's error and a write's fresh outcome keep the line, the note
/// heard beside them, and a running write's status holds the bar while
/// the note is heard. With a read's error the note went with the line
/// and the toggle said nothing; a note displaced a write's outcome.
#[gpui::test]
async fn the_held_back_notes_are_whole_and_heard_over_any_status(cx: &mut TestAppContext) {
    use crate::native_accessibility::written;
    use crate::project_pane::{HELD_BACK_NOTE, HELD_BACK_OFF_NOTE};
    let (_fixture, app, cx) = working_window(cx).await;
    let toggle = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| app.update(cx, |app, cx| app.toggle_project_pane(window, cx)));
        draw(cx);
    };
    let line = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| app.update(cx, |app, cx| app.status_line_drawn(window, cx)))
    };
    // What the polite node says, where one is drawn.
    let heard = || {
        let found = written::announced_from("project-pane-held-back");
        assert!(found.len() <= 1, "one polite node at most: {found:?}");
        found.first().map(|(id, announced)| {
            assert_eq!(announced.live, gpui::accesskit::Live::Polite);
            written::get(id)
                .and_then(|node| node.node.label().map(str::to_owned))
                .expect("its name")
        })
    };
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
    let mut in_bar = Vec::new();
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        app.update(cx, |app, cx| {
            app.status_outcome = None;
            app.operation_notice = None;
            cx.notify();
        });
        draw(cx);
        assert!(!app.read_with(cx, |app, _| app.settings.project_pane));
        for note in [HELD_BACK_NOTE, HELD_BACK_OFF_NOTE] {
            STATUS_CUT.take();
            toggle(cx);
            let at = format!("{text} pt, {note:?}");
            assert_eq!(line(cx), note, "{at}: the status line says it");
            assert_eq!(
                STATUS_CUT.take(),
                Some((note.into(), false)),
                "{at}: laid out whole"
            );
            assert_eq!(heard().as_deref(), Some(note), "{at}: heard");
        }
        // A read's error keeps the line, and the note is heard.
        let error = "fatal: the repository could not be read";
        app.update(cx, |app, cx| {
            app.error = Some(error.into());
            cx.notify();
        });
        draw(cx);
        toggle(cx);
        assert_eq!(
            line(cx),
            error,
            "{text} pt: the read's error keeps the line"
        );
        assert_eq!(
            heard().as_deref(),
            Some(HELD_BACK_NOTE),
            "{text} pt: beside it"
        );
        app.update(cx, |app, cx| {
            app.error = None;
            cx.notify();
        });
        toggle(cx);
        // A write's fresh outcome keeps the line, and the note is heard.
        let outcome = "Staged notes.txt";
        app.update(cx, |app, cx| {
            app.record_outcome(&repository, outcome.into(), cx)
        });
        draw(cx);
        toggle(cx);
        assert_eq!(line(cx), outcome, "{text} pt: the outcome keeps the line");
        assert_eq!(
            heard().as_deref(),
            Some(HELD_BACK_NOTE),
            "{text} pt: beside it"
        );
        toggle(cx);
        app.update(cx, |app, cx| {
            app.status_outcome = None;
            cx.notify();
        });
        draw(cx);
        // A running write's status holds the bar, and the note is heard.
        let held = hold_stage_all(&app, cx);
        cx.executor()
            .advance_clock(crate::workspace::BUSY_LOOK_DELAY);
        draw(cx);
        toggle(cx);
        let carried = cx.update(|window, cx| {
            let app = app.read(cx);
            app.bar_operation(app.frame_plan(window, cx)).is_some()
        });
        if carried {
            in_bar.push(text);
            let bar = cx.debug_bounds("status-line").expect("the status line");
            let progress = cx
                .debug_bounds("operation-progress")
                .expect("the write's label");
            assert!(
                bar.contains(&progress.center()),
                "{text} pt: the write holds the bar"
            );
        }
        assert_eq!(
            heard().as_deref(),
            Some(HELD_BACK_NOTE),
            "{text} pt: heard while a write runs"
        );
        drop(held);
        let write = app
            .update(cx, |app, _| app.operation_task.take())
            .expect("the write");
        write.await;
        settle(&app, cx).await;
        toggle(cx);
    }
    assert!(
        !in_bar.is_empty(),
        "a write's status holds the bar at some size"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A running write's status in the status line's place draws no
/// held-back note, so the note keeps no room in the bar: the hints and
/// Details… fit as they do without it, at 13 and 18 pt at widths where
/// the window holds the pane back. The line kept the note's width while
/// drawing the write, so the hints could vanish for up to 1.5 s.
#[gpui::test]
async fn a_held_back_note_keeps_no_room_in_a_bar_a_write_holds(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    let toggle = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| app.update(cx, |app, cx| app.toggle_project_pane(window, cx)));
        draw(cx);
    };
    let fit = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                let plan = app.frame_plan(window, cx);
                (
                    app.bar_operation(plan).is_some(),
                    app.fit_status_bar(plan, window, cx),
                )
            })
        })
    };
    let held = hold_stage_all(&app, cx);
    cx.executor()
        .advance_clock(crate::workspace::BUSY_LOOK_DELAY);
    draw(cx);
    let mut with_hints = 0;
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        for width in [461., 520., 600., 699.] {
            cx.simulate_resize(size(px(width), px(490.)));
            draw(cx);
            let (carried, without) = fit(cx);
            toggle(cx);
            let (_, noted) = fit(cx);
            if carried {
                assert_eq!(noted, without, "{text} pt at {width} px");
                with_hints += usize::from(without.hints.is_some());
            }
            toggle(cx);
            cx.executor()
                .advance_clock(crate::copy_feedback::RESTORE_AFTER);
            draw(cx);
        }
    }
    assert!(with_hints > 0, "the write's bar keeps hints at some size");
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    drop(held);
    let write = app
        .update(cx, |app, _| app.operation_task.take())
        .expect("the write");
    write.await;
    settle(&app, cx).await;
}

/// Settings' Show the project list switch says why no list is drawn
/// where the window holds the pane back: on in a 461 × 490 half tile,
/// its description reads "Hidden: widen the window to show the list
/// beside the page", announced politely as it is turned on there, while
/// the status line keeps the page's status; off, or on where the window
/// draws the pane, it reads its usual description, and at one width its
/// row keeps one height through every change, at 13 and 18 pt. It read
/// On with no list and said nothing.
#[gpui::test]
async fn the_project_list_switch_says_why_the_pane_is_held_back(cx: &mut TestAppContext) {
    use crate::native_accessibility::written;
    use crate::project_pane::{HELD_BACK_DESCRIPTION, HELD_BACK_NOTE};
    const USUAL: &str =
        "Keep a pane on the far left to jump between known projects and sort them into groups.";
    let (_fixture, app, cx) = history_window(cx).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_settings(window, cx)));
    settle(&app, cx).await;
    // The switch's click.
    let switch = |on: bool, cx: &mut VisualTestContext| {
        cx.update(|window, cx| app.update(cx, |app, cx| app.switch_project_pane(on, window, cx)));
        draw(cx);
    };
    // The switch's description as last built and its row's height.
    let read = |cx: &mut VisualTestContext| {
        let row = crate::settings::shown(cx, "settings-project-pane-row").expect("its row");
        let (_, description) =
            crate::settings::switch_built("settings-project-pane").expect("the switch");
        (description, row.size.height)
    };
    // What the polite node says, where one is drawn.
    let heard = || {
        written::announced_from("project-pane-held-back")
            .into_iter()
            .map(|(id, announced)| {
                assert_eq!(announced.live, gpui::accesskit::Live::Polite);
                written::get(&id)
                    .and_then(|node| node.node.label().map(str::to_owned))
                    .expect("its name")
            })
            .collect::<Vec<_>>()
    };
    let line = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| app.update(cx, |app, cx| app.status_line_drawn(window, cx)))
    };
    let (narrow, wide) = (size(px(461.), px(490.)), size(px(1480.), px(973.)));
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(narrow);
        draw(cx);
        let (off, height) = read(cx);
        assert_eq!(off, USUAL, "{text} pt: off");
        switch(true, cx);
        let at = format!("{text} pt, turned on in 461 × 490");
        assert!(cx.debug_bounds("project-pane").is_none(), "{at}: held back");
        assert_eq!(
            read(cx),
            (HELD_BACK_DESCRIPTION.into(), height),
            "{at}: it says why"
        );
        assert_eq!(heard(), [HELD_BACK_DESCRIPTION], "{at}: heard");
        assert_ne!(
            line(cx),
            HELD_BACK_NOTE,
            "{at}: the status line keeps the page's"
        );
        assert_ne!(line(cx), HELD_BACK_DESCRIPTION, "{at}");
        cx.simulate_resize(wide);
        draw(cx);
        assert!(
            cx.debug_bounds("project-pane").is_some(),
            "{text} pt: drawn"
        );
        assert_eq!(read(cx).0, USUAL, "{text} pt: on beside the pane");
        assert!(heard().is_empty(), "{text} pt: the pane came");
        cx.simulate_resize(narrow);
        draw(cx);
        assert_eq!(
            read(cx),
            (HELD_BACK_DESCRIPTION.into(), height),
            "{text} pt"
        );
        assert!(heard().is_empty(), "{text} pt: a resize says nothing");
        switch(false, cx);
        assert_eq!(read(cx), (USUAL.into(), height), "{text} pt: off again");
        assert!(
            heard().is_empty(),
            "{text} pt: turned off, the switch says so itself"
        );
        cx.simulate_resize(wide);
        draw(cx);
        switch(true, cx);
        assert!(heard().is_empty(), "{text} pt: turned on beside the page");
        switch(false, cx);
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}
