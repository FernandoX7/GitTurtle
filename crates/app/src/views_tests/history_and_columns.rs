use super::super::*;
use super::helpers::*;
use core::prelude::v1::test;

/// The collapsed row never shows a cut caption such as "Showing the
/// orig…". From the column its whole text needs beside the arrows and
/// Options, measured from the interface font, the caption shows whole
/// after Options; one pixel narrower it leaves the row and closes the
/// Options menu instead, announced by the same words. At 13 pt a 461 ×
/// 490 tile is narrower than that.
#[gpui::test]
async fn narrow_review_caption_shows_whole_or_leaves_the_row(cx: &mut TestAppContext) {
    use crate::text_review::collapsed_caption_width;
    const CAPTION: &str = "Showing the original Git diff";
    const IN_MENU: &str = "menu-item: Showing the original Git diff · Label";
    let (_fixture, app, cx) = history_window_from(cx, &history_script(2, 40)).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    // Whether the open Options menu ends with the caption.
    let menu_caption = |cx: &mut VisualTestContext| {
        let menu = cx
            .debug_bounds("text-review-menu")
            .expect("the Options menu");
        cx.simulate_click(menu.center(), Modifiers::default());
        draw(cx);
        let reset = cx
            .debug_bounds("menu-item: Reset review · MenuItem disabled")
            .expect("the menu opened");
        let caption = cx.debug_bounds(IN_MENU);
        if let Some(caption) = caption {
            assert!(caption.top() > reset.bottom(), "below the options");
        }
        cx.simulate_keystrokes("escape");
        draw(cx);
        assert!(
            cx.debug_bounds("menu-item: Reset review · MenuItem disabled")
                .is_none(),
            "the menu closed"
        );
        caption.is_some()
    };
    // The caption's column and text, and the row's gap.
    let measure = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            (
                collapsed_caption_width(CAPTION, window),
                line_widths(&[(CAPTION, appearance::ui_text(11.))], window),
                window.rem_size() * 0.25,
            )
        })
    };

    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
    assert!(cx.debug_bounds("text-review-menu").is_some(), "collapsed");
    assert!(
        cx.debug_bounds("text-review-caption").is_none(),
        "no cut caption at 461"
    );
    assert!(menu_caption(cx), "the caption closes the menu at 461");

    // The window widened until the row spans exactly the caption's column.
    let (needed, text, gap) = measure(cx);
    let mut width = px(461.);
    let mut row = cx.debug_bounds("text-review-options").unwrap();
    for _ in 0..8 {
        if (row.size.width - needed).abs() < px(0.01) {
            break;
        }
        width += needed - row.size.width;
        cx.simulate_resize(size(width, px(490.)));
        draw(cx);
        row = cx.debug_bounds("text-review-options").unwrap();
    }
    assert!(
        (row.size.width - needed).abs() < px(0.01),
        "row {row:?}, needed {needed:?}"
    );
    let menu = cx
        .debug_bounds("text-review-menu")
        .expect("still collapsed");
    let caption = cx
        .debug_bounds("text-review-caption")
        .expect("the caption at its column");
    // The column holds the caption's text and no more than the
    // rounding: the Options button's margin gives back its inset.
    let spare = caption.size.width - text;
    assert!(
        spare > px(-0.5) && spare < px(3.),
        "{spare:?} beside the whole caption: {caption:?} in {row:?}"
    );
    assert!(
        caption.left() >= menu.right()
            && caption.top() < menu.bottom()
            && caption.right() <= row.right(),
        "caption {caption:?} beside Options {menu:?} in {row:?}"
    );
    // The Options trigger's `mr_neg_2`, which its dropdown places, gives
    // back the caption's text inset once: the caption's text starts one
    // gap after the button, as it does after Reset review in the full
    // row, to the device pixel.
    assert!(
        (caption.left() - (menu.right() + gap)).abs() < px(0.5),
        "caption {caption:?} one gap after Options {menu:?}"
    );
    assert!(!menu_caption(cx), "the row shows the caption");

    cx.simulate_resize(size(width - px(1.), px(490.)));
    draw(cx);
    assert!(cx.debug_bounds("text-review-menu").is_some(), "collapsed");
    assert!(
        cx.debug_bounds("text-review-caption").is_none(),
        "a pixel short of its column"
    );
    assert!(menu_caption(cx), "the caption closes the menu");

    // At 18 pt, in either half tile, the caption shows whole or not at all.
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    for (width, height) in [(461., 490.), (493., 526.)] {
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        let (needed, text, _) = measure(cx);
        let row = cx.debug_bounds("text-review-options").unwrap();
        assert!(cx.debug_bounds("text-review-menu").is_some(), "collapsed");
        let caption = cx.debug_bounds("text-review-caption");
        assert_eq!(
            caption.is_some(),
            row.size.width >= needed,
            "at 18 pt and {width}: row {row:?}, needed {needed:?}"
        );
        if let Some(caption) = caption {
            assert!(caption.size.width - text > px(-0.5), "{caption:?}");
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// With navigation hidden only by a narrow window, the shortcut, the rail
/// button and the palette entry leave the saved choice alone instead of
/// flipping one that nothing would show until the window widens.
#[gpui::test]
async fn narrow_history_keeps_the_navigation_choice(cx: &mut TestAppContext) {
    use crate::command_palette::CommandId;

    let (_fixture, app, cx) = history_window(cx).await;
    cx.update(|window, cx| {
        crate::shortcuts::bind_keys(cx);
        let focus = app.read(cx).app_focus.clone();
        window.focus(&focus, cx);
    });
    let toggle = if cfg!(target_os = "macos") {
        "cmd-b"
    } else {
        "ctrl-b"
    };
    let state = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let app = app.read(cx);
            (
                app.sidebar,
                app.history_sidebar,
                app.menu_command_reason(CommandId::Sidebar, window, cx),
            )
        })
    };
    let click_rail = |cx: &mut VisualTestContext| {
        let button = cx
            .debug_bounds("rail-sidebar")
            .expect("History's rail offers navigation");
        cx.simulate_click(button.center(), Modifiers::default());
        draw(cx);
    };
    let press_toggle = |cx: &mut VisualTestContext| {
        cx.simulate_keystrokes(toggle);
        draw(cx);
    };
    let resize = |cx: &mut VisualTestContext, width: f32, height: f32| {
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
    };
    let rail = |cx: &mut VisualTestContext| app.read_with(cx, |app, _| app.rail_navigation.get());
    let narrow = Some("Widen the window to show branches and worktrees");

    // Wide, the shortcut hides the navigation and the rail offers it.
    assert_eq!(state(cx), (true, true, None));
    press_toggle(cx);
    assert_eq!(state(cx), (false, false, None));
    assert!(cx.debug_bounds("history-sidebar").is_none());
    let show = "Show branches and worktrees";
    assert_eq!(rail(cx), Some((show, show, false)));

    // Hidden by choice and then narrowed, nothing can show it: the rail
    // button, the shortcut and the palette entry keep the choice.
    resize(cx, 600., 718.);
    assert_eq!(state(cx), (false, false, narrow));
    assert_eq!(
        rail(cx),
        Some((
            "Show branches and worktrees. Unavailable: widen the window",
            "Widen the window to show branches and worktrees",
            true
        ))
    );
    click_rail(cx);
    press_toggle(cx);
    assert_eq!(state(cx), (false, false, narrow));

    // Widened, the rail button shows the navigation again.
    resize(cx, 1000., 680.);
    click_rail(cx);
    assert_eq!(state(cx), (true, true, None));
    assert!(cx.debug_bounds("history-sidebar").is_some());

    // Shown by choice and then narrowed, the shortcut keeps the choice,
    // so widening brings the navigation back.
    resize(cx, 600., 718.);
    press_toggle(cx);
    assert_eq!(state(cx), (true, true, narrow));
    assert!(cx.debug_bounds("history-sidebar").is_none());
    resize(cx, 1000., 680.);
    assert!(cx.debug_bounds("history-sidebar").is_some());
}

/// Hiding navigation with the shortcut and showing it again leaves
/// History's columns exactly where they were: the same window width gives
/// the same layout, at the test window's scale factor and at fractional
/// ones, from the navigation's default width and from a dragged,
/// fractional one.
#[gpui::test]
async fn history_columns_return_after_toggling_navigation(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window(cx).await;
    cx.update(|window, cx| {
        crate::shortcuts::bind_keys(cx);
        let focus = app.read(cx).app_focus.clone();
        window.focus(&focus, cx);
    });
    let toggle = if cfg!(target_os = "macos") {
        "cmd-b"
    } else {
        "ctrl-b"
    };
    // 1398 px at 1.25 is where a width kept within a pixel moved Subject's
    // right edge, and every column after it, by 0.8 px.
    for width in [1000., 1480., 1398.] {
        for scale in [2., 1., 1.25, 1.5] {
            cx.simulate_resize(size(px(width), px(800.)));
            cx.update(|window, _| window.set_scale_factor(scale));
            draw(cx);
            let before = history_columns(&app, cx);
            assert!(cx.debug_bounds("history-sidebar").is_some());
            assert!(!before.1.is_empty(), "History draws its column headers");
            cx.simulate_keystrokes(toggle);
            draw(cx);
            assert!(cx.debug_bounds("history-sidebar").is_none());
            cx.simulate_keystrokes(toggle);
            draw(cx);
            assert!(cx.debug_bounds("history-sidebar").is_some());
            assert_eq!(
                history_columns(&app, cx),
                before,
                "at {width} px and scale factor {scale}"
            );
        }
    }
}

/// History records a new width, and so lays its columns out again, only
/// when the width it measures changes: frames at an unchanged width,
/// including at a fractional scale factor, notify nothing.
#[gpui::test]
async fn history_lays_out_again_only_for_a_new_width(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window(cx).await;
    let taken = || HISTORY_WIDTHS.with(std::cell::Cell::get);
    let width = |cx: &mut VisualTestContext| app.read_with(cx, |app, _| app.history_width);
    for scale in [2., 1.25] {
        for window in [1398., 1213.] {
            let at = format!("at {window} px and scale factor {scale}");
            let before = taken();
            cx.simulate_resize(size(px(window), px(800.)));
            cx.update(|window, _| window.set_scale_factor(scale));
            draw(cx);
            // The resize measures at the test window's own factor
            // before the fractional one applies, so it may take two.
            assert!(taken() > before, "a new width {at}");
            let measured = width(cx);
            let before = taken();
            for _ in 0..4 {
                cx.update(|window, _| window.refresh());
                draw(cx);
            }
            assert_eq!(
                (taken() - before, width(cx)),
                (0, measured),
                "no layout for an unchanged width {at}"
            );
        }
    }
}

/// Delivers only the frames the window asks for, as a platform's frame
/// source does: the test platform draws a dirty window as each update
/// ends, and each frame asked for with `on_next_frame`, as
/// `request_animation_frame` asks, is delivered until none is left.
/// Returns how many were delivered, and fails past `limit`: an idle
/// window that keeps asking for frames redraws for ever.
fn requested_frames(cx: &mut VisualTestContext, limit: usize) -> usize {
    let mut delivered = 0;
    loop {
        cx.executor().run_until_parked();
        if cx.update(|window, cx| window.simulate_next_frame(cx)) == 0 {
            return delivered;
        }
        delivered += 1;
        assert!(
            delivered <= limit,
            "the window still asks for a frame after {delivered}"
        );
    }
}

/// What [`history_geometry`] reads: [`history_columns`], then the commit
/// list's and the inspector's bounds.
type HistoryGeometry = (
    (f32, Vec<(Pixels, Pixels)>),
    Option<Bounds<Pixels>>,
    Option<Bounds<Pixels>>,
);

/// History's column headers, the width it recorded, and the commit list
/// and inspector, the commit's or the empty one, as the last frame drew
/// them.
fn history_geometry(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) -> HistoryGeometry {
    (
        history_columns(app, cx),
        cx.debug_bounds("history-pane"),
        cx.debug_bounds("commit-inspector")
            .or_else(|| cx.debug_bounds("empty-state")),
    )
}

/// One resize, and only the frames it causes, lay History out for the
/// new width: natively, after a single resize with no further input,
/// the table kept the old width's columns for 2.5 s, until something
/// else redrew, because History measured its width while drawing and a
/// notify during a draw asks for no frame. Each resize below, wider and
/// narrower, settles in the frames it asks for to the columns, list and
/// inspector that further forced frames keep, and once settled the
/// window asks for no frame at all, so an idle window draws nothing.
/// History now takes its width in the frame it is laid out in and its
/// list's probe reveals the selected commit before the list, so a resize
/// asks for no frame of its own, with a commit selected or without one
/// ([`assert_a_width_step_draws_one_frame`]).
#[gpui::test]
async fn one_resize_lays_history_out_for_its_new_width(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window(cx).await;
    cx.simulate_resize(size(px(1480.), px(800.)));
    draw(cx);
    requested_frames(cx, 4);
    for (selected, width, height) in [
        (true, 1000., 800.),
        (true, 1480., 800.),
        (false, 1480., 800.),
        (false, 1000., 800.),
        (false, 1480., 800.),
        (false, 1213., 700.),
    ] {
        if !selected && app.read_with(cx, |app, _| app.selected_commit.is_some()) {
            app.update(cx, |app, cx| {
                app.selected_commit = None;
                app.files.clear();
                cx.notify();
            });
            draw(cx);
            requested_frames(cx, 4);
            continue;
        }
        let at = format!("after one resize to {width} × {height}, selected {selected}");
        let before = app.read_with(cx, |app, _| app.history_width);
        cx.simulate_resize(size(px(width), px(height)));
        requested_frames(cx, 4);
        let shown = history_geometry(&app, cx);
        assert_ne!(shown.0.0, before, "{at}: History took the new width");
        assert_eq!(
            cx.update(|window, cx| window.simulate_next_frame(cx)),
            0,
            "{at}: settled, the window asks for nothing"
        );
        draw(cx);
        assert_eq!(
            history_geometry(&app, cx),
            shown,
            "{at}: the frames the resize asked for laid History out"
        );
        assert_eq!(requested_frames(cx, 0), 0, "{at}: still idle");
    }
}

/// A `git fast-import` stream of `linear` commits on `main`, then a side
/// commit and a main commit from the last of them and a merge of both on
/// `main`, so the graph has two lanes. The merge carries four
/// references, HEAD's branch second in Git's order; the side commit one.
/// Three branches from one root, `alpha`, `beta` and `main` a commit
/// ahead of it each, and an octopus merge of the three on `main`: History
/// draws three lanes side by side.
fn lanes_script() -> String {
    let mut input = String::new();
    for (mark, reference, message, parents) in [
        (1, "main", "Root", &[][..]),
        (2, "alpha", "Alpha work", &[1][..]),
        (3, "beta", "Beta work", &[1][..]),
        (4, "main", "Main work", &[][..]),
        (5, "main", "Merge alpha and beta", &[2, 3][..]),
    ] {
        input.push_str(&format!(
            "commit refs/heads/{reference}\nmark :{mark}\ncommitter Fixture <fixture@example.invalid> {} +0000\ndata {}\n{message}\n",
            1_700_000_000 + mark,
            message.len(),
        ));
        for (position, parent) in parents.iter().enumerate() {
            if mark == 5 || position > 0 {
                input.push_str(&format!("merge :{parent}\n"));
            } else {
                input.push_str(&format!("from :{parent}\n"));
            }
        }
        input.push_str(&format!("M 100644 inline notes.txt\ndata 2\n{mark}\n\n"));
    }
    input + "done\n"
}

