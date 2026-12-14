//! Find bar layout, split-bar sharing, and GPUI tests.

use crate::diff_view::{self, DiffView, painted_rows};
use crate::editor_find::*;
use crate::split_diff::{self, SplitView};
use core::prelude::v1::test;
use gitturtle_diff_model::{patch::PatchPresentation, split_diff::SplitPresentation};
use gitturtle_ui::{
    appearance::{self, ThemeChoiceExt as _},
    focus_ring::FocusRing,
    test_support::{draw, sweep},
    text_layout::{laid_out_text_width, line_key_reads, line_widths, shaped_width},
};
use gpui_kit::{
    self as gpui,
    component::{Root, input::EditorState},
    *,
};
use std::{cell::RefCell, rc::Rc, sync::Arc};

/// How far apart two drawn edges may read and still meet: layout draws
/// each on the test window's half pixels.
const EDGE: Pixels = px(0.5);

/// The find bar's controls, by debug selector.
const PARTS: [&str; 5] = [
    "file-find-field",
    "close-file-find",
    "file-find-match-case",
    "previous-file-match",
    "next-file-match",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum TextMode {
    Unified,
    Split,
}

struct TestFindHost {
    mode: TextMode,
    patch_editor: Entity<EditorState>,
    patch_view: Entity<DiffView>,
    split_view: Entity<SplitView>,
}

impl TestFindHost {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let old: String = (0..=5)
            .map(|line| format!("Line {line} of draft 10\n"))
            .collect();
        let new: String = (0..=6)
            .map(|line| format!("Line {line} of draft 11\n"))
            .collect();
        let patch = format!(
            "diff --git a/README.md b/README.md\n\
             --- a/README.md\n\
             +++ b/README.md\n\
             @@ -1,6 +1,7 @@\n\
             {}{}",
            (0..=5)
                .map(|line| format!("-Line {line} of draft 10\n"))
                .collect::<String>(),
            (0..=6)
                .map(|line| format!("+Line {line} of draft 11\n"))
                .collect::<String>(),
        );
        let presentation = PatchPresentation::prepare(&patch);
        let (patch_editor, _) =
            crate::text::editor_with_decorations(&patch, "diff", Some(&presentation), window, cx);
        let patch_view = diff_view::new(patch_editor.clone(), &presentation, window, cx);
        let split_presentation = Arc::new(SplitPresentation::prepare(&old, &new, &presentation));
        let split_view = split_diff::new_with_partial(
            split_presentation,
            None,
            "markdown",
            FocusRing::default(),
            window,
            cx,
        );
        Self {
            mode: TextMode::Unified,
            patch_editor,
            patch_view,
            split_view,
        }
    }
}

impl Render for TestFindHost {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let sidebar = if f32::from(window.viewport_size().width) >= 900. {
            px(320.)
        } else {
            px(240.)
        };
        let content = match self.mode {
            TextMode::Unified => div()
                .flex_1()
                .min_w(px(0.))
                .h_full()
                .child(self.patch_view.clone()),
            TextMode::Split => div()
                .flex_1()
                .min_w(px(0.))
                .h_full()
                .child(self.split_view.clone()),
        };
        div()
            .size_full()
            .flex()
            .flex_row()
            .child(div().w(sidebar).h_full())
            .child(content)
    }
}

async fn compare_host(cx: &mut TestAppContext) -> (Entity<TestFindHost>, &mut VisualTestContext) {
    cx.executor().allow_parking();
    cx.update(gpui_kit::init);
    let captured: Rc<RefCell<Option<Entity<TestFindHost>>>> = Default::default();
    let observed = Rc::clone(&captured);
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let host = cx.new(|cx| TestFindHost::new(window, cx));
        *captured.borrow_mut() = Some(host.clone());
        Root::new(host, window, cx)
    });
    let host = observed.borrow_mut().take().unwrap();
    sweep::prepare_window(cx);
    cx.simulate_resize(size(px(1480.), px(490.)));
    frame(cx);
    (host, cx)
}

fn frame(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
    cx.executor().run_until_parked();
}

fn at_scale(cx: &mut VisualTestContext, scale: f32) {
    cx.update(|window, _| window.set_scale_factor(scale));
    frame(cx);
}

/// Shows Compare's text in `mode` in a `width` × 490 window and opens Find
/// over its first editor, as Primary+F there does.
fn open_find(host: &Entity<TestFindHost>, cx: &mut VisualTestContext, mode: TextMode, width: f32) {
    open_find_on(host, cx, mode, 0, width);
}

/// [`open_find`] over the editor of Split's `side`, Before's or After's,
/// or the unified patch's.
fn open_find_on(
    host: &Entity<TestFindHost>,
    cx: &mut VisualTestContext,
    mode: TextMode,
    side: usize,
    width: f32,
) {
    cx.simulate_resize(size(px(width), px(490.)));
    cx.update(|_, cx| {
        host.update(cx, |host, cx| {
            host.mode = mode;
            cx.notify();
        })
    });
    cx.run_until_parked();
    frame(cx);
    frame(cx);
    let editor = cx.update(|_, cx| {
        let host = host.read(cx);
        match mode {
            TextMode::Split => host.split_view.read(cx).editors()[side].clone(),
            TextMode::Unified => host.patch_editor.clone(),
        }
    });
    let focus = cx.update(|_, cx| editor.focus_handle(cx));
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.dispatch_action(gpui_kit::component::input::Search);
    frame(cx);
}

/// Where `part` was drawn, which it must be.
fn drawn(cx: &mut VisualTestContext, part: &'static str, at: &str) -> Bounds<Pixels> {
    cx.debug_bounds(part)
        .unwrap_or_else(|| panic!("{at}: {part} is drawn"))
}