/// Narrow History's graph draws a lane whole or not at all, and keeps
/// every lane the subject's floor leaves room for: at 461 × 490 and
/// 640 × 680, at 13 and 18 pt, the graph column holds each lane whose
/// node and half a pitch past it fit, the next lane's would not fit even
/// with the subject at its floor, the column is no wider than its lanes'
/// full margin, every node drawn lies whole inside its row's graph cell,
/// unclipped, and a node is drawn for every row whose lane the column
/// holds and for no other. The graph was first given whatever the floor
/// left, about 29 px at 461 × 490 and 13 pt, and drew the next lanes'
/// nodes cut at its edge; then it kept only lanes with their full 10 px
/// margin, so at 18 pt in a 640 px window on Linux the third lane, whose
/// node fitted with half a pitch to spare, lost its nodes for about a
/// character of subject. The unit tests' text system leaves other room
/// than IBM Plex Sans, so the lane spacings of 14 and 16 px, beside the
/// default 20, put such a lane in the room at 461 and 640 px.
#[gpui::test]
async fn narrow_history_draws_whole_lanes_only(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &lanes_script()).await;
    assert_eq!(app.read_with(cx, |app, _| app.graph_lanes), 3);
    let rows = app.read_with(cx, |app, _| {
        app.visible
            .iter()
            .map(|&index| (index, app.graph[index].lane))
            .collect::<Vec<_>>()
    });
    assert!(rows.iter().any(|(_, lane)| *lane == 2), "{rows:?}");
    // Lanes kept with less than their full margin, by half a pitch.
    let mut short = Vec::new();
    let cases = [20, 14, 16]
        .into_iter()
        .flat_map(|spacing| [13, 18].map(|text| (spacing, text)));
    for (spacing, text) in cases {
        app.update(cx, |app, cx| {
            app.settings.graph_spacing = spacing;
            cx.notify();
        });
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        for (width, height) in [(461., 490.), (640., 680.)] {
            cx.simulate_resize(size(px(width), px(height)));
            draw(cx);
            let at = format!("{width} × {height} at {text} pt, {spacing} px lanes");
            let (layout, offset) = cx.update(|_, cx| {
                let app = app.read(cx);
                let rows = app.history_rows(cx);
                (app.history_column_layout(), rows.lane_offset)
            });
            assert!(layout.narrow, "{at}");
            let pitch = graph::compact_spacing(app.read_with(cx, |app, _| app.lane_spacing()));
            let (floor, pill) = app.read_with(cx, |app, _| {
                let metrics = app.history_metrics.get();
                (metrics.subject_floor, metrics.pill_room())
            });
            let width_of = |id| {
                layout
                    .columns
                    .iter()
                    .find(|column| column.id == id)
                    .map(|column| column.width)
                    .unwrap()
            };
            let graph_width = width_of(ColumnId::Graph);
            let column = cx.debug_bounds("history-column-1").unwrap();
            assert!(
                // Layout rounds the column to half a device pixel.
                (f32::from(column.size.width) - graph_width).abs() <= 0.5,
                "the graph column of {graph_width} px {at}: {column:?}"
            );
            // A lane's node, its 10 px margin and a pitch per lane in,
            // and what the cell needs past it: half a pitch, and at the
            // narrowest pitch the selected node's 5 px radius.
            let node = |lane: usize| 10. + lane as f32 * pitch;
            let reach = (pitch / 2.).max(5.);
            let held = (0..3)
                .take_while(|&lane| node(lane) + reach <= graph_width + 1e-3)
                .count()
                .max(1);
            if node(held - 1) + 10. > graph_width + 1e-3 {
                short.push(at.clone());
            }
            // The next lane's node and half a pitch would not fit even
            // with the subject at its floor beside the pill.
            let room = graph_width + width_of(ColumnId::Subject) - floor - pill;
            if offset + held < 3 {
                assert!(
                    node(held) + reach > room + 1e-3,
                    "lane {} fits whole in {room} px beside the subject's floor, \
                     yet the graph holds {held} in {graph_width} px {at}",
                    offset + held
                );
            }
            assert!(
                graph_width <= graph::required_width(held, pitch) + 1e-3,
                "the room short of lane {} is the subject's: {graph_width} px for {held} \
                 lanes {at}",
                offset + held
            );
            if (width, text) == (461., 13) {
                // The third lane, which the graph once cut in half here.
                assert!(offset + held < 3, "{held} lanes from {offset} {at}");
            }
            let list = cx.debug_bounds("history-pane").unwrap();
            let mut beyond = 0;
            for &(row, lane) in &rows {
                // The rows the list shows whole.
                let Some(cell) = bounds_of(
                    cx,
                    format!("history-cell-{row}-{}", ColumnId::Graph as usize),
                )
                .filter(|cell| cell.top() >= list.top() && cell.bottom() <= list.bottom()) else {
                    continue;
                };
                beyond += usize::from(lane >= offset + held);
                let nodes: Vec<_> = cx.update(|window, _| {
                    let scale = window.scale_factor();
                    let logical = |device: gpui_kit::ScaledPixels| device.as_f32() / scale;
                    window
                        .painted_quads()
                        .into_iter()
                        .filter(|quad| {
                            let (w, h) = (
                                logical(quad.bounds.size.width),
                                logical(quad.bounds.size.height),
                            );
                            let y = logical(quad.bounds.top()) + h / 2.;
                            let x = logical(quad.bounds.left()) + w / 2.;
                            (w - h).abs() < 0.6
                                && (7.5..=10.1).contains(&w)
                                && (logical(quad.corner_radii.top_left) - w / 2.).abs() < 0.6
                                && f32::from(cell.top()) <= y
                                && y < f32::from(cell.bottom())
                                && f32::from(cell.left()) - 10. <= x
                                && x <= f32::from(cell.right()) + 10.
                        })
                        .map(|quad| (quad.bounds, quad.content_mask.bounds, scale))
                        .collect()
                });
                let shown = (offset..offset + held).contains(&lane);
                assert_eq!(
                    nodes.len(),
                    usize::from(shown),
                    "row {row} on lane {lane}, lanes {offset}..{} held {at}: {nodes:?}",
                    offset + held
                );
                for (node, mask, scale) in nodes {
                    let left = node.left().as_f32() / scale;
                    let right = node.right().as_f32() / scale;
                    assert!(
                        left >= f32::from(cell.left()) - 0.01
                            && right <= f32::from(cell.right()) + 0.01
                            && node.left() >= mask.left()
                            && node.right() <= mask.right(),
                        "row {row}'s node {left}–{right} whole in {cell:?} {at}"
                    );
                }
            }
            if held < 3 {
                assert!(
                    beyond > 0,
                    "a shown row on a lane the column cannot hold {at}"
                );
            }
        }
    }
    assert!(
        short.len() >= 3,
        "lanes kept short of their full margin, by half a pitch: {short:?}"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The scrolling container whose element ID and debug selector are `id`
/// is a node of `role` that clips its children, at the part `visible` of
/// it that the window draws.
fn assert_clipping(
    cx: &mut VisualTestContext,
    id: &'static str,
    role: Role,
    visible: Bounds<Pixels>,
    at: &str,
) {
    let node = crate::native_accessibility::clipping_node(id)
        .unwrap_or_else(|| panic!("{at}: {id} is no clipping node"));
    assert_eq!(node.role(), role, "{at}: {id}");
    assert!(node.clips_children(), "{at}: {id} clips its children");
    let expected = node_bounds(cx, visible);
    let bounds = node.bounds().expect("bounds");
    let close = |a: f64, b: f64| (a - b).abs() < 0.01;
    assert!(
        close(bounds.x0, expected.x0)
            && close(bounds.y0, expected.y0)
            && close(bounds.x1, expected.x1)
            && close(bounds.y1, expected.y1),
        "{at}: {id} reports {bounds:?}, the window draws {expected:?}"
    );
}

/// History's commit list and changed-file list are nodes that clip their
/// rows, at the part of themselves the window draws. The commit table
/// runs sideways past its viewport, under the inspector and past the
/// window's edge, and the list reported all of it: its extents ran
/// 82.5 px past a 461 × 490 window and 42.5 px past a 640 × 680 one.
/// Every row the list renders lies at least partly in what it reports,
/// so each stays reachable; both lists keep their role.
#[gpui::test]
async fn history_lists_report_the_part_the_window_draws(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &history_script(40, 3)).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_commit(0, window, cx)));
    settle(&app, cx).await;
    for (width, height) in [(461., 490.), (640., 680.), (1480., 800.)] {
        crate::native_accessibility::forget_clipping_nodes();
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        let at = format!("{width} × {height}");
        let window = Bounds::new(point(px(0.), px(0.)), size(px(width), px(height)));
        let pane = cx.debug_bounds("history-pane").unwrap();
        // The list's edge is drawn over the part of it the viewport shows.
        let shown = pane
            .intersect(&cx.debug_bounds("history-list-edge").unwrap())
            .intersect(&window);
        if width < 1000. {
            assert!(
                pane.right() > window.right(),
                "{at}: the table {pane:?} runs past the window"
            );
        }
        assert_clipping(cx, "history-pane", Role::ListBox, shown, &at);
        let rows: Vec<_> = (0..40)
            .filter_map(|index| bounds_of(cx, format!("history-row-{index}")))
            .collect();
        assert!(rows.len() > 2, "{at}: rows render");
        for row in rows {
            assert!(
                row.intersects(&shown),
                "{at}: the row {row:?} is in {shown:?}"
            );
        }
        let files = cx.debug_bounds("files-pane").unwrap();
        assert_clipping(
            cx,
            "files-pane",
            Role::ListBox,
            files.intersect(&window),
            &at,
        );
    }
}

/// No control in the inspector's commit details is reachable wholly
/// outside the part of the details the window draws. At 13 pt in a
/// 461 × 490 window, in History and Compare, AT-SPI reached "Compare
/// against parent 1" and "Selected commit actions" at y 346 and 380.5,
/// below the details' visible bottom at 322.5, where the window draws the
/// Changed files header: their group, "Commit author and comparison
/// parents", was partly drawn and clipped nothing, and AccessKit compares
/// a child only with its nearest clipping parent. Actions has since moved
/// to the message's toolbar; the parents remain in the group.
#[gpui::test]
async fn commit_details_reach_only_the_controls_drawn(cx: &mut TestAppContext) {
    use crate::native_accessibility::{reachable, written};
    use gpui::accesskit::{Node, Rect};

    let (_fixture, app, cx) = history_window_from(cx, &history_script(40, 3)).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_commit(0, window, cx)));
    settle(&app, cx).await;
    let meets = |a: Rect, b: Rect| !a.intersect(b).is_empty();
    // Actions now sits in the message's toolbar, which stays in view;
    // the group holds the parents.
    let controls = [("commit-parent-0", "Compare against parent 1")];
    for page in ["History", "Compare"] {
        if page == "Compare" {
            cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
            settle(&app, cx).await;
        }
        for (text, width, height) in [(13, 461., 490.), (18, 461., 490.), (13, 640., 490.)] {
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            cx.simulate_resize(size(px(width), px(height)));
            draw(cx);
            written::forget();
            draw(cx);
            let at = format!("{page} at {text} pt in {width} × {height}");
            let window = node_bounds(
                cx,
                Bounds::new(point(px(0.), px(0.)), size(px(width), px(height))),
            );
            let viewport = cx
                .debug_bounds("commit-message-viewport")
                .unwrap_or_else(|| panic!("{at}: the details are drawn"));
            // The part of the details the window draws, from layout alone.
            let drawn = node_bounds(cx, viewport).intersect(window);
            let Some(group) = cx.debug_bounds("commit-metadata") else {
                // A message long enough keeps the metadata out of view.
                continue;
            };
            // The tree as GPUI builds it: the details' document, which
            // clips nothing, holding the group, which clips where it is
            // wrapped and is otherwise the node GPUI writes from layout.
            let mut document = Node::new(Role::Document);
            document.set_bounds(node_bounds(cx, viewport));
            let mut tree = written::Assembly::default()
                .node("commit-message-viewport", document, None)
                .written("commit-metadata", Some("commit-message-viewport"));
            if !tree.has("commit-metadata") {
                let mut node = Node::new(Role::Group);
                node.set_label("Commit author and comparison parents");
                node.set_bounds(node_bounds(cx, group));
                tree = tree.node("commit-metadata", node, Some("commit-message-viewport"));
            }
            let mut placed = Vec::new();
            for (selector, label) in controls {
                let laid_out = cx
                    .debug_bounds(selector)
                    .unwrap_or_else(|| panic!("{at}: {label} is laid out"));
                let bounds = node_bounds(cx, laid_out);
                let mut control = Node::new(Role::Button);
                control.set_label(label);
                control.set_bounds(bounds);
                tree = tree.node(selector, control, Some("commit-metadata"));
                placed.push((label, bounds));
            }
            if text == 13 && width == 461. {
                assert!(
                    placed.iter().all(|(_, bounds)| bounds.y0 >= drawn.y1),
                    "{at}: the controls lie below the details' visible bottom at {}: \
                     {placed:?}",
                    drawn.y1
                );
            }
            let found = reachable(tree.tree(window, None));
            for (index, (label, bounds)) in placed.iter().enumerate() {
                if meets(*bounds, drawn)
                    || !found
                        .iter()
                        .any(|node| node.label.as_deref() == Some(*label))
                {
                    continue;
                }
                // AccessKit keeps the first control past each edge.
                let neighbour = [index.checked_sub(1), Some(index + 1)]
                    .into_iter()
                    .flatten()
                    .filter_map(|other| placed.get(other))
                    .any(|(_, other)| meets(*other, drawn));
                assert!(
                    neighbour,
                    "{at}: {label} at {bounds:?} is reached, wholly outside the part of \
                     the details the window draws, {drawn:?}"
                );
            }
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Each History row's node reports the part of the row the list draws,
/// inside the list's own node. A row is as wide as the commit table,
/// which runs sideways under the inspector and past the window's edge,
/// and AT-SPI reported each row to x 542.5 in a 461 px window at 13 pt,
/// 630 at 18 pt and 681.5 in a 640 px window, across the inspector.
#[gpui::test]
async fn history_rows_report_the_part_the_list_draws(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &history_script(40, 3)).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_commit(0, window, cx)));
    settle(&app, cx).await;
    for (text, width, height) in [(13, 461., 490.), (18, 461., 490.), (13, 640., 680.)] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        crate::native_accessibility::forget_clipping_nodes();
        draw(cx);
        let at = format!("{text} pt at {width} × {height}");
        let window = Bounds::new(point(px(0.), px(0.)), size(px(width), px(height)));
        let list = crate::native_accessibility::clipping_node("history-pane")
            .unwrap_or_else(|| panic!("{at}: the list is a clipping node"))
            .bounds()
            .expect("bounds");
        let inside = |row: gpui::accesskit::Rect| {
            row.x0 >= list.x0 - 0.01
                && row.y0 >= list.y0 - 0.01
                && row.x1 <= list.x1 + 0.01
                && row.y1 <= list.y1 + 0.01
        };
        let mut rows = 0;
        for index in 0..40 {
            let Some(layout) = bounds_of(cx, format!("history-row-{index}")) else {
                continue;
            };
            rows += 1;
            assert!(
                layout.right() > window.right(),
                "{at}: row {index} at {layout:?} runs past the window"
            );
            // Written under the row's ID, its commit's.
            let id = app.read_with(cx, |app, _| commit_row_id(&app.commits[index].oid));
            let node = crate::native_accessibility::clipping_node(&id.to_string())
                .unwrap_or_else(|| panic!("{at}: row {index} writes its node"));
            assert_eq!(node.role(), Role::ListBoxOption, "{at}: row {index}");
            let bounds = node.bounds().expect("bounds");
            assert!(
                inside(bounds),
                "{at}: row {index} reports {bounds:?}, outside the list's {list:?}"
            );
            // The row from its own left edge to where the list's visible
            // part ends, and no taller than itself: only the list cuts it.
            let whole = node_bounds(cx, layout);
            assert!(
                (bounds.x0 - whole.x0).abs() < 0.01
                    && (bounds.x1 - list.x1).abs() < 0.01
                    && bounds.y0 >= whole.y0 - 0.01
                    && bounds.y1 <= whole.y1 + 0.01
                    && bounds.y1 > bounds.y0,
                "{at}: row {index} reports {bounds:?}, the row is {whole:?} in the list's \
                 {list:?}"
            );
        }
        assert!(rows > 2, "{at}: rows render");
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Each rendered row of the inspector's Changed files list reports the
/// part of itself the list draws, inside the list's own node and the
/// window. The list renders the row its foot cuts, and AT-SPI reported
/// that row whole past the list (a list at y 782–928 with a row at
/// 872–960, at 13 pt in a 461 px window) and, at 18 pt, past the foot of
/// a 980 px window.
#[gpui::test]
async fn changed_file_rows_report_the_part_the_list_draws(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &files_script(3, 30)).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_commit(0, window, cx)));
    settle(&app, cx).await;
    let row_height = app.read_with(cx, |app, _| px(app.settings.density.file_row_height()));
    let mut cut = 0;
    // History's inspector, then Compare's, which keeps the list beside
    // the file it compares, at the window sizes the native reviews read.
    for (compare, text, width, height) in [
        (false, 13, 461., 980.),
        (false, 18, 461., 980.),
        (false, 13, 461., 490.),
        (false, 18, 461., 490.),
        (false, 18, 1000., 680.),
        (true, 13, 461., 490.),
        (true, 18, 461., 490.),
        (true, 18, 1000., 680.),
    ] {
        if compare && app.read_with(cx, |app, _| app.mode != WorkspaceMode::Compare) {
            cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
            settle(&app, cx).await;
        }
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        crate::native_accessibility::forget_clipping_nodes();
        draw(cx);
        let page = if compare { "Compare" } else { "History" };
        let at = format!("{page} at {text} pt in {width} × {height}");
        let window = node_bounds(
            cx,
            Bounds::new(point(px(0.), px(0.)), size(px(width), px(height))),
        );
        let list = crate::native_accessibility::clipping_node("files-pane")
            .unwrap_or_else(|| panic!("{at}: the list is a clipping node"))
            .bounds()
            .expect("bounds");
        let inside = |row: gpui::accesskit::Rect, outer: gpui::accesskit::Rect| {
            row.x0 >= outer.x0 - 0.01
                && row.y0 >= outer.y0 - 0.01
                && row.x1 <= outer.x1 + 0.01
                && row.y1 <= outer.y1 + 0.01
        };
        let scale = cx.update(|window, _| f64::from(window.scale_factor()));
        // Each row writes its node by its file's paths
        // (`changed_file_id`), wherever it stands in the list.
        let ids: Vec<String> = app.read_with(cx, |app, _| {
            app.files
                .iter()
                .map(|file| changed_file_id(file).to_string())
                .collect()
        });
        assert_eq!(ids.len(), 30, "{at}: the commit's files");
        let mut rows = 0;
        for (index, id) in ids.iter().enumerate() {
            let Some(node) = crate::native_accessibility::written::get(id) else {
                continue;
            };
            rows += 1;
            let node = node.node;
            assert!(
                node.clips_children(),
                "{at}: row {index} clips what it holds"
            );
            assert_eq!(node.role(), Role::ListBoxOption, "{at}: row {index}");
            let bounds = node.bounds().expect("bounds");
            assert!(
                inside(bounds, list) && inside(bounds, window),
                "{at}: row {index} reports {bounds:?}, outside the list's {list:?} or the \
                 window"
            );
            if bounds.y1 - bounds.y0 < f64::from(f32::from(row_height)) * scale - 0.5 {
                cut += 1;
            }
        }
        assert!(rows > 1, "{at}: the rows write nodes that clip");
    }
    assert!(cut > 0, "the list cuts a row at some size");
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Each piece of the inspector's commit message reports the part of
/// itself the message's viewport draws. The message is a document read
/// as a whole, which clips nothing, and its title reported its layout
/// bounds: AT-SPI gave it y 372–614 in a viewport ending at 558, over
/// the "Changed files" heading, at 18 pt in a 461 px window. The message
/// renders only the pieces it draws some of, so on Linux AT-SPI reports
/// each one showing, at that part: the adapter withholds showing only
/// from a node wholly outside its clipping ancestor, and the message has
/// none.
#[gpui::test]
async fn message_pieces_report_the_part_the_details_draw(cx: &mut TestAppContext) {
    let subject = "Update the layout notes so the inspector's title wraps over several \
                   lines in a half tile";
    let body = "The first paragraph of the body explains the change.\n\n\
                The second paragraph lies below the fold.";
    let message = format!("{subject}\n\n{body}");
    let input = format!(
        "commit refs/heads/main\ncommitter Fixture <fixture@example.invalid> \
         1700000000 +0000\ndata {}\n{message}\nM 100644 inline notes.txt\ndata 6\nnotes\n\
         done\n",
        message.len()
    );
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_commit(0, window, cx)));
    settle(&app, cx).await;
    let mut cut = 0;
    for (text, width, height) in [(13, 461., 490.), (18, 461., 490.), (13, 640., 490.)] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        crate::native_accessibility::forget_clipping_nodes();
        draw(cx);
        let at = format!("{text} pt in {width} × {height}");
        let window = Bounds::new(point(px(0.), px(0.)), size(px(width), px(height)));
        let viewport = cx
            .debug_bounds("commit-message-viewport")
            .unwrap_or_else(|| panic!("{at}: the message is drawn"));
        let drawn = node_bounds(cx, viewport.intersect(&window));
        let mut pieces = 0;
        for index in 0..8 {
            let Some(layout) = bounds_of(cx, format!("commit-message-piece-{index}")) else {
                continue;
            };
            pieces += 1;
            let node =
                crate::native_accessibility::written::get(&format!("commit-message-piece-{index}"))
                    .unwrap_or_else(|| panic!("{at}: piece {index} writes its node"))
                    .node;
            assert_eq!(node.role(), Role::Label, "{at}: piece {index}");
            assert!(
                node.value().is_some(),
                "{at}: piece {index} is read by its text"
            );
            let bounds = node.bounds().expect("bounds");
            assert!(
                bounds.x0 >= drawn.x0 - 0.01
                    && bounds.y0 >= drawn.y0 - 0.01
                    && bounds.x1 <= drawn.x1 + 0.01
                    && bounds.y1 <= drawn.y1 + 0.01,
                "{at}: piece {index} reports {bounds:?}, outside the part of the message \
                 the window draws, {drawn:?}"
            );
            if node_bounds(cx, layout).y1 > drawn.y1 + 0.5 {
                cut += 1;
            }
            #[cfg(target_os = "linux")]
            {
                use crate::native_accessibility::atspi_state_tests::{next_frame, reached};
                use accesskit_atspi_common::State;
                let name = node.value().expect("its text").to_owned();
                let found = reached(next_frame(cx));
                let piece = found
                    .iter()
                    .find(|found| found.name == name)
                    .unwrap_or_else(|| panic!("{at}: AT-SPI reaches piece {index}"));
                assert!(
                    piece.state.contains(State::Visible | State::Showing),
                    "{at}: piece {index}, drawn in part, shows: {:?}",
                    piece.state
                );
                assert_eq!(
                    (piece.extents.y, piece.extents.y + piece.extents.height),
                    (bounds.y0 as i32, bounds.y1 as i32),
                    "{at}: piece {index} is reported at the part the viewport draws"
                );
            }
        }
        assert!(pieces > 0, "{at}: the message draws its pieces");
    }
    assert!(cut > 0, "the viewport cuts a piece at some size");
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The Working inspector's file list, its composer's scrolling fields
/// and, where it shows, its scrolling selection row are nodes that clip
/// what they hold, at the part of themselves the window draws, inside
/// the body where the list and the composer scroll together: a control
/// one of them scrolls out of view is not reported where it is not
/// drawn. The list keeps its role; the others are scroll views. A region
/// the inspector leaves out writes no node. Where the list and the
/// composer scroll together, at the default size and at 18 pt in a
/// 461 × 490 window, the body is the scroll view, at the part the window
/// draws, and the composer's fields, which scroll nothing there, report
/// none: they once reported a second scroll view around the composer's
/// stops.
#[gpui::test]
async fn working_regions_report_the_part_the_window_draws(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    let regions = [
        ("working-pane", Role::ListBox),
        ("commit-composer-fields", Role::ScrollView),
        ("working-selection", Role::ScrollView),
    ];
    // Each size, and whether the list and the composer scroll together.
    for (text, width, height, scrolling) in [
        (13, 461., 490., true),
        (18, 461., 490., true),
        (13, 640., 680., false),
        (13, 1480., 980., false),
    ] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        // The inspector chooses its form from measured heights; read the
        // frame after it holds still.
        crate::native_accessibility::forget_clipping_nodes();
        draw(cx);
        let at = format!("{text} pt at {width} × {height}");
        let window = Bounds::new(point(px(0.), px(0.)), size(px(width), px(height)));
        let body = cx.debug_bounds("working-body").expect("the body");
        assert_eq!(
            app.read_with(cx, |app, _| app.working_body.scroll().max_offset().y) > px(0.),
            scrolling,
            "{at}: the body scrolls"
        );
        if scrolling {
            assert_clipping(
                cx,
                "working-body",
                Role::ScrollView,
                body.intersect(&window),
                &at,
            );
            assert!(
                crate::native_accessibility::clipping_node("commit-composer-fields").is_none(),
                "{at}: the composer's fields, which scroll nothing, are no scroll view"
            );
        } else {
            assert!(
                crate::native_accessibility::clipping_node("working-body").is_none(),
                "{at}: the body, which scrolls nothing, is no scroll view"
            );
        }
        for (id, role) in regions {
            if scrolling && id == "commit-composer-fields" {
                continue;
            }
            // The list and the composer lie in the body, which clips them.
            let drawn = if id == "working-selection" {
                window
            } else {
                window.intersect(&body)
            };
            match cx.debug_bounds(id) {
                Some(bounds) => assert_clipping(cx, id, role, bounds.intersect(&drawn), &at),
                None => assert!(
                    crate::native_accessibility::clipping_node(id).is_none(),
                    "{at}: {id} is not drawn, and writes no node"
                ),
            }
        }
        for id in ["working-pane", "commit-composer-fields"] {
            assert!(cx.debug_bounds(id).is_some(), "{at}: {id} is drawn");
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// In a 461 × 490 half tile and a 640 × 680 window, at 13 and 18 pt,
/// History is too narrow for the chosen References and Graph to leave
/// the subject anything readable. The subject's cell keeps at least its
/// floor, about 120 px scaled with the interface size, inside the
/// viewport; References fold into one pill at its start, HEAD's branch
/// and "+3" or a branch glyph and the count, in the badge's colours, with
/// the whole list in the pill's tooltip and the row's accessible name;
/// and the graph takes its compact pitch, its selected node on its lane
/// and centred in its row.
#[gpui::test]
async fn narrow_history_keeps_the_subject_and_folds_references(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &references_script(2)).await;
    let merge = commit_index(&app, cx, MERGE_SUBJECT);
    let side = commit_index(&app, cx, SIDE_SUBJECT);
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_commit(side, window, cx)));
    settle(&app, cx).await;
    cx.update(|_, cx| crate::appearance::ThemeChoice::Midnight.apply(None, cx));
    let (lanes, side_lane, merge_color) = app.read_with(cx, |app, _| {
        (
            app.graph_lanes,
            app.graph[side].lane,
            app.graph[merge].color,
        )
    });
    assert_eq!((lanes, side_lane), (2, 1), "the fixture draws two lanes");
    let list = "main\nfeature/alpha\nrelease\norigin/main";
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        for (width, height) in [(461., 490.), (640., 680.)] {
            HISTORY_PILLS.with(|pills| pills.borrow_mut().clear());
            HISTORY_ROW_NAMES.with(|names| names.borrow_mut().clear());
            cx.simulate_resize(size(px(width), px(height)));
            draw(cx);
            let at = format!("{width} × {height} at {text} pt");
            let (floor, available, spacing) = app.read_with(cx, |app, _| {
                let metrics = app.history_metrics.get();
                (
                    metrics.subject_floor,
                    // The viewport from where the columns start, less
                    // the compact pill's room at the subject's start.
                    app.history_width - metrics.leading - metrics.pill_room(),
                    app.lane_spacing(),
                )
            });
            let scale = appearance::ui_scale();
            assert!(
                (100. * scale..=140. * scale).contains(&floor),
                "a floor of about 120 px scaled {at}: {floor}"
            );
            assert!(
                cx.debug_bounds("history-column-0").is_none(),
                "References fold {at}"
            );

            // The subject cell, inside the viewport the History column
            // shows, keeps its floor.
            let view = cx.debug_bounds("history-scope-toolbar").unwrap();
            for row in [merge, side] {
                let cell = bounds_of(cx, format!("history-subject-{row}")).unwrap();
                let visible = cell.right().min(view.right()) - cell.left().max(view.left());
                assert!(
                    visible >= px(floor) - px(0.5),
                    "row {row}'s subject shows {visible:?} of {floor} {at}: {cell:?} in {view:?}"
                );
            }

            // One pill at the subject's start, at most half its text: the
            // badge where half the cell's text room holds the text's
            // floor, as at 640 px and 13 pt, and otherwise the compact
            // pill, a branch glyph and the number of references.
            let compact = (width, text) != (640., 13);
            let cell = bounds_of(cx, format!("history-subject-{merge}")).unwrap();
            let pill = bounds_of(cx, format!("history-ref-pill-{merge}")).unwrap();
            assert!(
                (pill.left() - cell.left() - px(10.)).abs() < px(0.5)
                    && pill.right() <= cell.left() + cell.size.width / 2.
                    && pill.top() >= cell.top()
                    && pill.bottom() <= cell.bottom(),
                "the pill {pill:?} at the start of {cell:?} {at}"
            );
            let label = cx.update(|_, cx| appearance::labels(cx).refs[merge_color % 6]);
            let (shown, count) = if compact {
                ((None, Some("4".to_owned()), label), Some("1".to_owned()))
            } else {
                (
                    (Some("main".to_owned()), Some("+3".to_owned()), label),
                    None,
                )
            };
            assert_eq!(
                HISTORY_PILLS.with(|pills| pills.borrow().get(&merge).cloned()),
                Some(shown),
                "HEAD's branch and the others' count, or the count {at}"
            );
            assert_eq!(
                HISTORY_PILLS.with(|pills| pills.borrow().get(&side).map(|pill| pill.1.clone())),
                Some(count),
                "a lone reference has no \"+N\" {at}"
            );
            let lane = cx.update(|_, cx| graph::colors(cx)[merge_color % 6]);
            assert_eq!(
                painted_fills(cx, format!("history-ref-pill-{merge}").leak()),
                vec![gpui_kit::Background::from(gpui_kit::Hsla::from(rgba(
                    (lane << 8) | crate::appearance::REF_TINT_ALPHA
                )))],
                "the badge's tint {at}"
            );
            let (name, tooltip) = HISTORY_ROW_NAMES
                .with(|names| names.borrow().get(&merge).cloned())
                .unwrap();
            assert!(
                name.starts_with(&format!(
                    "{MERGE_SUBJECT} · References: main, feature/alpha, release, origin/main · "
                )) && name.ends_with(" · 2 parents · merge commit"),
                "{name} {at}"
            );
            assert_eq!(tooltip.as_deref(), Some(list), "{at}");

            // The graph at half the pitch, within what the floor and the
            // pill leave.
            let compact = graph::compact_spacing(spacing);
            assert!(compact < spacing, "{at}");
            // In whole lanes: the room short of the next is the subject's.
            let expected = graph::fitted_width(lanes, available - floor, compact);
            let column = cx.debug_bounds("history-column-1").unwrap();
            assert!(
                (f32::from(column.size.width) - expected).abs() < 0.5
                    && f32::from(column.size.width) < graph::required_width(lanes, spacing),
                "a compact graph of {expected} {at}: {column:?}"
            );
            // The selected side commit's node, 5 px in radius, on lane 1
            // at the compact pitch in its row's graph cell, which ends
            // where the row's subject cell starts, and centred in its row.
            let side_cell = bounds_of(cx, format!("history-subject-{side}")).unwrap();
            let right = f32::from(side_cell.left());
            let left = right - f32::from(column.size.width);
            let nodes: Vec<_> = cx.update(|window, _| {
                let scale = window.scale_factor();
                let near = |device: gpui_kit::ScaledPixels, logical: f32| {
                    (device.as_f32() / scale - logical).abs() < 0.01
                };
                window
                    .painted_quads()
                    .into_iter()
                    .filter(|quad| {
                        near(quad.bounds.size.width, 10.)
                            && near(quad.bounds.size.height, 10.)
                            && near(quad.corner_radii.top_left, 5.)
                    })
                    .map(|quad| {
                        (
                            (quad.bounds.left().as_f32() + quad.bounds.right().as_f32())
                                / 2.
                                / scale,
                            (quad.bounds.top().as_f32() + quad.bounds.bottom().as_f32())
                                / 2.
                                / scale,
                        )
                    })
                    .filter(|(x, _)| (left..right).contains(x))
                    .collect()
            });
            let [(x, y)] = nodes.as_slice() else {
                panic!("one selected node in {left}–{right} {at}: {nodes:?}");
            };
            // Paint snaps the node to device pixels, half a pixel here.
            // Where the graph holds one lane, narrowing revealed lane 1,
            // so the frame's lanes start there.
            let offset = cx.update(|_, cx| app.read(cx).history_rows(cx).lane_offset);
            assert!(
                (x - (left + 10. + (1 - offset) as f32 * compact)).abs() <= 0.25
                    && x - 5. >= left
                    && x + 5. <= right,
                "the selected node at x {x}, whole, on lane 1 of {left}–{right} from lane \
                 {offset} {at}"
            );
            assert!(
                (y - f32::from(side_cell.center().y)).abs() < 0.5,
                "the selected node at y {y} beside its subject {side_cell:?} {at}"
            );
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The floor is on the subject's own text. At 461 × 490 and 640 × 680, at
/// 13 and 18 pt, every row's subject text beside its pill is at least as
/// wide as its header's whole title, inside the viewport. Where the badge
/// would leave it less, the pill is compact: a branch glyph and the
/// count, about 24 px at 13 pt, no wider than the room the layout keeps
/// for it. The badge, in narrow History and in the References column
/// alike, counts the others "+N" inside its chip.
#[gpui::test]
async fn narrow_history_folds_references_and_keeps_the_subject_floor(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &references_script(2)).await;
    let merge = commit_index(&app, cx, MERGE_SUBJECT);
    let side = commit_index(&app, cx, SIDE_SUBJECT);
    let inside = |inner: Bounds<Pixels>, outer: Bounds<Pixels>| {
        inner.left() >= outer.left() - px(0.5) && inner.right() <= outer.right() + px(0.5)
    };
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        let scale = appearance::ui_scale();
        for (width, height) in [(461., 490.), (640., 680.)] {
            HISTORY_PILLS.with(|pills| pills.borrow_mut().clear());
            cx.simulate_resize(size(px(width), px(height)));
            draw(cx);
            let at = format!("{width} × {height} at {text} pt");
            let metrics = app.read_with(cx, |app, _| app.history_metrics.get());
            let floor = metrics.text_floor();
            assert!(
                (85. * scale..=100. * scale).contains(&floor),
                "the title's width, about 93 px scaled {at}: {floor}"
            );
            let view = cx.debug_bounds("history-scope-toolbar").unwrap();
            let compact = (width, text) != (640., 13);
            for (row, count) in [(merge, "4"), (side, "1")] {
                let subject = bounds_of(cx, format!("history-subject-text-{row}")).unwrap();
                let pill = bounds_of(cx, format!("history-ref-pill-{row}")).unwrap();
                assert!(
                    subject.size.width >= px(floor) - px(0.5) && inside(subject, view),
                    "row {row}'s subject text {subject:?} keeps {floor} in {view:?} {at}"
                );
                let shown = HISTORY_PILLS.with(|pills| pills.borrow().get(&row).cloned());
                if compact {
                    assert_eq!(
                        shown.map(|pill| (pill.0, pill.1)),
                        Some((None, Some(count.to_owned()))),
                        "the glyph and the count, without the name {at}"
                    );
                    assert!(
                        pill.size.width <= px(metrics.compact_pill) + px(0.5)
                            && (20. * scale..=28. * scale).contains(&f32::from(pill.size.width)),
                        "a compact pill of about 24 px scaled {at}: {pill:?}"
                    );
                } else {
                    assert!(shown.is_some_and(|pill| pill.0.is_some()), "the badge {at}");
                }
            }
            if !compact {
                let pill = bounds_of(cx, format!("history-ref-pill-{merge}")).unwrap();
                let more = bounds_of(cx, format!("history-ref-more-{merge}")).unwrap();
                assert!(inside(more, pill), "\"+3\" inside {pill:?}: {more:?} {at}");
            }
        }
    }
    // The References column's badge counts the others inside its chip too.
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    cx.simulate_resize(size(px(1000.), px(680.)));
    draw(cx);
    assert!(!app.read_with(cx, |app, _| app.history_column_layout().narrow));
    let badge = bounds_of(cx, format!("history-ref-pill-{merge}")).unwrap();
    let more = bounds_of(cx, format!("history-ref-more-{merge}")).unwrap();
    assert!(inside(more, badge), "\"+3\" inside {badge:?}: {more:?}");
    assert!(inside(badge, cx.debug_bounds("history-column-0").unwrap()));
}