/// Every width where `FindBar` changes the forms it draws keeps the gaps
/// [`Widths::plan`] budgets for between them (`Forms::line`): layout draws
/// one line of the form the plan chose as wide as the plan reckoned it
/// ([`DRAWN_WIDTHS`]), the field holds its floor inside its bounds, Close
/// ends inside the bar's padding, and a device pixel narrower the bar gives
/// that form up, at 13 and 18 pt and at display scales 1.2 and 1.25.
/// [`Forms::plan`] once used `8.` rather than the controls' `gap`,
/// overflowing and clipping Close by 1–4 px at 18 pt, and `10.` with an
/// extra gap after the count.
#[gpui::test]
async fn the_find_bar_plans_its_forms_with_the_gaps_layout_draws(cx: &mut TestAppContext) {
    let (host, cx) = compare_host(cx).await;
    let mut failures = Vec::new();
    let mut thresholds = Vec::new();
    for scale in [1.2f32, 1.25] {
        for text in [13, 18] {
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            open_find(&host, cx, TextMode::Unified, 1480.);
            // Windows are counted in device pixels.
            let width = |n: i32| n as f32 / scale;
            let forms_at = |n: i32, cx: &mut VisualTestContext| {
                cx.simulate_resize(size(px(width(n)), px(490.)));
                at_scale(cx, scale);
                DRAWN_FORMS
                    .with_borrow(|drawn| *drawn)
                    .map(|(forms, _, lines)| (forms, lines))
                    .expect("the controls are laid out")
            };
            let (narrow, wide) = ((461. * scale) as i32, (1480. * scale) as i32);
            let step = (16. * scale) as i32;
            let mut wider = (wide, forms_at(wide, cx));
            let mut n = wide - step;
            while n >= narrow {
                let here = forms_at(n, cx);
                if here != wider.1 {
                    // The narrowest window that keeps the wider form.
                    let (mut lo, mut hi) = (n, wider.0);
                    while hi - lo > 1 {
                        let middle = lo + (hi - lo) / 2;
                        if forms_at(middle, cx) == wider.1 {
                            hi = middle;
                        } else {
                            lo = middle;
                        }
                    }
                    // The room inside the bar's inset a device pixel
                    // narrower, where the bar gives the form up.
                    forms_at(hi - 1, cx);
                    let inset = cx.update(|window, _| {
                        window.pixel_snap(appearance::ui_size(appearance::PANE_INSET))
                    });
                    let narrower = cx
                        .debug_bounds("file-find-bar")
                        .expect("the bar is drawn")
                        .size
                        .width
                        - inset * 2.;
                    let (forms, lines) = forms_at(hi, cx);
                    if lines == 1 {
                        let at = format!("scale {scale}, {text} pt, {forms:?} in {}", width(hi));
                        let widths = DRAWN_WIDTHS
                            .with_borrow(|drawn| *drawn)
                            .expect("the controls are laid out");
                        let line = [
                            "file-find-field",
                            "file-find-match-case",
                            "file-find-count",
                            "previous-file-match",
                            "next-file-match",
                            "close-file-find",
                        ]
                        .map(|part| drawn(cx, part, &at));
                        let gaps = line
                            .windows(2)
                            .map(|pair| pair[1].left() - pair[0].right())
                            .fold(Pixels::ZERO, |sum, gap| sum + gap);
                        let [field, case, _, previous, next, close] = line;
                        let laid_out = widths.floor
                            + case.size.width
                            + widths.count
                            + previous.size.width
                            + next.size.width
                            + close.size.width
                            + gaps;
                        let planned = widths.line(forms);
                        let bar = drawn(cx, "file-find-bar", &at);
                        thresholds.push(format!(
                            "{at}: {planned:?}, drawn {laid_out:?}, {narrower:?} a device \
                             pixel narrower"
                        ));
                        // The plan keeps the form wherever the room
                        // drawn holds it, so the field takes beyond its
                        // floor, with what the count leaves of its room,
                        // only what that device pixel gave up.
                        if (planned - laid_out).abs() > px(0.01)
                            || field.size.width < widths.floor - px(0.01)
                            || narrower >= planned - px(0.01)
                            || close.right() > bar.right() - inset + px(0.01)
                        {
                            failures.push(format!(
                                "{at}: the plan's line is {planned:?} and layout draws \
                                 {laid_out:?} with gaps of {gaps:?}; the field \
                                 {field:?} keeps its {:?} floor; a device pixel \
                                 narrower the room is {narrower:?}, under the line; and \
                                 Close {close:?} ends inside the bar {bar:?}'s \
                                 {inset:?} inset",
                                widths.floor
                            ));
                        }
                    }
                }
                wider = (n, here);
                n -= step;
            }
            cx.simulate_keystrokes("escape");
            frame(cx);
        }
    }
    cx.update(|window, cx| {
        window.set_scale_factor(2.);
        appearance::apply_text_sizes(13, 12, window, cx)
    });
    eprintln!("thresholds:\n{}", thresholds.join("\n"));
    assert!(
        thresholds.len() >= 8,
        "the walk meets the one-line forms' changes: {thresholds:?}"
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Pastes `text` into the focused field, as Primary+V does, in one edit.
fn paste(cx: &mut VisualTestContext, text: &str) {
    let item = gpui_kit::ClipboardItem::new_string(text.to_owned());
    cx.update(|_, cx| cx.write_to_clipboard(item));
    cx.dispatch_action(gpui_kit::component::input::Paste);
    frame(cx);
}

/// The carets the last frame painted, in the window's pixels: quads in
/// the kit's caret colour, as wide as its caret.
fn painted_carets(cx: &mut VisualTestContext) -> Vec<Bounds<Pixels>> {
    let caret =
        cx.read(|cx| gpui_kit::Background::from(gpui_kit::component::Theme::global(cx).caret));
    cx.update(|window, _| {
        let scale = window.scale_factor();
        let width = 1. * scale;
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| {
                quad.background == caret && (quad.bounds.size.width.as_f32() - width).abs() < 0.01
            })
            .map(|quad| {
                let bounds = quad.bounds;
                Bounds::new(
                    point(
                        px(bounds.origin.x.as_f32() / scale),
                        px(bounds.origin.y.as_f32() / scale),
                    ),
                    size(
                        px(bounds.size.width.as_f32() / scale),
                        px(bounds.size.height.as_f32() / scale),
                    ),
                )
            })
            .collect()
    })
}

/// Find reopened over a query wider than its field selects the whole
/// query and shows it from its start, its caret there inside the field,
/// in the first frame it draws, at 13 and 18 pt, as a macOS find field
/// shows its query when Command-F returns to it: here the query was typed
/// in a 1,480 px window, its field following the caret to the query's
/// end, and Find closed and reopened in a 640 px one. Selected from its
/// start, the query kept the view it closed with, which the kit does not
/// follow a whole selection out of, and the caret, at the query's end,
/// stood past the narrower field's end.
#[gpui::test]
async fn find_reopened_over_a_wide_query_shows_it_selected_from_its_start(cx: &mut TestAppContext) {
    let (host, cx) = compare_host(cx).await;
    // The caret is drawn only in the active window.
    cx.update(|window, _| window.activate_window());
    let query = "zq ".repeat(100);
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        let at = format!("{text} pt, Find reopened in 640 × 490");
        open_find(&host, cx, TextMode::Unified, 1480.);
        paste(cx, &query);
        cx.simulate_keystrokes("escape");
        frame(cx);
        cx.simulate_resize(size(px(640.), px(490.)));
        frame(cx);
        cx.dispatch_action(gpui_kit::component::input::Search);
        frame(cx);
        let field = drawn(cx, "file-find-field", &at);
        let wide = cx.update(|window, _| {
            laid_out_text_width(
                line_widths(&[(query.as_str(), window.rem_size() * 0.875)], window),
                window,
            )
        });
        assert!(
            wide > field.size.width,
            "{at}: the query, {wide:?} wide, overflows the field {field:?}"
        );
        let carets = painted_carets(cx);
        assert!(
            carets.len() == 1
                && carets[0].left() >= field.left()
                && carets[0].right() <= field.right(),
            "{at}: one caret is drawn, inside the field {field:?}: {carets:?}"
        );
        let editor = cx.update(|_, cx| host.read(cx).patch_editor.clone());
        let selected = cx.update(|_, cx| {
            let bar = panel(&editor, cx).expect("the find bar");
            let query = bar.read(cx).query.read(cx);
            (query.selected_range(), query.cursor())
        });
        assert_eq!(
            selected,
            (0..query.len(), 0),
            "{at}: the whole query is selected, the caret at its start"
        );
        assert!(
            carets[0].right() <= field.left() + field.size.width / 2.,
            "{at}: the caret {:?} stands at the field {field:?}'s start",
            carets[0]
        );
        cx.simulate_keystrokes("escape");
        frame(cx);
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The find bar's bounds, its parts' and how many lines they are drawn
/// on: a line's parts stand on its middle, lines a control apart.
fn drawn_lines(
    cx: &mut VisualTestContext,
    at: &str,
) -> (Bounds<Pixels>, Vec<Bounds<Pixels>>, usize) {
    let bar = drawn(cx, "file-find-bar", at);
    let parts: Vec<_> = PARTS
        .iter()
        .chain(&["file-find-count"])
        .map(|part| drawn(cx, part, at))
        .collect();
    let mut middles: Vec<f32> = parts.iter().map(|part| part.center().y.into()).collect();
    middles.sort_by(f32::total_cmp);
    let half = f32::from(appearance::ui_size(14.));
    middles.dedup_by(|below, above| *below - *above < half);
    (bar, parts, middles.len())
}

/// The find bar's height is the lines its controls are drawn on, in
/// Split at 13 and 18 pt, opened over Before, in the
/// windows a device pixel apart around each width where the bar's lines
/// change, which the walk finds by bisection: the bar's last line ends as
/// far above its 1 px rule as the first starts below its top. Layout
/// measures the bar at its unrounded width and draws it on device pixels,
/// rounding each edge, and the bar took its height from the first and its
/// lines from the second: on Before's side at 13 pt in a 572.5 × 490
/// window at the test window's scale, 2, when each side drew a bar of its
/// own, it was three lines tall and drew four, the last below its rule,
/// over the code. Across both sides now, the bar changes its lines once
/// between the walk's ends, from two to one, and is the same bar opened
/// over either side.
#[gpui::test]
async fn the_find_bar_is_as_tall_as_the_lines_it_draws(cx: &mut TestAppContext) {
    let (host, cx) = compare_host(cx).await;
    let scale = cx.update(|window, _| window.scale_factor());
    // Windows are counted in device pixels.
    let width = |n: i32| n as f32 / scale;
    let (narrow, wide) = ((461. * scale) as i32, (1480. * scale) as i32);
    let mut changes = 0;
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        open_find_on(&host, cx, TextMode::Split, 0, width(wide));
        // The lines drawn in a window `n` device pixels wide, whose
        // bar must be as tall as they are.
        let lines = |n: i32, cx: &mut VisualTestContext| {
            let at = format!("{text} pt, Before's bar in {} × 490", width(n));
            cx.simulate_resize(size(px(width(n)), px(490.)));
            frame(cx);
            let (bar, parts, lines) = drawn_lines(cx, &at);
            let top = parts
                .iter()
                .map(|part| part.top())
                .fold(bar.bottom(), Pixels::min);
            let bottom = parts
                .iter()
                .map(|part| part.bottom())
                .fold(bar.top(), Pixels::max);
            // Its padding above the first line and above its rule
            // below the last, which lines of a control's height, a
            // shorter control centred on one, cannot tell apart from
            // a missing line or an empty one.
            let (above, below) = (top - bar.top(), bar.bottom() - px(1.) - bottom);
            assert!(
                below >= -EDGE && (above - below).abs() < appearance::ui_size(14.),
                "{at}: the bar {bar:?} draws {lines} lines, its parts from {above:?} \
                 below its top to {below:?} above its rule"
            );
            lines
        };
        // Walked 16 px at a time, then bisected where the lines change.
        let step = (16. * scale) as i32;
        let mut wider = (narrow, lines(narrow, cx));
        let mut n = narrow + step;
        while n <= wide {
            let here = lines(n, cx);
            if here != wider.1 {
                let (mut lo, mut hi) = (wider.0, n);
                while hi - lo > 1 {
                    let middle = lo + (hi - lo) / 2;
                    if lines(middle, cx) == here {
                        hi = middle;
                    } else {
                        lo = middle;
                    }
                }
                for n in hi - 3..=hi + 3 {
                    lines(n, cx);
                }
                changes += 1;
            }
            wider = (n, here);
            n += step;
        }
        cx.simulate_keystrokes("escape");
        frame(cx);
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    assert!(
        changes >= 2,
        "the walk meets the bar's lines changing at both sizes: {changes}"
    );
}

/// In Split with Find open on Before, the two sides' first rows stand
/// level in every frame drawn after a resize that changes the bar's
/// lines, the first among them, at 13 and 18 pt: both sides' text starts
/// at the foot of the one bar drawn across them. When each side drew a
/// bar of its own and After's was padded a frame later from the height
/// Before's had measured, After's rows stood a line apart from Before's
/// in the first frame after the resize.
#[gpui::test]
async fn split_rows_stay_level_in_the_frame_a_resize_changes_the_find_bar(cx: &mut TestAppContext) {
    let (host, cx) = compare_host(cx).await;
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        open_find(&host, cx, TextMode::Split, 1480.);
        let sides = cx.update(|_, cx| {
            host.read(cx)
                .split_view
                .read(cx)
                .editors()
                .clone()
                .map(|editor| editor.entity_id())
        });
        let mut lines = std::collections::BTreeSet::new();
        painted_rows::watch();
        for width in [461., 1480., 640., 1480.] {
            let at = format!("{text} pt, resized to {width} × 490");
            painted_rows::take();
            cx.simulate_resize(size(px(width), px(490.)));
            draw(cx);
            let painted = painted_rows::take();
            lines.extend(DRAWN_FORMS.with_borrow(|drawn| drawn.map(|drawn| drawn.2)));
            assert!(!painted.is_empty(), "{at}: the sides are painted");
            // Each frame paints Before's rows, then After's.
            for (index, frame) in painted.chunks(2).enumerate() {
                let [(before, before_top), (after, after_top)] = frame else {
                    panic!("{at}: frame {index} paints both sides: {frame:?}");
                };
                assert_eq!([*before, *after], sides, "{at}: frame {index}'s sides");
                assert!(
                    before_top.is_some() && before_top == after_top,
                    "{at}: in frame {index} of {}, Before's first row stands at \
                     {before_top:?} and After's at {after_top:?}",
                    painted.len() / 2
                );
            }
        }
        painted_rows::stop();
        assert!(
            lines.len() > 1,
            "{text} pt: the resizes change the bar's lines: {lines:?}"
        );
        cx.simulate_keystrokes("escape");
        frame(cx);
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Split's sides share one Find bar, drawn across both in their
/// headings' row, at 13 and 18 pt: opened over Before's text it spans
/// both sides, the headings giving it their row; opened
/// over After's it closes Before's, so one bar stands there; Primary+F in
/// its field keeps it open, the field focused, and selects its whole
/// query again from wherever its caret stood; Escape in Before's text
/// closes After's bar, focus staying in that text, and the headings
/// return; and the sides' first rows stand level in every frame, through
/// resizes that change the bar's lines. On a side of its own each bar
/// took four lines in a 461 × 490 window and left no row in view.
#[gpui::test]
async fn split_sides_share_one_find_bar_across_both(cx: &mut TestAppContext) {
    let (host, cx) = compare_host(cx).await;
    // The caret is drawn only in the active window.
    cx.update(|window, _| window.activate_window());
    // Each frame paints Before's rows, then After's, level.
    let level = |at: &str, sides: [gpui_kit::EntityId; 2]| {
        let painted = painted_rows::take();
        assert!(!painted.is_empty(), "{at}: the sides are painted");
        for (index, frame) in painted.chunks(2).enumerate() {
            let [(before, before_top), (after, after_top)] = frame else {
                panic!("{at}: frame {index} paints both sides: {frame:?}");
            };
            assert_eq!([*before, *after], sides, "{at}: frame {index}'s sides");
            assert!(
                before_top.is_some() && before_top == after_top,
                "{at}: in frame {index} of {}, Before's first row stands at \
                 {before_top:?} and After's at {after_top:?}",
                painted.len() / 2
            );
        }
    };
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        open_find_on(&host, cx, TextMode::Split, 0, 1480.);
        let editors = split_editors(&host, cx);
        let sides = editors.clone().map(|editor| editor.entity_id());
        let open = |cx: &mut VisualTestContext| {
            cx.update(|_, cx| {
                editors
                    .clone()
                    .map(|editor| panel(&editor, cx).is_some_and(|bar| bar.read(cx).open))
            })
        };
        // The bar spans both sides, standing on them.
        let spans = |at: &str, cx: &mut VisualTestContext| {
            let bar = drawn(cx, "file-find-bar", at);
            let before = drawn(cx, "split-text-0", at);
            let after = drawn(cx, "split-text-1", at);
            assert!(
                (bar.left() - before.left()).abs() <= EDGE
                    && (bar.right() - after.right()).abs() <= px(1.) + EDGE
                    && (bar.bottom() - before.top()).abs() <= EDGE
                    && (bar.bottom() - after.top()).abs() <= EDGE,
                "{at}: the bar {bar:?} spans Before {before:?} and After {after:?}, \
                 standing on both"
            );
        };
        let at = format!("{text} pt, Find opened over Before");
        assert_eq!(open(cx), [true, false], "{at}: Before's bar is open");
        spans(&at, cx);
        open_find_on(&host, cx, TextMode::Split, 1, 1480.);
        let at = format!("{text} pt, Find opened over After");
        assert_eq!(
            open(cx),
            [false, true],
            "{at}: After's bar replaces Before's"
        );
        spans(&at, cx);
        // Primary+F in the field, its caret at the end of a query wider
        // than the field, which follows the caret there, selects the
        // whole query again and shows it from its start, as from the
        // text: the bar, which stands outside the text's element, takes
        // the key itself.
        let query = "zq ".repeat(100);
        paste(cx, &query);
        cx.simulate_keystrokes("end");
        frame(cx);
        let field = drawn(cx, "file-find-field", &at);
        let reading = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                let bar = panel(&editors[1], cx).expect("After's bar");
                let query = bar.read(cx).query.read(cx);
                (
                    query.selected_range(),
                    query.cursor(),
                    query.focus_handle(cx).is_focused(window),
                )
            })
        };
        assert_eq!(
            reading(cx),
            (query.len()..query.len(), query.len(), true),
            "{at}: the caret stands at the query's end"
        );
        let carets = painted_carets(cx);
        assert!(
            carets.len() == 1 && carets[0].left() >= field.left() + field.size.width / 2.,
            "{at}: the field shows the query's end, its caret {carets:?} there"
        );
        cx.dispatch_action(gpui_kit::component::input::Search);
        frame(cx);
        assert!(
            reading(cx) == (0..query.len(), 0, true) && open(cx) == [false, true],
            "{text} pt: Primary+F in the field keeps After's bar open, its field focused, \
             its whole query selected, the caret at its start: {:?}",
            reading(cx)
        );
        let carets = painted_carets(cx);
        assert!(
            carets.len() == 1
                && carets[0].left() >= field.left()
                && carets[0].right() <= field.left() + field.size.width / 2.,
            "{text} pt: the field shows the query from its start, its caret {carets:?} \
             there, in {field:?}"
        );
        painted_rows::watch();
        for width in [461., 1480., 640., 1480.] {
            cx.simulate_resize(size(px(width), px(490.)));
            draw(cx);
            level(&format!("{text} pt, resized to {width} × 490"), sides);
        }
        // Escape in Before's text closes the bar After opened.
        let before_focus = cx.update(|_, cx| editors[0].focus_handle(cx));
        cx.update(|window, cx| window.focus(&before_focus, cx));
        painted_rows::take();
        cx.simulate_keystrokes("escape");
        draw(cx);
        level(&format!("{text} pt, as the bar closes"), sides);
        painted_rows::stop();
        assert_eq!(open(cx), [false, false], "{text} pt: Escape closes the bar");
        assert!(
            cx.update(|window, _| before_focus.is_focused(window)),
            "{text} pt: focus stays in Before's text"
        );
        assert!(
            cx.debug_bounds("file-find-bar").is_none(),
            "{text} pt: no bar is drawn"
        );
        let heights = cx.update(|_, cx| editors.clone().map(|editor| panel_height(&editor, cx)));
        assert_eq!(heights, [px(0.); 2], "{text} pt: both bars closed");
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The editors of Split's sides, Before's and After's.
fn split_editors(
    host: &Entity<TestFindHost>,
    cx: &mut VisualTestContext,
) -> [Entity<EditorState>; 2] {
    cx.update(|_, cx| host.read(cx).split_view.read(cx).editors().clone())
}

/// What a frame painted on a find bar's rule, in device pixels.
struct PaintedRule {
    /// Where the border colour runs across the bar's foot.
    rule: Option<Bounds<ScaledPixels>>,
    /// What the accent colour paints on the bar's foot.
    marks: Vec<Mark>,
}

/// The accent on a bar's rule: where it is drawn, and what the frame
/// painted over it after it.
#[derive(Debug)]
struct Mark {
    drawn: Bounds<ScaledPixels>,
    covered: Vec<Bounds<ScaledPixels>>,
}

/// The rule the bar drawn at `bar` paints across its foot in `border`,
/// and what `accent` paints there, as `window`'s last frame painted them
/// in its order: a quad paints its bounds within its mask, which narrows
/// a border's quads to their strips, over every quad before it.
fn painted_rule(
    window: &Window,
    bar: Bounds<Pixels>,
    [accent, border]: [gpui_kit::Hsla; 2],
) -> PaintedRule {
    let scale = window.scale_factor();
    let quads = window.painted_quads();
    // What a quad may paint: its bounds within its mask, which narrows a
    // border's quads to their strips and a device pixel inside them.
    let area = |quad: &gpui_kit::Quad| quad.bounds.intersect(&quad.content_mask.bounds);
    // The rows it paints at its foot: a fill's whole area, a border's
    // bottom edge.
    let foot = |quad: &gpui_kit::Quad| {
        let bounds = quad.bounds;
        let edge = point(bounds.left(), bounds.bottom() - quad.border_widths.bottom);
        let drawn = if quad.background.is_transparent() {
            Bounds::from_corners(edge, bounds.bottom_right())
        } else {
            bounds
        };
        drawn.intersect(&quad.content_mask.bounds)
    };
    // A fill's colour, or a border's where the quad has no fill.
    let colour = |quad: &gpui_kit::Quad| {
        if quad.background.is_transparent() {
            Some(quad.border_color)
        } else {
            quad.background.as_solid()
        }
    };
    let bar = bar.scale(scale);
    // Within a logical pixel of the bar's foot, no taller than two.
    let at_foot = |drawn: &Bounds<ScaledPixels>| {
        !drawn.is_empty()
            && (drawn.bottom().as_f32() - bar.bottom().as_f32()).abs() <= scale
            && drawn.size.height.as_f32() <= scale * 2.
            && drawn.left().as_f32() >= bar.left().as_f32() - scale
            && drawn.right().as_f32() <= bar.right().as_f32() + scale
    };
    let rule = quads
        .iter()
        .map(|quad| (colour(quad), foot(quad)))
        .find(|(colour, drawn)| {
            *colour == Some(border)
                && at_foot(drawn)
                && drawn.size.width.as_f32() >= bar.size.width.as_f32() - scale
        })
        .map(|(_, drawn)| drawn);
    let marks = quads
        .iter()
        .enumerate()
        .filter(|(_, quad)| colour(quad) == Some(accent) && at_foot(&foot(quad)))
        .map(|(at, quad)| {
            let drawn = foot(quad);
            let covered = quads[at + 1..]
                .iter()
                .map(area)
                .filter(|over| over.intersects(&drawn))
                .collect();
            Mark { drawn, covered }
        })
        .collect();
    PaintedRule { rule, marks }
}

/// The shared bar marks the side it searches in every state: that
/// side's half of its 1 px rule is painted in the accent colour, the
/// other half not, opened over Before and over After, with a query that
/// matches nothing, in 461 and 1,480 px windows at display scales 2 and
/// 1.2, on the rule's own device pixel rows inside the bar with nothing
/// painted over it (a child of the bar, it lay under the bar's rule,
/// which a box paints after its children, and never showed natively);
/// and its empty field
/// names that side whole, "Find in Before" or, where that does not fit
/// the field, "Before", as at the width where the bar has just become
/// one line, its field near its floor, reporting the whole form to
/// assistive technology there. With a query typed, the headings hidden,
/// nothing said which side the bar searched, and "Find in Before" was
/// cut at that width.
#[gpui::test]
async fn the_shared_bar_marks_and_names_the_side_it_searches(cx: &mut TestAppContext) {
    let (host, cx) = compare_host(cx).await;
    cx.update(|_, cx| appearance::ThemeChoice::Midnight.apply(None, cx));
    let colours = cx.update(|_, cx| {
        let palette = appearance::palette(cx);
        [palette.accent, palette.border].map(|colour| gpui_kit::Hsla::from(rgb(colour)))
    });
    open_find_on(&host, cx, TextMode::Split, 0, 1480.);
    let editors = split_editors(&host, cx);
    cx.simulate_keystrokes("escape");
    frame(cx);
    for scale in [2., 1.2] {
        for (side, name) in [(0, "Before"), (1, "After")] {
            for width in [461., 1480.] {
                let at = format!("scale {scale}, Find over {name} in {width} × 490");
                open_find_on(&host, cx, TextMode::Split, side, width);
                // A resize takes the test display's scale, 2.
                cx.update(|window, _| window.set_scale_factor(scale));
                paste(cx, "no such text");
                draw(cx);
                let bar = drawn(cx, "file-find-bar", &at);
                let sides = ["split-text-0", "split-text-1"].map(|text| drawn(cx, text, &at));
                let empty = cx.update(|_, cx| {
                    let bar = panel(&editors[side], cx).expect("the bar");
                    bar.read(cx).reading(cx).2
                });
                assert!(empty, "{at}: the query matches nothing");
                let PaintedRule { rule, marks } =
                    cx.update(|window, _| painted_rule(window, bar, colours));
                let rule = rule.unwrap_or_else(|| panic!("{at}: the bar {bar:?} draws a rule"));
                let [mark] = marks.as_slice() else {
                    panic!("{at}: one accent mark on the rule {rule:?}: {marks:?}");
                };
                // In device pixels, as painted.
                let (searched, bar) = (sides[side].scale(scale), bar.scale(scale));
                let edge = EDGE.as_f32() * scale;
                let f = ScaledPixels::as_f32;
                assert!(
                    mark.drawn.top() == rule.top() && mark.drawn.bottom() == rule.bottom(),
                    "{at}: the mark {mark:?} is drawn on the rule's rows, {rule:?}"
                );
                assert!(
                    f(mark.drawn.top()) >= f(bar.top()) - edge
                        && f(mark.drawn.bottom()) <= f(bar.bottom()) + edge
                        && (f(mark.drawn.left()) - f(searched.left())).abs() <= edge
                        && (f(mark.drawn.right()) - f(searched.right())).abs() <= scale + edge,
                    "{at}: the mark {mark:?} lies inside the bar {bar:?}, under {name}'s \
                     side {searched:?} alone"
                );
                assert!(
                    mark.covered.is_empty(),
                    "{at}: nothing is painted over the mark {mark:?}"
                );
                cx.simulate_keystrokes("escape");
                frame(cx);
            }
        }
    }
    cx.update(|window, _| window.set_scale_factor(2.));
    // The width where the bar has just become one line, a device pixel
    // past the widest of two, found by bisection.
    // Reopened, the field selects its query, which a key clears.
    open_find_on(&host, cx, TextMode::Split, 0, 1480.);
    cx.simulate_keystrokes("backspace");
    frame(cx);
    let scale = cx.update(|window, _| window.scale_factor());
    let lines = |n: i32, cx: &mut VisualTestContext| {
        cx.simulate_resize(size(px(n as f32 / scale), px(490.)));
        frame(cx);
        DRAWN_FORMS.with_borrow(|drawn| drawn.expect("the controls are laid out").2)
    };
    let (mut lo, mut hi) = ((461. * scale) as i32, (1480. * scale) as i32);
    assert!(
        lines(lo, cx) == 2 && lines(hi, cx) == 1,
        "the bar takes two lines, then one"
    );
    while hi - lo > 1 {
        let middle = lo + (hi - lo) / 2;
        if lines(middle, cx) == 1 {
            hi = middle;
        } else {
            lo = middle;
        }
    }
    for n in [lo, hi] {
        lines(n, cx);
        let at = format!("Find over Before in {} × 490", n as f32 / scale);
        let (shown, whole, room, wide) = cx.update(|window, cx| {
            let bar = panel(&editors[0], cx).expect("Before's bar");
            let query = bar.read(cx).query.read(cx);
            let presented = query.presentation();
            let shown = presented.placeholder().clone();
            let room = query
                .text_bounds()
                .expect("the field is laid out")
                .size
                .width;
            let weight = window.text_style().font_weight;
            let wide = shaped_width(&shown, window.rem_size() * 0.875, weight, window);
            (
                shown,
                presented.accessible_placeholder().clone(),
                room,
                wide,
            )
        });
        assert!(
            ["Find in Before", "Before"].contains(&shown.as_ref()) && wide <= room + px(0.01),
            "{at}: the field shows {shown:?}, {wide:?} wide, whole in its {room:?}"
        );
        assert_eq!(
            whole.as_ref(),
            "Find in Before",
            "{at}: its accessible placeholder"
        );
    }
    cx.simulate_keystrokes("escape");
    frame(cx);
}

/// Split's bar is one bar with one query: opened over After's text while
/// it searches Before, it moves there with its query and Match case,
/// searches After with them, its field showing the query, and Before's
/// matches clear. Opened anew over After, its bar took After's own last
/// query, here none, so a search typed over Before was lost.
#[gpui::test]
async fn split_s_bar_moves_with_its_query_and_match_case(cx: &mut TestAppContext) {
    let (host, cx) = compare_host(cx).await;
    open_find_on(&host, cx, TextMode::Split, 0, 1480.);
    let editors = split_editors(&host, cx);
    paste(cx, "Line");
    cx.update(|_, cx| {
        let bar = panel(&editors[0], cx).expect("Before's bar");
        bar.update(cx, |bar, cx| bar.match_case(true, cx));
    });
    frame(cx);
    let state = |side: usize, cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            let bar = panel(&editors[side], cx).expect("the bar");
            let bar = bar.read(cx);
            let session = editors[side].read(cx).search_session();
            (
                bar.open,
                bar.query.read(cx).value().to_string(),
                session.query.clone(),
                !session.case_insensitive,
                bar.painted
                    .as_ref()
                    .map_or(0, |painted| painted.ranges.len()),
            )
        })
    };
    let (open, field, query, sensitive, matches) = state(0, cx);
    assert!(
        open && field == "Line" && query == "Line" && sensitive && matches > 0,
        "Before's bar searches it for Line, matching case: {:?}",
        state(0, cx)
    );
    open_find_on(&host, cx, TextMode::Split, 1, 1480.);
    let (open, field, query, sensitive, matches) = state(1, cx);
    assert!(
        open && field == "Line" && query == "Line" && sensitive && matches > 0,
        "the bar over After shows Line, matching case, and finds it there: {:?}",
        state(1, cx)
    );
    let (open, _, _, _, matches) = state(0, cx);
    assert!(
        !open && matches == 0,
        "Before's bar is closed, its matches cleared"
    );
    let lowered = cx.update(|_, cx| {
        let bar = panel(&editors[1], cx).expect("After's bar");
        bar.read(cx).reading(cx).0
    });
    assert!(lowered, "Match case shows checked over After");
    cx.simulate_keystrokes("escape");
    frame(cx);
}