/// Every History row with references names them after its subject in
/// one form, beside the References column's badge at 1480 × 980 and
/// 1000 × 680 as beside narrow History's pill at 461 × 490, so assistive
/// technology hears the references whatever the window's width; the
/// badge's tooltip lists them too. A row without references names none.
#[gpui::test]
async fn every_history_row_names_its_references(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &references_script(2)).await;
    let merge = commit_index(&app, cx, MERGE_SUBJECT);
    let side = commit_index(&app, cx, SIDE_SUBJECT);
    let plain = commit_index(&app, cx, "Main work");
    for (width, height, narrow) in [
        (1480., 980., false),
        (1000., 680., false),
        (461., 490., true),
    ] {
        HISTORY_ROW_NAMES.with(|names| names.borrow_mut().clear());
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        let at = format!("{width} × {height}");
        assert_eq!(
            app.read_with(cx, |app, _| app.history_column_layout().narrow),
            narrow,
            "{at}"
        );
        assert_eq!(
            cx.debug_bounds("history-column-0").is_some(),
            !narrow,
            "the References column {at}"
        );
        let row = |row: usize| {
            HISTORY_ROW_NAMES
                .with(|names| names.borrow().get(&row).cloned())
                .unwrap()
        };
        let (name, tooltip) = row(merge);
        assert!(
            name.starts_with(&format!(
                "{MERGE_SUBJECT} · References: main, feature/alpha, release, origin/main · Fixture · "
            )) && name.ends_with(" · 2 parents · merge commit"),
            "{name} {at}"
        );
        assert_eq!(
            tooltip.as_deref(),
            Some("main\nfeature/alpha\nrelease\norigin/main"),
            "{at}"
        );
        let (name, _) = row(side);
        assert!(
            name.starts_with(&format!("{SIDE_SUBJECT} · References: side · Fixture · ")),
            "{name} {at}"
        );
        let (name, tooltip) = row(plain);
        assert!(
            name.starts_with("Main work · Fixture · ") && tooltip.is_none(),
            "{name} {at}"
        );
    }
}

/// [`references_script`] with a lightweight tag, `v0.1-demo`, on the
/// root, as the demo fixture has, and an annotated one, `v1.0`, on the
/// merge.
fn tagged_references_script() -> String {
    let script = references_script(2);
    let script = script.strip_suffix("done\n").unwrap();
    let merge = 2 + 3;
    format!(
        "{script}reset refs/tags/v0.1-demo\nfrom :1\n\ntag v1.0\nfrom :{merge}\ntagger Fixture <fixture@example.invalid> 1700000100 +0000\ndata 7\nRelease\ndone\n"
    )
}

/// History shows tags as references, after a commit's branches. A row
/// with tags alone shows its first tag in the badge, led by the tag
/// glyph, in the badge's lane tint and label colour; in narrow History's
/// compact pill the tag glyph leads the count. A row with branches leads
/// with HEAD's branch and counts its tags in "+N" and the compact count.
/// The tooltip and the row's accessible name say "tag ‹name›". At
/// 1000 × 680, and narrow at 461 and 640 px wide.
#[gpui::test]
async fn history_shows_tags_as_references(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &tagged_references_script()).await;
    cx.update(|_, cx| crate::appearance::ThemeChoice::Midnight.apply(None, cx));
    let merge = commit_index(&app, cx, MERGE_SUBJECT);
    let root = commit_index(&app, cx, "Linear 1");
    let colors = |cx: &mut VisualTestContext, row: usize| {
        cx.update(|_, cx| {
            let lane = app.read(cx).graph[row].color % 6;
            (
                appearance::labels(cx).refs[lane],
                gpui_kit::Background::from(gpui_kit::Hsla::from(rgba(
                    (graph::colors(cx)[lane] << 8) | crate::appearance::REF_TINT_ALPHA,
                ))),
            )
        })
    };
    let (root_label, root_tint) = colors(cx, root);
    let (merge_label, _) = colors(cx, merge);
    for (width, height, narrow, compact) in [
        (1000., 680., false, false),
        (640., 900., true, false),
        (461., 900., true, true),
    ] {
        HISTORY_PILLS.with(|pills| pills.borrow_mut().clear());
        HISTORY_ROW_NAMES.with(|names| names.borrow_mut().clear());
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        let at = format!("{width} × {height}");
        assert_eq!(
            app.read_with(cx, |app, _| app.history_column_layout().narrow),
            narrow,
            "{at}"
        );
        let pill = |row: usize| HISTORY_PILLS.with(|pills| pills.borrow().get(&row).cloned());
        let row = |row: usize| {
            HISTORY_ROW_NAMES
                .with(|names| names.borrow().get(&row).cloned())
                .unwrap()
        };
        if compact {
            assert_eq!(
                pill(root),
                Some((None, Some("1".into()), root_label)),
                "{at}"
            );
            assert_eq!(
                pill(merge),
                Some((None, Some("5".into()), merge_label)),
                "{at}"
            );
        } else {
            assert_eq!(
                pill(root),
                Some((Some("v0.1-demo".into()), None, root_label)),
                "{at}"
            );
            assert_eq!(
                pill(merge),
                Some((Some("main".into()), Some("+4".into()), merge_label)),
                "{at}"
            );
        }
        // The tag glyph leads the root's chip, inside it, and no other.
        let chip = bounds_of(cx, format!("history-ref-pill-{root}")).unwrap();
        let glyph = bounds_of(cx, format!("history-ref-tag-{root}"))
            .unwrap_or_else(|| panic!("the tag glyph {at}"));
        assert!(
            glyph.left() >= chip.left()
                && glyph.right() <= chip.right()
                && glyph.left() - chip.left() < px(8.),
            "the glyph {glyph:?} leads {chip:?} {at}"
        );
        assert!(
            bounds_of(cx, format!("history-ref-tag-{merge}")).is_none(),
            "{at}"
        );
        assert_eq!(
            painted_fills(cx, format!("history-ref-pill-{root}").leak()),
            vec![root_tint],
            "the badge's tint {at}"
        );
        let (name, tooltip) = row(root);
        assert!(
            name.starts_with("Linear 1 · References: tag v0.1-demo · Fixture · "),
            "{name} {at}"
        );
        assert_eq!(tooltip.as_deref(), Some("tag v0.1-demo"), "{at}");
        let (name, tooltip) = row(merge);
        assert!(
            name.starts_with(&format!(
                "{MERGE_SUBJECT} · References: main, feature/alpha, release, origin/main, \
                 tag v1.0 · Fixture · "
            )),
            "{name} {at}"
        );
        assert_eq!(
            tooltip.as_deref(),
            Some("main\nfeature/alpha\nrelease\norigin/main\ntag v1.0"),
            "{at}"
        );
    }
}

/// Narrow History's tooltip listing a row's references belongs to its
/// pill: hovering the subject beside the pill shows none, so no tooltip
/// covers the rows being read, and hovering the pill shows the list.
#[gpui::test]
async fn narrow_history_shows_references_on_the_pill_only(cx: &mut TestAppContext) {
    use gpui_kit::component::Theme;
    /// gpui-base's tooltip show delay.
    const SHOW_DELAY: std::time::Duration = std::time::Duration::from_millis(500);

    let (_fixture, app, cx) = history_window_from(cx, &references_script(2)).await;
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
    assert!(app.read_with(cx, |app, _| app.history_column_layout().narrow));
    let merge = commit_index(&app, cx, MERGE_SUBJECT);
    let popover = cx.read(|cx| Background::from(Theme::global(cx).tokens.popover));
    let popups = move |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| quad.background == popover)
                .count()
        })
    };
    // The popups shown while the pointer rests at `position`; then the
    // pointer leaves the window until any tooltip has gone.
    let hover = |cx: &mut VisualTestContext, position: Point<Pixels>| {
        cx.simulate_mouse_move(position, None, Modifiers::default());
        cx.executor().advance_clock(SHOW_DELAY);
        draw(cx);
        let shown = popups(cx);
        cx.simulate_mouse_move(point(px(-1.), px(-1.)), None, Modifiers::default());
        cx.executor().advance_clock(SHOW_DELAY);
        draw(cx);
        shown
    };
    let resting = popups(cx);
    let cell = bounds_of(cx, format!("history-subject-{merge}")).unwrap();
    let pill = bounds_of(cx, format!("history-ref-pill-{merge}")).unwrap();
    assert!(
        pill.right() < cell.right() - px(24.),
        "{pill:?} in {cell:?}"
    );
    assert_eq!(
        hover(cx, point(cell.right() - px(16.), cell.center().y)),
        resting,
        "the subject beside the pill shows no tooltip"
    );
    assert_eq!(
        hover(cx, pill.center()),
        resting + 1,
        "the pill shows its references"
    );
}

/// In narrow History the subject ends at the table's viewport, in the
/// header and in every row, at 461 × 490 and 640 × 680 and at 13 and
/// 18 pt: the layout's width counts the inset before the columns, so no
/// sliver of Author, Date or SHA shows at the viewport's edge, and the
/// header's columns start where the rows' do.
#[gpui::test]
async fn narrow_history_ends_the_subject_at_the_viewport(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &references_script(2)).await;
    let rows = [
        commit_index(&app, cx, MERGE_SUBJECT),
        commit_index(&app, cx, SIDE_SUBJECT),
    ];
    let header = |id: ColumnId| format!("history-column-{}", id as usize);
    let cell = |row: usize, id: ColumnId| {
        if id == ColumnId::Subject {
            format!("history-subject-{row}")
        } else {
            format!("history-cell-{row}-{}", id as usize)
        }
    };
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        for (width, height) in [(461., 490.), (640., 680.)] {
            cx.simulate_resize(size(px(width), px(height)));
            draw(cx);
            let at = format!("{width} × {height} at {text} pt");
            assert!(
                app.read_with(cx, |app, _| app.history_column_layout().narrow),
                "narrow {at}"
            );
            let view = cx.debug_bounds("history-scope-toolbar").unwrap();
            let rows = rows.map(|row| (format!("row {row}"), Some(row)));
            for (name, row) in [("the header".to_owned(), None)].into_iter().chain(rows) {
                let bounds = |cx: &mut VisualTestContext, id| {
                    bounds_of(cx, row.map_or_else(|| header(id), |row| cell(row, id)))
                };
                let graph = bounds(cx, ColumnId::Graph).unwrap();
                let subject = bounds(cx, ColumnId::Subject).unwrap();
                assert!(
                    (graph.left()
                        - view.left()
                        - px(app.read_with(cx, |app, _| app.history_metrics.get().leading)))
                    .abs()
                        <= px(0.5),
                    "{name}'s graph starts after the leading inset {at}: {graph:?} in {view:?}"
                );
                assert!(
                    (subject.right() - view.right()).abs() <= px(0.5),
                    "{name}'s subject ends at the viewport's edge {at}: {subject:?} in {view:?}"
                );
                for id in [ColumnId::Author, ColumnId::Date, ColumnId::Sha] {
                    let column = bounds(cx, id).unwrap();
                    assert!(
                        column.left() >= view.right() - px(0.5),
                        "{name}'s {id:?} is beyond the viewport {at}: {column:?} in {view:?}"
                    );
                }
            }
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// History's metrics, which its frame callback takes outside the root
/// render, read the window's line key once for all of them, in a wide
/// window and in narrow History, and allocate nothing else: each read
/// builds the window's text style, an allocation, and the SHA cell's
/// floor once added a third read every frame, the narrow header's Graph
/// title a fourth. Under an unchanged key no width is measured again.
#[gpui::test]
async fn history_metrics_read_the_line_key_once_a_frame(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &references_script(2)).await;
    let references = app.read_with(cx, |app, _| app.widest_references());
    assert!(
        references > 0,
        "a row shows a pill, so its width is measured"
    );
    for (width, height) in [(1480., 980.), (461., 490.)] {
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        cx.update(|window, _| {
            // History's frame callback runs outside the root render, as
            // this does: each read builds the window's text style.
            let before = crate::test_support::allocations();
            let _ = LineKey::current(window);
            let read = crate::test_support::allocations() - before;
            assert!(read > 0, "a read outside the root render allocates");
            line_key_reads::watch("views/history.rs");
            let before = crate::test_support::allocations();
            let metrics = HistoryMetrics::current(window, references);
            let made = crate::test_support::allocations() - before;
            let reads = line_key_reads::take();
            line_key_reads::stop();
            assert_eq!(
                reads.shared + reads.read,
                1,
                "in {width} × {height} the metrics read the line key once: {reads:?}"
            );
            assert_eq!(
                made, read,
                "in {width} × {height} the metrics allocate only their one read, measuring \
                 nothing again under an unchanged key"
            );
            assert!(metrics.sha_cell > 0. && metrics.graph_title > 0.);
        });
    }
}

/// Commit identifiers take one face across the app: History's SHA cell
/// draws a commit's short ID in the font the inspector draws the same
/// commit's ID in, at the end of its date's line, the interface font.
/// The cell drew the code family, the one identifier that did.
#[gpui::test]
async fn history_sha_cell_draws_identifiers_in_the_inspectors_face(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &references_script(2)).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_commit(0, window, cx)));
    settle(&app, cx).await;
    draw(cx);
    let sha = probed_font("history-sha").expect("History drew a SHA cell");
    let inspector =
        probed_font("inspector-identifier").expect("the inspector drew the commit's ID");
    assert_eq!(
        sha.family, inspector.family,
        "History's SHA cell takes the inspector's face for an identifier"
    );
    assert_ne!(
        sha.family,
        SharedString::from(mono()),
        "an identifier is not drawn in the code family"
    );
}

/// History's SHA column shows a commit's seven hex characters whole at
/// every interface text size and density, in a wide window and in narrow
/// History: the row's cell, inside its 10 px and `pr_3` insets, holds the
/// short id as the interface font lays it out, and the header's cell is
/// as wide. The saved width is untouched. At 18 pt the default 84 px cell
/// showed five characters and an ellipsis.
#[gpui::test]
async fn history_sha_column_shows_seven_characters_at_every_size(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &references_script(2)).await;
    let row = commit_index(&app, cx, MERGE_SUBJECT);
    let oid = app.read_with(cx, |app, _| short_oid(&app.commits[row].oid));
    assert_eq!(oid.len(), 7);
    let saved = app.read_with(cx, |app, _| app.settings.columns.clone());
    for density in appearance::Density::ALL {
        app.update(cx, |app, cx| {
            app.settings.density = density;
            cx.notify();
        });
        for text in appearance::INTERFACE_TEXT_RANGE {
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            for (width, height) in [(1480., 980.), (461., 490.)] {
                cx.simulate_resize(size(px(width), px(height)));
                draw(cx);
                let at = format!("{density:?} at {text} pt in {width} × {height}");
                let cell = bounds_of(cx, format!("history-cell-{row}-{}", ColumnId::Sha as usize))
                    .unwrap_or_else(|| panic!("the SHA cell is laid out {at}"));
                let header = bounds_of(cx, format!("history-column-{}", ColumnId::Sha as usize))
                    .unwrap_or_else(|| panic!("the SHA header is laid out {at}"));
                // The short id in the font the cell drew it in.
                let font = probed_font("history-sha")
                    .unwrap_or_else(|| panic!("the SHA cell's font is probed {at}"));
                let (needed, insets) = cx.update(|window, _| {
                    let run = TextRun {
                        len: oid.len(),
                        font,
                        color: gpui::black(),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    let needed = window
                        .text_system()
                        .layout_line(&oid, appearance::ui_text(11.), &[run], None)
                        .width;
                    (needed, px(10.) + window.rem_size() * 0.75)
                });
                assert!(
                    needed <= cell.size.width - insets + px(0.01),
                    "{at}: {oid} takes {needed:?} in a {:?} cell less {insets:?}",
                    cell.size.width
                );
                assert!(
                    (header.size.width - cell.size.width).abs() <= px(0.01),
                    "{at}: the header's {header:?} matches the row's {cell:?}"
                );
            }
        }
    }
    assert_eq!(
        app.read_with(cx, |app, _| app.settings.columns.clone()),
        saved
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Narrowing the window keeps the selected commit in view: after a
/// resize from 1480 × 980 to 461 × 490 the selected row, its subject and
/// its graph node lie inside the list, both for a row deep in the list,
/// which the narrower list would have left below its end, and for a
/// commit on the second lane, which the narrow graph's single lane would
/// have left out of the drawn lanes.
#[gpui::test]
async fn narrowing_history_keeps_the_selected_row_and_lane_in_view(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &references_script(60)).await;
    let deep = app.read_with(cx, |app, _| app.visible[18]);
    let side = commit_index(&app, cx, SIDE_SUBJECT);
    assert_eq!(app.read_with(cx, |app, _| app.graph[side].lane), 1);
    for row in [side, deep] {
        cx.simulate_resize(size(px(1480.), px(980.)));
        draw(cx);
        cx.update(|window, cx| app.update(cx, |app, cx| app.select_commit(row, window, cx)));
        settle(&app, cx).await;
        let subject = bounds_of(cx, format!("history-subject-{row}"));
        assert!(subject.is_some(), "row {row} shows at 1480 × 980");

        cx.simulate_resize(size(px(461.), px(490.)));
        draw(cx);
        assert!(app.read_with(cx, |app, _| app.history_column_layout().narrow));
        let list = cx.debug_bounds("history-pane").unwrap();
        let view = cx.debug_bounds("history-scope-toolbar").unwrap();
        let whole = bounds_of(cx, format!("history-row-{row}"))
            .unwrap_or_else(|| panic!("row {row} is drawn after narrowing"));
        assert!(
            whole.top() >= list.top() + px(1.) && whole.bottom() <= list.bottom() - px(1.),
            "row {row}'s {whole:?} lies inside the list's edge {list:?}"
        );
        let subject = bounds_of(cx, format!("history-subject-{row}")).unwrap();
        assert!(
            subject.left() >= view.left() && subject.left() < view.right() - px(80.),
            "row {row}'s subject starts inside the viewport {view:?}: {subject:?}"
        );
        // The selected node, 5 px in radius, inside the row's graph cell.
        let graph = bounds_of(
            cx,
            format!("history-cell-{row}-{}", ColumnId::Graph as usize),
        )
        .unwrap();
        let nodes: Vec<_> = cx.update(|window, _| {
            let scale = window.scale_factor();
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| {
                    (quad.bounds.size.width.as_f32() / scale - 10.).abs() < 0.01
                        && (quad.corner_radii.top_left.as_f32() / scale - 5.).abs() < 0.01
                })
                .map(|quad| {
                    let left = px(quad.bounds.left().as_f32() / scale);
                    let right = px(quad.bounds.right().as_f32() / scale);
                    let center = px((quad.bounds.top().as_f32() + quad.bounds.bottom().as_f32())
                        / 2.
                        / scale);
                    (left, right, center)
                })
                .filter(|(_, _, y)| graph.top() <= *y && *y < graph.bottom())
                .collect()
        });
        assert!(
            nodes.iter().any(|(left, right, _)| {
                *left >= graph.left() - px(0.5) && *right <= graph.right() + px(0.5)
            }),
            "row {row}'s selected node lies inside its graph cell {graph:?}: {nodes:?}"
        );
    }
}

/// Narrow History changes no preference: widening the window gives the
/// chosen columns back exactly, from 461 and 640 px at 13 and 18 pt.
#[gpui::test]
async fn widening_narrow_history_restores_the_chosen_columns(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &references_script(2)).await;
    let settings = app.read_with(cx, |app, _| app.settings.clone());
    let chosen = history_columns(&app, cx);
    assert_eq!(chosen.1.len(), 6, "the 1000 px window shows every column");
    for text in [13, 18] {
        for (width, height) in [(461., 490.), (640., 680.)] {
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            cx.simulate_resize(size(px(width), px(height)));
            draw(cx);
            let at = format!("{width} × {height} at {text} pt");
            assert!(
                app.read_with(cx, |app, _| app.history_column_layout().narrow),
                "narrow {at}"
            );
            assert_eq!(history_columns(&app, cx).1.len(), 5, "References fold {at}");
            cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
            cx.simulate_resize(size(px(1000.), px(680.)));
            draw(cx);
            assert_eq!(history_columns(&app, cx), chosen, "after {at}");
            assert_eq!(
                app.read_with(cx, |app, _| app.settings.clone()),
                settings,
                "the preferences after {at}"
            );
        }
    }
}

/// A steady narrow History frame, and a scroll through its rows, ask the
/// text system nothing: the floor and the Graph title are measured once
/// for the font and sizes, and the pills are not measured at all.
#[gpui::test]
async fn narrow_history_scrolls_without_measuring_text(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &references_script(60)).await;
    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
    assert!(app.read_with(cx, |app, _| app.history_column_layout().narrow));
    let merge = commit_index(&app, cx, MERGE_SUBJECT);
    let first = bounds_of(cx, format!("history-subject-{merge}")).unwrap();
    let layouts = || LINE_LAYOUTS.with(std::cell::Cell::get);
    let before = layouts();
    app.update(cx, |_, cx| cx.notify());
    draw(cx);
    let row = app.read_with(cx, |app, _| app.settings.density.history_row_height());
    for _ in 0..4 {
        cx.simulate_event(gpui::ScrollEvent {
            position: first.center(),
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-row * 3.))),
            modifiers: Modifiers::default(),
            touch_phase: gpui::TouchPhase::Moved,
            source: Default::default(),
        });
        draw(cx);
    }
    assert_ne!(
        bounds_of(cx, format!("history-subject-{merge}")),
        Some(first),
        "the rows scrolled"
    );
    assert_eq!(
        layouts(),
        before,
        "text laid out by a steady or scrolled frame"
    );
}