/// Tab from the shared bar's last control goes to the text it searches,
/// After's while it searches After, at 13 pt in a 461 × 490 window, where
/// Next ends the bar's second line; and Shift+Tab from that text returns
/// to that control. Before's text follows the bar in the window's order,
/// so Tab from it went there, and the read-only text took Shift+Tab for
/// outdenting and kept focus.
#[gpui::test]
async fn tab_leaves_split_s_bar_for_the_text_it_searches_and_returns(cx: &mut TestAppContext) {
    let (host, cx) = compare_host(cx).await;
    open_find_on(&host, cx, TextMode::Split, 1, 461.);
    let editors = split_editors(&host, cx);
    paste(cx, "Line");
    let (bar, after) = cx.update(|_, cx| {
        let bar = panel(&editors[1], cx).expect("After's bar");
        (bar.read(cx).focus.clone(), editors[1].focus_handle(cx))
    });
    // Tab through the bar's controls to the last.
    let mut last = None;
    for _ in 0..8 {
        if !cx.update(|window, cx| bar.contains_focused(window, cx)) {
            break;
        }
        last = cx.update(|window, cx| window.focused(cx));
        cx.simulate_keystrokes("tab");
        frame(cx);
    }
    let last = last.expect("the bar holds focus");
    assert!(
        cx.update(|window, _| after.is_focused(window)),
        "Tab from the bar's last control goes to After's text, which it searches"
    );
    cx.simulate_keystrokes("shift-tab");
    frame(cx);
    assert!(
        cx.update(|window, _| last.is_focused(window)),
        "Shift+Tab from After's text returns to the bar's last control"
    );
    cx.simulate_keystrokes("escape");
    frame(cx);
}

/// A line whose controls reach `room` within a float's rounding error
/// (about 1e-4 px at a fractional scale) stays one line in [`Widths::plan`],
/// never pushed to a line of its own where `Forms::wrap` measures the same
/// room on the whole pixel below `ceil(w) / scale`: there the controls
/// wrapped a line lower than `height_at` and `Forms::wrap` reckoned.
#[test]
fn a_wrapped_find_bar_keeps_what_fills_its_line_exactly_at_a_fractional_scale() {
    let scale = 1.2f32;
    let device = |n: f32| px(n / scale);
    let widths = Widths {
        floor: device(100.),
        close: device(80.),
        previous: device(100.),
        next: device(70.),
        case: device(150.),
        toggle: device(40.),
        count: device(30.),
        icon: device(34.),
        gap: device(4.),
    };
    // The room inside the bar's insets, on the whole device pixel at or
    // below the width layout measures.
    let room = planned_width(device(150.3), scale);
    // The second line, summed as the plan sums its parts.
    let second = widths.toggle
        + (widths.gap + widths.count)
        + widths.gap
        + (widths.gap + widths.icon + widths.icon);
    assert!(
        second > room && second - room < px(1e-4),
        "the second line, {second:?}, runs a float's error past the room, {room:?}"
    );
    assert_eq!(
        widths.plan(room).lines,
        vec![
            vec![Part::Field, Part::Close],
            vec![Part::Case, Part::Count, Part::Previous, Part::Next],
        ],
        "Previous and Next end the line they fill in a room of {room:?}"
    );
}