/// Toggle Sidebar in a History window too narrow for navigation changes
/// nothing on screen, so the rail announces why with a polite status node,
/// a fresh one for every press. A wide window announces nothing, and
/// neither does narrowing again after widening or leaving History.
#[gpui::test]
async fn narrow_history_announces_the_refused_toggle(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window(cx).await;
    cx.update(|window, cx| {
        crate::shortcuts::bind_keys(cx);
        let focus = app.read(cx).app_focus.clone();
        window.focus(&focus, cx);
    });
    let toggle = if cfg!(target_os = "macos") {
        "cmd-b"
    } else {
        "ctrl-b"
    };
    let press_toggle = |cx: &mut VisualTestContext| {
        cx.simulate_keystrokes(toggle);
        draw(cx);
    };
    let resize = |cx: &mut VisualTestContext, width: f32, height: f32| {
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
    };
    let choice =
        |cx: &mut VisualTestContext| app.read_with(cx, |app, _| (app.sidebar, app.history_sidebar));
    // The status node the last frame drew: its refusal and its name.
    let announced = |cx: &mut VisualTestContext| {
        cx.debug_bounds("history-navigation-unavailable")
            .and_then(|_| app.read_with(cx, |app, _| app.rail_announcement.get()))
    };
    let message = "Branches and worktrees unavailable: widen the window";

    // Wide, the shortcut hides and shows navigation without a word.
    press_toggle(cx);
    assert_eq!(choice(cx), (false, false));
    assert_eq!(announced(cx), None);
    press_toggle(cx);
    assert_eq!(choice(cx), (true, true));
    assert_eq!(announced(cx), None);

    // Narrowing alone announces nothing. Each refused press keeps the
    // choice and draws a fresh node, so it is heard again.
    resize(cx, 600., 718.);
    assert_eq!(announced(cx), None);
    press_toggle(cx);
    assert_eq!(choice(cx), (true, true));
    assert_eq!(announced(cx), Some((1, message)));
    press_toggle(cx);
    assert_eq!(choice(cx), (true, true));
    assert_eq!(announced(cx), Some((2, message)));

    // Widening shows the navigation and forgets the refusals.
    resize(cx, 1000., 680.);
    assert!(cx.debug_bounds("history-sidebar").is_some());
    assert_eq!(announced(cx), None);
    resize(cx, 600., 718.);
    assert_eq!(announced(cx), None);

    // So does leaving History for Compare and coming back.
    press_toggle(cx);
    assert_eq!(announced(cx), Some((1, message)));
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    assert!(app.read_with(cx, |app, _| app.mode == WorkspaceMode::Compare));
    cx.update(|window, cx| app.update(cx, |app, cx| app.back_to_history(window, cx)));
    settle(&app, cx).await;
    assert!(app.read_with(cx, |app, _| app.mode == WorkspaceMode::History));
    assert_eq!(announced(cx), None);
    assert_eq!(choice(cx), (true, true));
}

#[gpui::test]
fn resized_history_rows_clear_the_horizontal_scrollbar(cx: &mut TestAppContext) {
    struct Probe {
        vertical: UniformListScrollHandle,
        horizontal: ScrollHandle,
        row_height: Pixels,
    }
    impl Render for Probe {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let rows = uniform_list(
                "history-viewport-test-rows",
                8,
                cx.processor(|this, range: std::ops::Range<usize>, _, _| {
                    range
                        .map(|index| {
                            div()
                                .id(("history-viewport-test-row", index))
                                .debug_selector(move || {
                                    format!("history-viewport-test-row-{index}")
                                })
                                .h(this.row_height)
                                .w_full()
                                .flex()
                                .items_center()
                                .child(format!("Commit {index}: enlarged history text"))
                                .into_any_element()
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .size_full()
            .track_scroll(&self.vertical);
            div()
                .relative()
                .size_full()
                .flex()
                .flex_col()
                // The fixed surrounding chrome leaves a short history pane
                // at the minimum window, as in the native regression.
                .child(div().h(px(430.)).flex_shrink_0())
                .child(history_scroll_viewport(
                    &self.horizontal,
                    div()
                        .w(px(1800.))
                        .h_full()
                        .flex_shrink_0()
                        .flex()
                        .flex_col()
                        .child(div().h(px(47.)).flex_shrink_0().child("History columns"))
                        .child(
                            div()
                                .border_1()
                                .flex_1()
                                .min_h_0()
                                .overflow_hidden()
                                .child(rows),
                        ),
                ))
                .child(Scrollbar::horizontal(&self.horizontal).mode(ScrollbarMode::Always))
        }
    }
    cx.update(gpui_kit::init);
    let (probe, cx) = cx.add_window_view(|_, _| Probe {
        vertical: UniformListScrollHandle::new(),
        horizontal: ScrollHandle::new(),
        row_height: px(28.),
    });
    fn draw(cx: &mut VisualTestContext) {
        for _ in 0..2 {
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
    }
    fn assert_clear(cx: &mut VisualTestContext, probe: &Entity<Probe>, selector: &'static str) {
        let row = cx.debug_bounds(selector).expect("selected row is rendered");
        let (viewport, track_top) = cx.read(|cx| {
            let probe = probe.read(cx);
            (
                probe.vertical.0.borrow().base_handle.bounds(),
                probe.horizontal.bounds().bottom() - Scrollbar::width(),
            )
        });
        assert!(
            row.top() >= viewport.top(),
            "row top must be inside its bordered viewport: {row:?} / {viewport:?}"
        );
        assert!(
            row.bottom() <= viewport.bottom(),
            "entire row must be inside its viewport: {row:?} / {viewport:?}"
        );
        assert!(
            row.bottom() <= track_top,
            "entire row must clear the painted horizontal track: {row:?}, track top={track_top:?}"
        );
    }
    cx.simulate_resize(size(px(1480.), px(981.)));
    draw(cx);
    assert_clear(cx, &probe, "history-viewport-test-row-5");

    probe.update(cx, |probe, cx| {
        probe.row_height = px(28. * 18. / 13.);
        cx.notify();
    });
    cx.simulate_resize(size(px(1000.), px(680.)));
    probe.update(cx, |probe, _| {
        probe.vertical.scroll_to_item(5, ScrollStrategy::Nearest)
    });
    draw(cx);
    assert_clear(cx, &probe, "history-viewport-test-row-5");

    // The final item must also clear the track at the maximum scroll limit.
    probe.update(cx, |probe, _| {
        probe.vertical.scroll_to_item(7, ScrollStrategy::Nearest);
        probe.horizontal.set_offset(point(px(-250.), px(0.)));
    });
    draw(cx);
    assert_clear(cx, &probe, "history-viewport-test-row-7");
    assert_eq!(
        probe.read_with(cx, |probe, _| probe.horizontal.offset().x),
        px(-250.)
    );
}

#[test]
fn list_resize_reveals_selection_without_replacing_restored_or_manual_scroll() {
    let scroll = UniformListScrollHandle::new();
    let restored = point(px(-20.), px(-180.));
    scroll.0.borrow().base_handle.set_offset(restored);
    let mut previous = None;
    let ordinary = (size(px(300.), px(400.)), px(34.));
    assert!(!reveal_resized_selection(
        &mut previous,
        ordinary,
        Some(12),
        &scroll
    ));
    assert_eq!(scroll.0.borrow().base_handle.offset(), restored);
    assert!(scroll.0.borrow().deferred_scroll_to_item.is_none());

    // Scrolling or selecting another row at the same geometry must not
    // repeatedly pull the view back to the selected row during painting.
    assert!(!reveal_resized_selection(
        &mut previous,
        ordinary,
        Some(18),
        &scroll
    ));
    assert!(scroll.0.borrow().deferred_scroll_to_item.is_none());

    let short = (size(px(300.), px(150.)), px(34.));
    assert!(reveal_resized_selection(
        &mut previous,
        short,
        Some(18),
        &scroll
    ));
    let request = scroll
        .0
        .borrow_mut()
        .deferred_scroll_to_item
        .take()
        .unwrap();
    assert_eq!(request.item_index, 18);
    assert_eq!(request.strategy, ScrollStrategy::Nearest);
    assert!(!request.scroll_strict);

    // Font/density changes can change row heights without changing the pane.
    let enlarged = (short.0, px(47.));
    assert!(reveal_resized_selection(
        &mut previous,
        enlarged,
        Some(7),
        &scroll
    ));
    assert_eq!(
        scroll
            .0
            .borrow_mut()
            .deferred_scroll_to_item
            .take()
            .unwrap()
            .item_index,
        7
    );
    assert!(!reveal_resized_selection(
        &mut previous,
        ordinary,
        None,
        &scroll
    ));
    assert!(scroll.0.borrow().deferred_scroll_to_item.is_none());
}

/// Scope History of the open fixture to `label`'s `scope`.
async fn scope_history(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    label: &str,
    scope: worker::Scope,
) {
    let label = label.to_owned();
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let path = app.path.clone().unwrap();
            app.open(path, Some((label, scope)), window, cx)
        })
    });
    settle(app, cx).await;
    app.read_with(cx, |app, _| {
        assert!(app.scope.is_some(), "the scope opened");
        assert_eq!(app.error, None);
    });
}

/// After Refresh found the scope gone: All history lists the commits, the
/// tab is available, and one polite status names `vanished`.
fn assert_all_history_with_one_explanation(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    vanished: &str,
) {
    draw(cx);
    app.read_with(cx, |app, _| {
        assert_eq!(app.scope, None, "Refresh opened All history");
        assert_eq!(app.error, None, "never 'Could not open repository'");
        assert!(!app.commits.is_empty() && !app.visible.is_empty());
        let tab = app
            .repository_tabs
            .active
            .and_then(|index| app.repository_tabs.tabs.get(index))
            .expect("the repository has a tab");
        assert_eq!(tab.error, None, "the tab has no 'unavailable' suffix");
        assert_eq!(app.operation_error, None, "no assertive alert");
        let notice = app.operation_notice.as_deref().unwrap_or_default();
        assert!(
            notice.starts_with("History scope changed: ")
                && notice.contains(vanished)
                && notice.ends_with("Showing All history."),
            "{notice}"
        );
    });
    // The explanation is the polite Status node, drawn once; the
    // assertive error summary is absent.
    assert!(cx.debug_bounds("operation-notice-summary").is_some());
    assert!(cx.debug_bounds("operation-error-summary").is_none());
    assert!(cx.debug_bounds("history-scope-name").is_some());
}

#[gpui::test]
async fn refresh_opens_all_history_when_the_scoped_branch_is_gone(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window(cx).await;
    let repository = app.read_with(cx, |app, _| app.path.clone().unwrap());
    fixture_git(&repository, &["branch", "departing"]);
    scope_history(
        &app,
        cx,
        "departing",
        worker::Scope::Branch {
            name: "departing".into(),
            remote: false,
        },
    )
    .await;
    fixture_git(&repository, &["branch", "-D", "departing"]);
    press_refresh(&app, cx).await;
    assert_all_history_with_one_explanation(&app, cx, "Local branch 'departing'");
    // Refreshing again is ordinary All history: nothing further to explain.
    cx.update(|_, cx| app.update(cx, |app, _| app.operation_notice = None));
    press_refresh(&app, cx).await;
    app.read_with(cx, |app, _| {
        assert_eq!(app.scope, None);
        assert_eq!(app.operation_notice, None);
        assert_eq!(app.operation_error, None);
    });
}

#[gpui::test]
async fn refresh_opens_all_history_when_the_scoped_worktree_is_gone(cx: &mut TestAppContext) {
    let (fixture, app, cx) = history_window(cx).await;
    let repository = app.read_with(cx, |app, _| app.path.clone().unwrap());
    let linked = fixture.path().join("linked-tree");
    fixture_git(
        &repository,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "side",
            linked.to_str().unwrap(),
        ],
    );
    press_refresh(&app, cx).await;
    let path = app.read_with(cx, |app, _| {
        app.worktrees
            .iter()
            .find(|worktree| worktree.branch.as_deref() == Some("side"))
            .expect("the linked worktree is listed")
            .path
            .clone()
    });
    scope_history(&app, cx, "linked-tree", worker::Scope::Worktree { path }).await;
    fixture_git(
        &repository,
        &["worktree", "remove", "--force", linked.to_str().unwrap()],
    );
    press_refresh(&app, cx).await;
    assert_all_history_with_one_explanation(&app, cx, "linked-tree");
}