/// Walks the bar across display scales 1, 1.2, 1.25, 1.5 and 2, text
/// sizes 13 and 18 pt, in the unified patch and Split over Before and
/// After, in 461 and 1,480 px windows, running `check` over each bar
/// drawn and asserting the walk meets one- and two-line bars.
fn each_drawn_bar(
    host: &Entity<TestFindHost>,
    cx: &mut VisualTestContext,
    mut check: impl FnMut(&mut VisualTestContext, &str, f32, TextMode, Bounds<Pixels>, PaintedRule),
) -> Vec<usize> {
    cx.update(|_, cx| appearance::ThemeChoice::Midnight.apply(None, cx));
    let colours = cx.update(|_, cx| {
        let palette = appearance::palette(cx);
        [palette.accent, palette.border].map(|colour| gpui_kit::Hsla::from(rgb(colour)))
    });
    let mut met = Vec::new();
    for scale in [1f32, 1.2, 1.25, 1.5, 2.] {
        for text in [13, 18] {
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            for (name, mode, side) in [
                ("the unified patch", TextMode::Unified, 0),
                ("Split over Before", TextMode::Split, 0),
                ("Split over After", TextMode::Split, 1),
            ] {
                for width in [461., 1480.] {
                    let at = format!("scale {scale}, {text} pt, {name} in {width} × 490");
                    open_find_on(host, cx, mode, side, width);
                    at_scale(cx, scale);
                    let bar = drawn(cx, "file-find-bar", &at);
                    let lines = DRAWN_FORMS
                        .with_borrow(|drawn| *drawn)
                        .unwrap_or_else(|| panic!("{at}: the controls are laid out"))
                        .2;
                    let painted = cx.update(|window, _| painted_rule(window, bar, colours));
                    check(cx, &at, scale, mode, bar, painted);
                    met.push(lines);
                    cx.simulate_keystrokes("escape");
                    frame(cx);
                }
            }
        }
    }
    cx.update(|window, cx| {
        window.set_scale_factor(2.);
        appearance::apply_text_sizes(13, 12, window, cx);
    });
    for lines in [1, 2] {
        assert!(
            met.contains(&lines),
            "the walk meets a bar of {lines} lines: {met:?}"
        );
    }
    met
}

/// The find bar's rule and Split's accent mark on it stand on whole
/// device pixels in every case [`each_drawn_bar`] walks: the bar's box
/// and the mark's are whole device pixels from the window's top, the
/// mark's box ending at the bar's foot; the rule is painted on whole
/// device rows at the bar's foot, at least one; and the mark on the
/// rule's rows. Layout rounds each box's edges and each quad it paints
/// to device pixels, so this holds by construction: the test is a
/// regression pin for a rule or mark painted outside layout, as a canvas
/// or an offset prepaint would paint it. QA-94 F1's rule and mark spread
/// over two device rows natively at scale 1.2 on Hyprland, about 59 and
/// 40 %, were the compositor's offset of the whole surface, which spread
/// every other border in the window the same way (under XWayland at
/// 1.25, one X pixel to a device pixel, the rule is one row).
#[gpui::test]
async fn the_find_bar_s_rule_and_mark_stand_on_whole_device_pixels(cx: &mut TestAppContext) {
    let (host, cx) = compare_host(cx).await;
    let whole = |length: f32| (length - length.round()).abs() < 1e-3;
    let f = ScaledPixels::as_f32;
    let mut failures = Vec::new();
    each_drawn_bar(&host, cx, |cx, at, scale, mode, bar, painted| {
        let device = |length: Pixels| f32::from(length) * scale;
        let PaintedRule { rule, marks } = painted;
        let rule = rule.unwrap_or_else(|| panic!("{at}: the bar {bar:?} draws a rule"));
        if !(whole(device(bar.top()))
            && whole(device(bar.bottom()))
            && whole(f(rule.top()))
            && whole(f(rule.size.height))
            && f(rule.size.height) > 1. - 1e-3
            && (f(rule.bottom()) - device(bar.bottom())).abs() < 1e-3)
        {
            failures.push(format!(
                "{at}: the bar {bar:?} and its rule {rule:?} stand on whole device \
                 pixels, the rule at least one at the bar's foot"
            ));
        }
        match (mode, marks.as_slice()) {
            (TextMode::Split, [mark]) => {
                let side = drawn(cx, "file-find-side", at);
                if !(whole(device(side.top()))
                    && whole(device(side.size.height))
                    && (device(side.bottom()) - device(bar.bottom())).abs() < 1e-3
                    && mark.drawn.top() == rule.top()
                    && mark.drawn.bottom() == rule.bottom())
                {
                    failures.push(format!(
                        "{at}: the mark's box {side:?} stands on whole device pixels at \
                         the bar {bar:?}'s foot, and the mark {mark:?} on the rule's rows, \
                         {rule:?}"
                    ));
                }
            }
            (TextMode::Split, marks) => {
                failures.push(format!("{at}: one mark on the rule {rule:?}: {marks:?}"));
            }
            (_, []) => {}
            (_, marks) => {
                failures.push(format!("{at}: a bar of one text marks no side: {marks:?}"));
            }
        }
    });
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The find bar pads its lines the same depth below, above its 1 px
/// rule, as above, within half a logical pixel, in every case
/// [`each_drawn_bar`] walks. It was 6.5 px at the top and 4.5 at the
/// foot when a container's own `pb_1_5` was moved onto the wrapped box
/// below its border rather than above it.
#[gpui::test]
async fn the_find_bar_pads_its_lines_as_deep_below_as_above(cx: &mut TestAppContext) {
    let (host, cx) = compare_host(cx).await;
    let mut failures = Vec::new();
    each_drawn_bar(&host, cx, |cx, at, scale, _, bar, painted| {
        let lines = DRAWN_FORMS
            .with_borrow(|drawn| *drawn)
            .expect("the controls are laid out")
            .2;
        let first = drawn(cx, LINE_SELECTORS[0], at);
        let last = drawn(cx, LINE_SELECTORS[lines - 1], at);
        let rule = painted
            .rule
            .unwrap_or_else(|| panic!("{at}: the bar {bar:?} draws a rule"));
        // In device pixels, as layout draws them.
        let device = |length: Pixels| f32::from(length) * scale;
        let above = device(first.top()) - device(bar.top());
        let below = rule.top().as_f32() - device(last.bottom());
        if (above - below).abs() > 0.5 {
            failures.push(format!(
                "{at}: the bar {bar:?} pads its {lines} lines {above} device pixels above, \
                 from {first:?}, and {below} below, to {last:?} above its rule {rule:?}"
            ));
        }
    });
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The accessibility node `control` writes in `window` the frame it is
/// drawn: its base element, of `witness`'s type, laid out inside the
/// component, writes it, as `reflog`'s entry nodes are read.
fn node_of<C: RenderOnce, W: RenderOnce>(
    control: C,
    witness: W,
    window: &mut Window,
    cx: &mut App,
) -> gpui::accesskit::Node {
    use gpui::Element as _;
    fn of_type<'a, E: gpui::Element>(
        _witness: &E,
        element: &'a mut AnyElement,
    ) -> Option<&'a mut E> {
        element.downcast_mut()
    }
    let mut outer = RenderOnce::render(control, window, cx).into_element();
    let (_, mut layout) = outer.request_layout(None, None, window, cx);
    let mut base = (&mut layout as &mut dyn std::any::Any)
        .downcast_mut::<Option<AnyElement>>()
        .and_then(Option::take)
        .expect("the component renders its base element");
    let witness = RenderOnce::render(witness, window, cx).into_element();
    let element = of_type(&witness, &mut base).expect("the base element writes the node");
    let mut node = gpui::accesskit::Node::new(element.a11y_role().expect("a role"));
    element.write_a11y_info(&mut node);
    node
}