/// At 18 pt in the 1000 × 680 minimum window, Refresh's explanation of a
/// long vanished branch wraps instead of truncating: the banner grows to
/// hold every line, the whole text lies inside it and the window, and
/// Dismiss stays reachable beside it.
#[gpui::test]
async fn the_vanished_scope_explanation_wraps_whole_at_18_pt(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window(cx).await;
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    // A short notice gives the banner's one-line height at this size.
    cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.operation_notice = Some("Profile preferences saved".into());
            cx.notify();
        })
    });
    draw(cx);
    let one_line = cx
        .debug_bounds("operation-notice-text")
        .expect("the short notice is drawn")
        .size
        .height;
    cx.update(|_, cx| app.update(cx, |app, _| app.operation_notice = None));

    let branch = "feature/refresh-explains-a-vanished-branch";
    let repository = app.read_with(cx, |app, _| app.path.clone().unwrap());
    fixture_git(&repository, &["branch", branch]);
    scope_history(
        &app,
        cx,
        branch,
        worker::Scope::Branch {
            name: branch.into(),
            remote: false,
        },
    )
    .await;
    fixture_git(&repository, &["branch", "-D", branch]);
    press_refresh(&app, cx).await;
    assert_all_history_with_one_explanation(&app, cx, &format!("Local branch '{branch}'"));

    let viewport = cx.update(|window, _| window.viewport_size());
    assert_eq!(viewport, size(px(1000.), px(680.)), "the minimum window");
    let summary = cx.debug_bounds("operation-notice-summary").unwrap();
    let text = cx.debug_bounds("operation-notice-text").unwrap();
    let dismiss = cx.debug_bounds("dismiss-operation-notice").unwrap();
    assert!(
        text.size.height >= one_line * 2. - px(0.5),
        "the explanation wraps onto at least two lines: {text:?}, one line {one_line:?}"
    );
    // Every wrapped line is inside the drawn summary (nothing clipped or
    // scrolled out of view), which ends before Dismiss and inside the
    // window.
    assert!(
        summary.left() <= text.left()
            && text.right() <= summary.right()
            && summary.top() <= text.top()
            && text.bottom() <= summary.bottom(),
        "the whole explanation is visible: {text:?} in {summary:?}"
    );
    assert!(
        summary.right() <= dismiss.left()
            && dismiss.right() <= viewport.width
            && summary.bottom() <= viewport.height,
        "summary {summary:?}, Dismiss {dismiss:?}"
    );
    cx.simulate_click(dismiss.center(), Modifiers::default());
    draw(cx);
    app.read_with(cx, |app, _| assert_eq!(app.operation_notice, None));
    assert!(cx.debug_bounds("operation-notice-summary").is_none());
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The banner draws a write's Git output as a terminal leaves it, the
/// text after each line's last carriage return
/// (`gitturtle_core::GitRepository::execute`), and names the same text:
/// a rebase onto `side` writes each step's progress before its outcome
/// on one line, "Rebasing (1/3)\rRebasing (2/3)\rRebasing (3/3)\r
/// Successfully rebased and updated refs/heads/main.", and the banner
/// shows and says the outcome alone, at 18 pt in 461 × 490 and at 13 pt
/// in 1480 × 973. QA-106e found it wrapping all three steps before the
/// outcome.
#[gpui::test]
async fn the_banner_draws_a_write_s_outcome_without_its_progress(cx: &mut TestAppContext) {
    use crate::native_accessibility::written;
    const OUTCOME: &str = "Successfully rebased and updated refs/heads/main.";
    let commit = |branch: &str, mark: usize, from: Option<usize>, file: &str| {
        let from = from.map_or(String::new(), |from| format!("from :{from}\n"));
        format!(
            "commit refs/heads/{branch}\nmark :{mark}\ncommitter Fixture <fixture@example.invalid> {} +0000\ndata {}\n{file}\n{from}M 100644 inline {file}.txt\ndata {}\n{file}\n\n",
            1_700_000_000 + mark,
            file.len(),
            file.len() + 1,
        )
    };
    let stream = [
        commit("main", 1, None, "base"),
        commit("side", 2, Some(1), "side"),
        commit("main", 3, None, "one"),
        commit("main", 4, None, "two"),
        commit("main", 5, None, "three"),
    ]
    .concat()
        + "done\n";
    let (fixture, app, cx) = history_window_from(cx, stream).await;
    let repository = fixture.path().join("narrow");
    fixture_git(&repository, &["reset", "--hard", "--quiet"]);
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    settle(&app, cx).await;
    let plan = app
        .read_with(cx, |app, _| app.repository.clone())
        .expect("a repository")
        .integration_plan("side")
        .expect("a plan to rebase onto side");
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.write(
                gitturtle_core::WriteCommand::Integration(
                    gitturtle_core::IntegrationCommand::Rebase { plan },
                ),
                "Rebasing…",
                window,
                cx,
            )
        })
    });
    let rebase = app
        .update(cx, |app, _| app.operation_task.take())
        .expect("the rebase");
    rebase.await;
    settle(&app, cx).await;
    let log = fixture_git_output(&repository, &["log", "--format=%s"]);
    assert_eq!(
        String::from_utf8_lossy(&log.stdout),
        "three\ntwo\none\nside\nbase\n",
        "Git replayed three commits, writing a step's progress for each"
    );
    for (points, width, height) in [(18, 461., 490.), (13, 1480., 973.)] {
        cx.update(|window, cx| appearance::apply_text_sizes(points, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        written::forget();
        draw(cx);
        let at = format!("{points} pt in {width} × {height}");
        let banner = cx
            .debug_bounds("operation-notice-summary")
            .unwrap_or_else(|| panic!("{at}: the banner is drawn"));
        let drawn = cx
            .debug_bounds(format!("operation-notice-drawn: {OUTCOME}").leak())
            .unwrap_or_else(|| panic!("{at}: the banner draws the outcome alone"));
        assert!(
            banner.contains(&drawn.origin) && drawn.right() <= banner.right(),
            "{at}: inside the banner, {drawn:?} in {banner:?}"
        );
        let name = written::get("operation-notice-summary")
            .and_then(|summary| summary.node.label().map(str::to_owned));
        assert_eq!(name.as_deref(), Some(OUTCOME), "{at}: and names it");
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    // The same rebase again: Git's own output holds the progress the
    // banner leaves out, so the test cannot pass on a Git that stops
    // writing it.
    fixture_git(&repository, &["reset", "--hard", "--quiet", "ORIG_HEAD"]);
    let again = fixture_git_output(&repository, &["rebase", "side"]);
    let raw = [again.stdout, again.stderr].concat();
    let raw = String::from_utf8_lossy(&raw);
    assert!(
        raw.contains("Rebasing (1/3)\r") && raw.contains(OUTCOME),
        "Git writes its progress before the outcome: {raw:?}"
    );
}

/// Writes after the scoped branch was deleted report the vanished scope
/// once; dismissed, it stays dismissed through later writes and quiet
/// refreshes, while the displayed history and its scope are kept.
#[gpui::test]
async fn a_vanished_scope_is_reported_once_across_later_writes(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window(cx).await;
    let repository = app.read_with(cx, |app, _| app.path.clone().unwrap());
    fixture_git(&repository, &["branch", "departing"]);
    scope_history(
        &app,
        cx,
        "departing",
        worker::Scope::Branch {
            name: "departing".into(),
            remote: false,
        },
    )
    .await;
    let reports = std::rc::Rc::new(std::cell::Cell::new(0));
    let scope_report = |app: &GitTurtle| {
        app.operation_error
            .as_deref()
            .is_some_and(|error| error.starts_with("History scope changed: "))
    };
    let write = |cx: &mut VisualTestContext,
                 command: gitturtle_core::WriteCommand,
                 branch: &'static str| {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| app.write(command, "Writing…", window, cx))
        });
        let counted = reports.clone();
        let mut seen = false;
        // Count each report as it appears, until the write's quiet refresh
        // installed the branch list that follows it.
        wait_until(cx, &app, "the write's quiet refresh", |app| {
            if scope_report(app) && !seen {
                seen = true;
                counted.set(counted.get() + 1);
            }
            app.operation_busy.is_none()
                && app.branches.iter().any(|b| b.name == branch) == (branch != "departing")
        });
    };
    let plan = app.read_with(cx, |app, _| {
        app.repository
            .as_ref()
            .unwrap()
            .branch_plan("departing")
            .unwrap()
    });
    write(
        cx,
        gitturtle_core::WriteCommand::Branch(gitturtle_core::BranchCommand::Delete { plan }.into()),
        "departing",
    );
    assert_eq!(reports.get(), 1, "deleting the scoped branch reports it");
    // Dismiss the report and the History updated status.
    cx.update(|_, cx| {
        app.update(cx, |app, _| {
            app.operation_error = None;
            app.history_updates.pending = None;
        })
    });
    for branch in ["first-later", "second-later"] {
        write(
            cx,
            gitturtle_core::WriteCommand::CreateBranch {
                name: branch.into(),
                start_point: None,
            },
            branch,
        );
    }
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.queue_automatic_refresh(
                local_refresh::LocalChange {
                    rescan: true,
                    ..Default::default()
                },
                window,
                cx,
            )
        })
    });
    settle(&app, cx).await;
    assert_eq!(reports.get(), 1, "two later writes raise no second report");
    app.read_with(cx, |app, _| {
        assert!(!scope_report(app));
        assert_eq!(app.history_updates.pending, None);
        assert!(
            app.scope.is_some(),
            "quiet refresh keeps the displayed history"
        );
        assert!(!app.commits.is_empty());
    });
    assert!(cx.debug_bounds("operation-error-summary").is_none());
}

/// The window's operation error says a report of any length once, as
/// its alert's name and value alike, and bounded: Git's output can make
/// a report megabytes long, and the alert carries at most 16 KiB of it,
/// cut between characters and ending in an ellipsis, while its line
/// draws the first 220 characters. Unbounded, the whole report went to
/// assistive technology twice, as the name and as the value, in every
/// frame that drew it.
#[gpui::test]
async fn the_operation_errors_alert_bounds_a_long_report(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window(cx).await;
    // A megabyte and more of output, whose bound falls inside a
    // three-byte character.
    let report = format!("Push failed:\n{}", "€ rejected\n".repeat(100_000));
    cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.operation_error = Some(report.clone().into());
            cx.notify();
        })
    });
    crate::native_accessibility::written::forget();
    draw(cx);
    assert!(
        cx.debug_bounds("operation-error-summary").is_some(),
        "the error is drawn"
    );
    let mut announced =
        crate::native_accessibility::written::announced_from("operation-error-summary-");
    assert_eq!(announced.len(), 1, "one alert: {announced:?}");
    let (node, _) = announced.pop().expect("the alert");
    let node = crate::native_accessibility::written::get(&node)
        .expect("the alert's node")
        .node;
    let (name, value) = (
        node.label().expect("a name"),
        node.value().expect("a value"),
    );
    assert_eq!(name, value, "said once, as its name and its value alike");
    assert!(
        name.len() <= 16 * 1024 && name.len() > 16 * 1024 - 8,
        "at most 16 KiB, and nearly all of it: {} bytes",
        name.len()
    );
    let kept = name.strip_suffix('…').expect("it ends in an ellipsis");
    assert!(
        report.starts_with(kept),
        "the report's start, cut between characters"
    );
}

/// A failure carrying no typed summary shows the report's first line with
/// text, cut at 220 characters, whatever that line says: the marker a
/// failure's line starts with is read where core has Git's streams apart
/// (`gitturtle_core::failure_summary`), never searched for in the report.
#[test]
fn a_report_with_no_summary_shows_its_first_line() {
    let long = format!("Push failed: {}", "x".repeat(400));
    for (case, report, line) in [
        (
            "no marker",
            "\n   \nCould not save settings: disk full\nsecond line\n",
            "Could not save settings: disk full".to_owned(),
        ),
        (
            "a marker on a later line is not looked for",
            "Push failed\nerror: on its own line\n",
            "Push failed".to_owned(),
        ),
        (
            "cut at its 220 characters",
            long.as_str(),
            long.chars().take(220).collect::<String>(),
        ),
        ("nothing but blank lines", "\n \n", "\n \n".to_owned()),
    ] {
        let failure = super::super::OperationFailure::from(report);
        assert_eq!(failure.banner().as_ref(), line, "{case}");
        assert_eq!(&*failure, report, "{case}: its report whole");
    }
}

/// A write core refused before it started Git draws its line whole,
/// however long the repository's paths make it: a repository cloned
/// again in place at a 120-character folder, its refusal run as the
/// operation executor runs a write. Cut at 220 characters, as a line
/// of Git's is, it lost "Git was not started" and the path Git now
/// finds wherever the two paths ran past 66 characters each, as in
/// macOS's temporary folder (hosted run 42964793991).
#[test]
fn a_write_refused_before_git_draws_its_line_whole() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().join("r".repeat(120));
    let repository = fixture_repository(&root);
    let third = fixture_repository(fixture.path().join("third"));
    std::fs::rename(root.join(".git"), fixture.path().join("before-git-away")).unwrap();
    std::fs::rename(third.git_dir(), root.join(".git")).unwrap();
    let error = gitturtle_core::run_controlled(Default::default(), || {
        repository.execute(&gitturtle_core::WriteCommand::CreateBranch {
            name: "made-after".into(),
            start_point: None,
        })
    })
    .expect_err("refused");
    let failure = super::super::OperationFailure::of(&error);
    let words = format!(
        "at {} Git now finds the repository at {}. Git was not started.",
        repository.path().display(),
        repository.git_dir().display()
    );
    assert!(
        failure.banner().len() > 220 && failure.banner().ends_with(&words),
        "the whole line: {}",
        failure.banner()
    );
    assert_eq!(&*failure, format!("{error:#}"), "its report whole");
}

/// The banner draws the line a real failure's core typed for it, and the
/// report behind Details… and the alert stay whole: `git fetch nope` says
/// which remote was wrong, where the banner once picked the second
/// marker, "Could not read from remote repository." A context of ours
/// leads the line as it leads the report, and a report's next failure
/// replaces it.
#[gpui::test]
async fn the_operation_error_banner_draws_the_failing_line(cx: &mut TestAppContext) {
    use crate::native_accessibility::written;
    let (_fixture, app, cx) = history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    fixture_git(&root, &["remote", "add", "nope", "/nonexistent/nope.git"]);
    let repository = app.read_with(cx, |app, _| app.repository.clone().expect("a repository"));
    let fetch = repository
        .execute(&gitturtle_core::WriteCommand::Fetch {
            remote: "nope".into(),
            prune: false,
        })
        .expect_err("no such remote");
    let fetch_report = format!("{fetch:#}");
    assert!(
        fetch_report.starts_with("Git operation failed: fatal: "),
        "as core writes it: {fetch_report}"
    );
    let contexted = repository
        .execute(&gitturtle_core::WriteCommand::Fetch {
            remote: "nope".into(),
            prune: false,
        })
        .expect_err("no such remote")
        .context("The fetch did not run");
    let plain = super::super::OperationFailure::from("Could not save settings: disk full");
    for (case, failure, drawn) in [
        (
            "a typed summary",
            super::super::OperationFailure::of(&fetch),
            "fatal: '/nonexistent/nope.git' does not appear to be a git repository".to_owned(),
        ),
        (
            "a context of ours leads it",
            super::super::OperationFailure::of(&contexted),
            "The fetch did not run: fatal: '/nonexistent/nope.git' does not appear to be a git repository"
                .to_owned(),
        ),
        (
            "no typed summary",
            plain,
            "Could not save settings: disk full".to_owned(),
        ),
    ] {
        let report = failure.to_string();
        written::forget();
        app.update(cx, |app, cx| {
            app.operation_error = Some(failure);
            cx.notify();
        });
        draw(cx);
        assert!(
            cx.debug_bounds("operation-error-summary").is_some(),
            "{case}: the banner is drawn"
        );
        assert_eq!(
            super::super::BANNER_DRAWN.with_borrow(Clone::clone).as_deref(),
            Some(drawn.as_str()),
            "{case}"
        );
        assert_eq!(
            app.read_with(cx, |app, _| app.operation_error_text()).as_deref(),
            Some(report.as_str()),
            "{case}: Details… keeps the whole report"
        );
        let mut announced = written::announced_from("operation-error-summary-");
        let (node, _) = announced.pop().expect("the alert");
        let name = written::get(&node).expect("the alert's node").node;
        assert_eq!(
            name.label(),
            Some(report.as_str()),
            "{case}: the alert keeps the whole report"
        );
    }
}

/// The banner's line reaches it on a real write: every accepted write
/// goes through the operation executor's `run_controlled`, which once
/// flattened the failure to its report, so the banner read the report's
/// first line: "Git operation failed: Permission denied (publickey)." for
/// an SSH refusal, its `fatal:` line lost. Run here as a press runs them
/// (`GitTurtle::write`), a rejected push and an SSH refusal draw Git's
/// failing line, and Details… keeps the whole report.
#[gpui::test]
async fn a_failed_write_draws_its_failing_line(cx: &mut TestAppContext) {
    let (fixture, app, cx) = history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let bare = fixture.path().join("rejecting.git");
    fixture_git(
        fixture.path(),
        &[
            "clone",
            "--bare",
            root.to_str().unwrap(),
            bare.to_str().unwrap(),
        ],
    );
    fixture_git(
        &root,
        &["remote", "add", "rejecting", bare.to_str().unwrap()],
    );
    fixture_git(
        &root,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "--amend",
            "--allow-empty",
            "-m",
            "rewritten",
        ],
    );
    fixture_git(
        &root,
        &["remote", "add", "guarded", "git@example.invalid:x.git"],
    );
    fixture_git(
        &root,
        &[
            "config",
            "core.sshCommand",
            "sh -c 'echo \"Permission denied (publickey).\" >&2; exit 255' --",
        ],
    );
    for (case, command, reported, drawn) in [
        (
            "a rejected push",
            gitturtle_core::WriteCommand::Push {
                remote: "rejecting".into(),
                local_branch: "main".into(),
                remote_branch: "main".into(),
            },
            "[rejected]",
            format!("error: failed to push some refs to '{}'", bare.display()),
        ),
        (
            "an SSH refusal",
            gitturtle_core::WriteCommand::Fetch {
                remote: "guarded".into(),
                prune: false,
            },
            "Permission denied (publickey).",
            "fatal: Could not read from remote repository.".to_owned(),
        ),
    ] {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| app.write(command, "Writing…", window, cx))
        });
        wait_until(cx, &app, "the write's failure", |app| {
            app.operation_busy.is_none() && app.operation_error.is_some()
        });
        land_every_reply(&app, cx);
        draw(cx);
        assert_eq!(
            super::super::BANNER_DRAWN
                .with_borrow(Clone::clone)
                .as_deref(),
            Some(drawn.as_str()),
            "{case}"
        );
        let report = app
            .read_with(cx, |app, _| app.operation_error_text())
            .expect("the report");
        assert!(report.contains(reported), "{case}: {report}");
    }
    drop(fixture);
}