fn view_node(
    cx: &mut VisualTestContext,
    build: impl Fn(&mut Window, &mut App) -> gpui::accesskit::Node + 'static,
) -> gpui::accesskit::Node {
    struct Probe<F> {
        build: F,
        node: Option<gpui::accesskit::Node>,
    }
    impl<F: Fn(&mut Window, &mut App) -> gpui::accesskit::Node + 'static> Render for Probe<F> {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            self.node = Some((self.build)(window, cx));
            div()
        }
    }
    let probe = cx.update(|_, cx| cx.new(|_| Probe { build, node: None }));
    let viewport = cx.update(|window, _| window.viewport_size());
    let view = probe.clone();
    cx.draw(point(px(0.), px(0.)), viewport, move |_, _| {
        view.into_any_element()
    });
    probe
        .update(cx, |probe, _| probe.node.take())
        .expect("the node is built")
}

/// Match case keeps focus, its name, its role and its checked state as a
/// resize changes its form from the checkbox to the "Aa" toggle and
/// back: both forms are a checked check box named Match case. The toggle
/// was a toggle button, which AT-SPI reports pressed where it reports
/// the checkbox checked.
#[gpui::test]
async fn match_case_keeps_its_focus_role_and_state_through_a_change_of_form(
    cx: &mut TestAppContext,
) {
    let (host, cx) = compare_host(cx).await;
    open_find(&host, cx, TextMode::Unified, 1480.);
    let bar = cx.update(|_, cx| {
        let editor = host.read(cx).patch_editor.clone();
        panel(&editor, cx).expect("the find bar")
    });
    cx.update(|_, cx| bar.update(cx, |bar, cx| bar.match_case(true, cx)));
    let focus = cx.update(|_, cx| bar.read(cx).case_focus.clone());
    cx.update(|window, cx| window.focus(&focus, cx));
    frame(cx);
    let mut forms = Vec::new();
    for width in [1480., 461., 1480.] {
        let at = format!("resized to {width} × 490");
        cx.simulate_resize(size(px(width), px(490.)));
        draw(cx);
        let (drawn, _, _) = DRAWN_FORMS
            .with_borrow(|drawn| *drawn)
            .unwrap_or_else(|| panic!("{at}: the controls are laid out"));
        assert!(
            cx.update(|window, _| focus.is_focused(window)),
            "{at}: Match case keeps focus"
        );
        let (sensitive, held) = cx.update(|_, cx| {
            let bar = bar.read(cx);
            (bar.reading(cx).0, bar.case_focus.clone())
        });
        assert!(sensitive, "{at}: Find matches case");
        let node = view_node(cx, move |window, cx| {
            if drawn.case {
                node_of(
                    match_case_box(&held, sensitive),
                    gpui_kit::base::Checkbox::new("witness"),
                    window,
                    cx,
                )
            } else {
                node_of(
                    match_case_toggle(&held, sensitive),
                    gpui_kit::base::Button::new("witness"),
                    window,
                    cx,
                )
            }
        });
        assert_eq!(
            (node.role(), node.label(), node.toggled()),
            (
                gpui::accesskit::Role::CheckBox,
                Some("Match case"),
                Some(gpui::accesskit::Toggled::True)
            ),
            "{at}: Match case's {} form",
            if drawn.case { "checkbox" } else { "\"Aa\"" }
        );
        forms.push(drawn.case);
    }
    assert_eq!(forms, [true, false, true], "the walk meets both forms");
}

/// The bar's measure reads the font, size and scale it lays its parts
/// out in once: each read builds GPUI's default font features, and the
/// count's cached width read them a second time on every frame.
#[gpui::test]
fn the_bar_reads_its_font_once_a_measure(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let cx = cx.add_empty_window();
    cx.update(|window, _| {
        line_key_reads::watch(".rs");
        Widths::measure("3/10", px(3.), window);
        Widths::measure("4/10", px(3.), window);
        let reads = line_key_reads::take();
        line_key_reads::stop();
        assert_eq!(
            reads.shared + reads.read,
            2,
            "one read a measure: {reads:?}"
        );
    });
}