/// A quiet read that cannot read its scope draws the line its failure
/// carries, in the sentence that says the history is retained: flattened
/// to a string on the worker, the banner showed core's "Git history read
/// failed:" and the first line Git wrote, a `hint:` in a repository with
/// a grafts file, and lost what failed and the sentence's end. Only our
/// words are asserted, since Git's differ by release and platform. The
/// whole report stays behind Details….
#[gpui::test]
async fn a_retained_scope_read_draws_git_s_failing_line(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let commit = |parent: &str, message: &str| {
        let output = fixture_git_output(
            &root,
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit-tree",
                "main^{tree}",
                "-p",
                parent,
                "-m",
                message,
            ],
        );
        assert!(output.status.success(), "commit-tree");
        String::from_utf8(output.stdout)
            .expect("an object name")
            .trim()
            .to_owned()
    };
    let parent = commit("main", "parent");
    let tip = commit(&parent, "tip");
    fixture_git(&root, &["branch", "departing", &tip]);
    scope_history(
        &app,
        cx,
        "departing",
        worker::Scope::Branch {
            name: "departing".into(),
            remote: false,
        },
    )
    .await;
    // The missing object fails the read on any Git; the grafts file opens
    // its output with a `hint:` where the release prints one.
    let git_dir = root.join(".git");
    std::fs::create_dir_all(git_dir.join("info")).expect("the info folder");
    std::fs::write(git_dir.join("info/grafts"), "").expect("a grafts file");
    std::fs::remove_file(
        git_dir
            .join("objects")
            .join(&parent[..2])
            .join(&parent[2..]),
    )
    .expect("the parent's loose object");
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.write(
                gitturtle_core::WriteCommand::CreateBranch {
                    name: "unrelated".into(),
                    start_point: None,
                },
                "Writing…",
                window,
                cx,
            )
        })
    });
    wait_until(cx, &app, "the quiet read's report", |app| {
        app.operation_busy.is_none()
            && app
                .operation_error
                .as_deref()
                .is_some_and(|error| error.starts_with("History scope changed: "))
    });
    draw(cx);
    const OPENS: &str = "History scope changed: ";
    const ENDS: &str =
        ". The displayed history is retained; choose a current branch to browse its history.";
    let drawn = super::super::BANNER_DRAWN
        .with_borrow(Clone::clone)
        .expect("the banner is drawn");
    let line = drawn
        .strip_prefix(OPENS)
        .and_then(|rest| rest.strip_suffix(ENDS))
        .unwrap_or_else(|| panic!("our sentence around the line: {drawn}"));
    assert!(!line.is_empty(), "{drawn}");
    assert!(!line.starts_with("hint:"), "{drawn}");
    assert!(!line.contains("Git history read failed"), "{drawn}");
    let report = app
        .read_with(cx, |app, _| app.operation_error_text())
        .expect("the report");
    assert!(
        report.starts_with("History scope changed: Git history read failed: "),
        "{report}"
    );
    assert!(report.ends_with(ENDS), "{report}");
    assert!(report.contains(line), "the line is the report's: {report}");
}

/// A navigator folder's name counts its branches with their noun, read
/// from the tree item the navigator draws, as its node is written: a
/// folder holding one branch reads "Expand feature · 1 branch", where it
/// read "1 branches", and one holding two "Expand release · 2 branches".
#[gpui::test]
async fn a_folder_counts_one_branch_as_one(cx: &mut TestAppContext) {
    use crate::native_accessibility::written;
    let (fixture, app, cx) = history_window_from(cx, &history_script(2, 1)).await;
    let repository = app.read_with(cx, |app, _| app.path.clone().unwrap());
    for branch in ["feature/one", "release/one", "release/two"] {
        fixture_git(&repository, &["branch", branch]);
    }
    press_refresh(&app, cx).await;
    written::forget();
    draw(cx);
    for (folder, expected) in [
        ("feature", "Expand feature · 1 branch"),
        ("release", "Expand release · 2 branches"),
    ] {
        let index = app
            .read_with(cx, |app, _| {
                app.nav_rows
                    .iter()
                    .position(|row| matches!(row, NavRow::Folder { label, .. } if label == folder))
            })
            .unwrap_or_else(|| panic!("the {folder} folder"));
        let id = app.read_with(cx, |app, _| app.nav_row_key(index).to_string());
        let node = written::get(&id)
            .unwrap_or_else(|| panic!("the {folder} folder's row is drawn"))
            .node;
        assert_eq!(node.role(), gpui::accesskit::Role::TreeItem, "{folder}");
        assert_eq!(node.label(), Some(expected), "{folder}");
    }
    drop(fixture);
}

/// A History search's count agrees with its noun: one matching commit
/// reads "1 commit" in the scope toolbar, where it read "1 commits".
#[gpui::test]
async fn a_search_counts_one_commit_as_one(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &history_script(3, 1)).await;
    cx.simulate_resize(size(px(1480.), px(980.)));
    draw(cx);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.search.update(cx, |input, cx| {
                input.set_value("fixture notes 1", window, cx)
            });
            app.history_query_changed(window, cx);
        })
    });
    wait_until(cx, &app, "the search to finish", |app| {
        app.history_search_active() && !app.history_search_pending()
    });
    draw(cx);
    assert_eq!(
        app.read_with(cx, |app, _| app.visible.len()),
        1,
        "one match"
    );
    assert!(
        cx.debug_bounds("history-scope-count").is_some(),
        "the count is drawn"
    );
    let count = SCOPE_COUNT.with(|cache| cache.borrow().as_ref().map(|(_, text, _)| text.clone()));
    assert_eq!(count.as_deref(), Some("1 commit"));
}

#[gpui::test]
async fn a_narrow_window_centers_the_search_empty_state_in_view(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window(cx).await;
    // Half of a 1690 px tiled display, where the columns scroll sideways.
    cx.simulate_resize(size(px(845.), px(980.)));
    draw(cx);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.search.update(cx, |input, cx| {
                input.set_value("no such commit", window, cx)
            });
            app.history_query_changed(window, cx);
        })
    });
    wait_until(cx, &app, "the search to finish", |app| {
        app.history_search_empty()
            .is_some_and(|(title, _)| title == "No matching commits")
    });
    app.read_with(cx, |app, _| {
        assert!(
            app.history_column_layout().content_width + app.history_metrics.get().insets()
                > app.history_width
        );
    });
    let list = cx.debug_bounds("history-scope-toolbar").unwrap();
    let state = cx.debug_bounds("history-empty-state").unwrap();
    assert!(
        state.left() >= list.left() && state.right() <= list.right(),
        "empty state {state:?} outside the visible list {list:?}"
    );
}

#[gpui::test]
async fn search_under_a_vanished_scope_reports_the_scope_change(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window(cx).await;
    let repository = app.read_with(cx, |app, _| app.path.clone().unwrap());
    fixture_git(&repository, &["branch", "departing"]);
    scope_history(
        &app,
        cx,
        "departing",
        worker::Scope::Branch {
            name: "departing".into(),
            remote: false,
        },
    )
    .await;
    fixture_git(&repository, &["branch", "-D", "departing"]);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.search
                .update(cx, |input, cx| input.set_value("fixture", window, cx));
            app.history_query_changed(window, cx);
        })
    });
    wait_until(cx, &app, "the search reply", |app| {
        app.history_search_empty()
            .is_some_and(|(title, _)| title == "Search could not complete")
    });
    app.read_with(cx, |app, _| {
        let (_, description) = app.history_search_empty().unwrap();
        assert!(
            description.starts_with("History scope changed: Local branch 'departing'"),
            "{description}"
        );
        assert_eq!(app.error, None, "never 'Could not open repository'");
        let tab = &app.repository_tabs.tabs[app.repository_tabs.active.unwrap()];
        assert_eq!(tab.error, None);
    });
}

/// With Working Changes focused, Copy Selected List Item takes every
/// selected file's path once, in list order; a message selection made in
/// History before opening Working Changes no longer wins.
#[gpui::test]
async fn working_list_copy_takes_the_selected_paths(cx: &mut TestAppContext) {
    use crate::commit_message::tests::{copy_chord, message_selection};
    use gitturtle_core::ChangeArea;
    let (_fixture, app, cx) = history_window(cx).await;
    let root = cx.read(|cx| app.read(cx).repository.as_ref().unwrap().path().to_owned());
    std::fs::write(root.join("notes.txt"), "staged\n").unwrap();
    let added = std::process::Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(["add", "notes.txt"])
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env_remove("GIT_DIR")
        .env_remove("GIT_INDEX_FILE")
        .env(
            crate::test_support::git_fixture::FSYNC_NONE_ENV.0,
            crate::test_support::git_fixture::FSYNC_NONE_ENV.1,
        )
        .output()
        .unwrap();
    assert!(added.status.success());
    std::fs::write(root.join("notes.txt"), "staged\nand edited\n").unwrap();
    std::fs::create_dir(root.join("dir")).unwrap();
    std::fs::write(root.join("dir/東京 notes.txt"), "new\n").unwrap();

    cx.update(|_, cx| shortcuts::bind_keys(cx));
    let selection = message_selection(&app, cx);
    cx.update(|window, cx| selection.select_all(window, cx));
    draw(cx);
    assert_eq!(copy_chord(cx), "fixture notes");
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    settle(&app, cx).await;
    let choose = |cx: &mut VisualTestContext, path: &str, area: ChangeArea, toggle: bool| {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                let index = app
                    .work_status
                    .as_ref()
                    .unwrap()
                    .entries
                    .iter()
                    .position(|entry| entry.path == std::path::Path::new(path))
                    .unwrap();
                app.choose_working_selection(index, area, toggle, false, window, cx);
                window.focus(&app.file_focus, cx);
            })
        });
        draw(cx);
    };

    choose(cx, "notes.txt", ChangeArea::Unstaged, false);
    assert_eq!(copy_chord(cx), "notes.txt");
    choose(cx, "notes.txt", ChangeArea::Staged, true);
    choose(cx, "dir/東京 notes.txt", ChangeArea::Unstaged, true);
    assert_eq!(copy_chord(cx), "notes.txt\ndir/東京 notes.txt");
}

#[gpui::test]
async fn sidebar_tags_and_stashes_collapse_by_default_and_expand_on_toggle_or_filter(
    cx: &mut TestAppContext,
) {
    use crate::tags::tests::{git, tagged_repository};
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    git(repo.path(), &["tag", "v1.2.3"]);
    std::fs::write(repo.path().join("notes.txt"), "stashed edit\n").unwrap();
    git(
        repo.path(),
        &["stash", "push", "--include-untracked", "-m", "wip-sidebar"],
    );

    let (app, cx) = opened_repository_window(cx, &repo).await;
    draw(cx);

    let initial_rows = app.read_with(cx, |app, _| app.nav_rows.len());
    let has_tag_toggle = app.read_with(cx, |app, _| {
        app.nav_rows.iter().any(|row| {
            matches!(
                row,
                crate::NavRow::SectionToggle {
                    key: "section:tags",
                    expanded: false,
                    ..
                }
            )
        })
    });
    let has_stash_toggle = app.read_with(cx, |app, _| {
        app.nav_rows.iter().any(|row| {
            matches!(
                row,
                crate::NavRow::SectionToggle {
                    key: "section:stashes",
                    expanded: false,
                    ..
                }
            )
        })
    });
    assert!(
        has_tag_toggle,
        "TAGS section appears collapsed by default (tags={}, stashes={}, commits={}, error={:?}, loading={:?})",
        app.read_with(cx, |a, _| a.tags.len()),
        app.read_with(cx, |a, _| a.stashes.len()),
        app.read_with(cx, |a, _| a.commits.len()),
        app.read_with(cx, |a, _| a.error.clone()),
        app.read_with(cx, |a, _| a.loading),
    );
    assert!(
        has_stash_toggle,
        "STASHES section appears collapsed by default"
    );
    assert!(
        app.read_with(cx, |app, _| {
            !app.nav_rows
                .iter()
                .any(|row| matches!(row, crate::NavRow::Tag(_) | crate::NavRow::Stash(_)))
        }),
        "collapsed sections hide child tag/stash rows"
    );

    cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.expanded_folders.insert("section:tags".into());
            app.expanded_folders.insert("section:stashes".into());
            app.rebuild_navigation(cx);
            cx.notify();
        });
    });
    draw(cx);
    assert!(
        app.read_with(cx, |app, _| app.nav_rows.len() > initial_rows),
        "expanding adds tag and stash rows"
    );
    assert!(
        app.read_with(cx, |app, _| {
            app.nav_rows
                .iter()
                .any(|row| matches!(row, crate::NavRow::Tag(_)))
                && app
                    .nav_rows
                    .iter()
                    .any(|row| matches!(row, crate::NavRow::Stash(_)))
        }),
        "expanded sidebar lists tag and stash items"
    );

    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.expanded_folders.remove("section:tags");
            app.expanded_folders.remove("section:stashes");
            app.nav_search
                .update(cx, |input, cx| input.set_value("v1.2.3", window, cx));
            app.rebuild_navigation(cx);
            cx.notify();
        });
    });
    draw(cx);
    assert!(
        app.read_with(cx, |app, _| {
            app.nav_rows
                .iter()
                .any(|row| matches!(row, crate::NavRow::Tag(i) if app.tags[*i].name == "v1.2.3"))
        }),
        "sidebar search auto-expands matching tag"
    );
}

/// The navigation hint and tree name use the platform's Enter/Return key
/// name (`shortcuts::ENTER`), matching the rest of the workspace.
#[test]
fn nav_copy_uses_platform_enter_key_name() {
    let enter = crate::shortcuts::ENTER;
    let [first, _second] = super::super::nav_hint_lines();
    assert_eq!(first, format!("Arrows browse · {enter} filters or opens."));
    let tree = super::super::nav_tree_label();
    assert!(tree.contains(&format!("{enter} activates;")), "{tree}");
    if cfg!(target_os = "macos") {
        assert!(!first.contains("Enter"), "{first}");
        assert!(!tree.contains("Enter"), "{tree}");
    }
}
