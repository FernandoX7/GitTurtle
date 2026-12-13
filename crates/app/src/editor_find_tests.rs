//! App-integrated find bar layout and GPUI tests.

use super::{DRAWN_FORMS, FIELD_FLOOR, Forms};
use crate::*;
use core::prelude::v1::test;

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

/// Shows Compare's text in `mode` in a `width` × 490 window and opens Find
/// over its first editor, as Primary+F there does.
fn open_find(app: &Entity<GitTurtle>, cx: &mut VisualTestContext, mode: TextMode, width: f32) {
    open_find_on(app, cx, mode, 0, width);
}

/// [`open_find`] over the editor of Split's `side`, Before's or After's,
/// or the unified patch's.
fn open_find_on(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    mode: TextMode,
    side: usize,
    width: f32,
) {
    cx.simulate_resize(size(px(width), px(490.)));
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.text_mode = mode;
            app.ensure_editor(window, cx);
            cx.notify();
        })
    });
    app.read_with(cx, |app, _| app.worker.wait_idle());
    cx.run_until_parked();
    crate::width_walk::frame(cx);
    crate::width_walk::frame(cx);
    let editor = cx.update(|_, cx| {
        let app = app.read(cx);
        match mode {
            TextMode::Split => app
                .split_view
                .as_ref()
                .expect("the split view")
                .read(cx)
                .editors()[side]
                .clone(),
            _ => app.patch_editor.clone().expect("the patch editor"),
        }
    });
    let focus = cx.update(|_, cx| editor.focus_handle(cx));
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.dispatch_action(gpui_kit::component::input::Search);
    crate::width_walk::frame(cx);
}

/// Where `part` was drawn, which it must be.
fn drawn(cx: &mut VisualTestContext, part: &'static str, at: &str) -> Bounds<Pixels> {
    cx.debug_bounds(part)
        .unwrap_or_else(|| panic!("{at}: {part} is drawn"))
}

/// The find bar keeps each control whole, its focus ring inside the bar,
/// and the field at least its floor, eight digits of its text inside its
/// padding and border, from a 1,480 px window down to 461 × 490 at 13 and
/// 18 pt, in the unified patch and in Split, opened over Before, whose
/// bar spans both sides (about 177 px at 13 pt in that window, as the
/// unified patch's). It keeps one line, one
/// 28 px control's height, while the field's floor and every control fit
/// it, no taller at 1,480 px than the two lines of 20 and 24 px controls
/// before (46.5 px at 13 pt, 64 at 18), Previous and Next taking their
/// icons first, then Match case its "Aa" toggle, then Close its icon;
/// past that it wraps whole, Previous and Next on one line, and a bar
/// narrower than the floor gives the field its whole line. At 461 × 490
/// and 13 pt the unified bar drew its field 24 px wide beside Close and
/// cut "Match case". Previous and Next name their keys as the platform
/// does ([`crate::shortcuts::ENTER`]).
#[gpui::test]
async fn the_find_bar_keeps_every_control_whole_from_wide_to_narrow(cx: &mut TestAppContext) {
    let (_fixture, app, cx, _) =
        crate::width_walk::open(crate::width_walk::Page::CompareText, cx).await;
    let ring = cx.update(|_, cx| appearance::button_ring_room(cx));
    let mut met = Vec::new();
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        for (name, mode) in [("unified", TextMode::Unified), ("split", TextMode::Split)] {
            let mut wider: Option<Forms> = None;
            for width in [1480., 1200., 1000., 800., 640., 540., 461.] {
                let at = format!("{text} pt, {name}, {width} × 490");
                open_find(&app, cx, mode, width);
                let bar = drawn(cx, "file-find-bar", &at);
                let (forms, _, lines) = DRAWN_FORMS
                    .with_borrow(|drawn| *drawn)
                    .unwrap_or_else(|| panic!("{at}: the controls are laid out"));
                let before = if text == 13 { px(46.5) } else { px(64.) };
                if width == 1480. {
                    assert!(
                        lines == 1 && bar.size.height <= before + EDGE,
                        "{at}: the bar {bar:?} keeps one line, {lines} drawn, no taller \
                         than {before:?}"
                    );
                }
                for (part, key) in [
                    ("previous-file-match", shortcuts::shifted(shortcuts::ENTER)),
                    ("next-file-match", shortcuts::ENTER.to_owned()),
                ] {
                    let control = crate::system_preview::DRAWN_CONTROLS
                        .with_borrow(|drawn| drawn.get(part).cloned())
                        .unwrap_or_else(|| panic!("{at}: {part} is drawn"));
                    assert!(
                        control.name.ends_with(&format!(", {key}")),
                        "{at}: {part} is named {:?}, naming {key:?}",
                        control.name
                    );
                }
                let (_, floor, case) = cx.update(|window, _| {
                    let text = |text: &str, size: Pixels| {
                        crate::views::laid_out_text_width(
                            crate::views::line_widths(&[(text, size)], window),
                            window,
                        )
                    };
                    let rem = window.rem_size();
                    (
                        rem,
                        text(FIELD_FLOOR, rem * 0.875) + px(18.),
                        rem * 1.5 + text("Match case", rem * 0.875),
                    )
                });
                // Inside the bar's pane inset either side, and above its
                // 1 px bottom rule.
                let room = bar.size.width - appearance::ui_size(appearance::PANE_INSET) * 2.;
                let parts: Vec<_> = PARTS
                    .iter()
                    .map(|part| (*part, drawn(cx, part, &at)))
                    .collect();
                let (previous, next) = (parts[3].1, parts[4].1);
                assert!(
                    (previous.top() - next.top()).abs() <= EDGE,
                    "{at}: Previous {previous:?} and Next {next:?} share a line"
                );
                for (part, bounds) in &parts {
                    assert!(
                        bounds.left() - ring >= bar.left() - EDGE
                            && bounds.right() + ring <= bar.right() + EDGE
                            && bounds.top() - ring >= bar.top() - EDGE
                            && bounds.bottom() + ring <= bar.bottom() - px(1.) + EDGE,
                        "{at}: {part} {bounds:?} lies whole with its {ring:?} ring inside \
                         the bar {bar:?}"
                    );
                }
                for (index, (part, bounds)) in parts.iter().enumerate() {
                    for (other, against) in &parts[index + 1..] {
                        assert!(
                            bounds.right() <= against.left() + EDGE
                                || against.right() <= bounds.left() + EDGE
                                || bounds.bottom() <= against.top() + EDGE
                                || against.bottom() <= bounds.top() + EDGE,
                            "{at}: {part} {bounds:?} runs into {other} {against:?}"
                        );
                    }
                }
                let field = parts[0].1;
                assert!(
                    field.size.width >= floor.min(room) - EDGE,
                    "{at}: the field {field:?} keeps its {floor:?} floor, or the bar's \
                     whole {room:?} where that is less"
                );
                if forms.case {
                    let drawn = parts[2].1;
                    assert!(
                        drawn.size.width >= case - EDGE,
                        "{at}: Match case {drawn:?} draws its box and its whole {case:?} label"
                    );
                }
                // A narrower window only takes labels away.
                if let Some(wider) = wider {
                    assert!(
                        (wider.close || !forms.close)
                            && (wider.pair || !forms.pair)
                            && (wider.case || !forms.case),
                        "{at}: {forms:?} gives back a label {wider:?} gave up"
                    );
                }
                wider = Some(forms);
                met.push(forms);
                cx.simulate_keystrokes("escape");
                crate::width_walk::frame(cx);
            }
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    for forms in [
        Forms {
            close: true,
            pair: true,
            case: true,
        },
        Forms {
            close: false,
            pair: false,
            case: false,
        },
    ] {
        assert!(met.contains(&forms), "the walk meets {forms:?}: {met:?}");
    }
}

/// The find bar's Close, Previous and Next paint their whole labels at
/// fractional scales: at scales 1.1, 1.2, 1.25, 1.5 and 1.75 and every
/// interface size from 11 to 18 pt, in the unified patch and Split's
/// first side, each paints its whole label between the insets it draws
/// either side of it, and is at least as wide as layout places that
/// label in its frame (`crate::placed_button_width`). Each size meets
/// the scales in turn, so a width the bar kept from another scale's
/// frame is drawn too. Sized as the unrounded sum of their insets and
/// labels rounded up to a device pixel, 24 of the 120 controls each
/// mode draws here were a device pixel narrower than that, at 13 of the
/// 40 sizes and scales (Close 78.33 px where layout places it at 79.17
/// at 1.2 and 18 pt);
/// the tests' font painted those labels whole, inside their insets, in
/// the rounding to a whole pixel their widths leave, which the desktop's
/// fonts need not leave.
#[gpui::test]
async fn the_find_bar_paints_its_labels_whole_at_fractional_scales(cx: &mut TestAppContext) {
    use crate::system_preview::DRAWN_CONTROLS;
    let (_fixture, app, cx, _) =
        crate::width_walk::open(crate::width_walk::Page::CompareText, cx).await;
    let mark = gpui_kit::Background::from(crate::width_walk::text_mark());
    let mut failures = Vec::new();
    for (name, mode) in [("unified", TextMode::Unified), ("split", TextMode::Split)] {
        open_find(&app, cx, mode, 1800.);
        for text in 11..=18 {
            for scale in [1.1f32, 1.2, 1.25, 1.5, 1.75] {
                cx.update(|window, cx| {
                    window.set_scale_factor(scale);
                    appearance::apply_text_sizes(text, 12, window, cx)
                });
                DRAWN_CONTROLS.with_borrow_mut(|drawn| drawn.clear());
                crate::width_walk::frame(cx);
                let at = format!("{name}, scale {scale}, {text} pt");
                for part in ["close-file-find", "previous-file-match", "next-file-match"] {
                    let control = DRAWN_CONTROLS
                        .with_borrow(|drawn| drawn.get(part).cloned())
                        .unwrap_or_else(|| panic!("{at}: {part} is drawn"));
                    assert_eq!(control.form, "labelled", "{at}: {part} is labelled");
                    let bounds = drawn(cx, part, &at);
                    let label = control.shows;
                    let (runs, whole, inset, placed) = cx.update(|window, _| {
                        let scale = window.scale_factor();
                        let runs: Vec<_> = window
                            .painted_quads()
                            .iter()
                            .filter(|quad| quad.background == mark)
                            .map(|quad| {
                                let left = px(quad.bounds.left().0 / scale);
                                let width = px(quad.bounds.size.width.0 / scale);
                                (left, width, px(quad.bounds.top().0 / scale))
                            })
                            .filter(|(left, width, top)| {
                                bounds.contains(&point(*left + *width / 2., *top + px(1.)))
                            })
                            .map(|(left, width, _)| (left, width))
                            .collect();
                        let size = appearance::ui_text(12.);
                        let weight = window.text_style().font_weight;
                        let whole = crate::views::shaped_width(&label, size, weight, window);
                        let text = crate::views::line_widths(&[(&label, size)], window);
                        (
                            runs,
                            whole,
                            window.pixel_snap(appearance::ui_size(crate::LABEL_INSET)),
                            crate::placed_button_width(text, false, window),
                        )
                    });
                    let painted = runs.iter().fold(Pixels::ZERO, |sum, run| sum + run.1);
                    if painted < whole - px(0.5) {
                        failures.push(format!(
                            "{at}: {part} reads {label:?} cut, {painted:?} of {whole:?}"
                        ));
                    }
                    // The label's painted run, between the insets the
                    // control draws either side of it: drawn narrower
                    // than its label, its run reaches into the inset,
                    // where the control's frame clips it.
                    let left = runs.iter().map(|run| run.0).fold(Pixels::MAX, Pixels::min);
                    let right = runs
                        .iter()
                        .map(|run| run.0 + run.1)
                        .fold(Pixels::MIN, Pixels::max);
                    if left < bounds.left() + inset - px(0.01)
                        || right > bounds.right() - inset + px(0.01)
                    {
                        failures.push(format!(
                            "{at}: {part}'s {label:?} is painted from {left:?} to {right:?}, \
                             into its {inset:?} insets in {bounds:?}"
                        ));
                    }
                    if bounds.size.width < placed - px(0.01) {
                        failures.push(format!(
                            "{at}: {part} is {:?} wide, short of the {placed:?} layout \
                             places {label:?} at",
                            bounds.size.width
                        ));
                    }
                }
            }
        }
        cx.simulate_keystrokes("escape");
        crate::width_walk::frame(cx);
    }
    cx.update(|window, cx| {
        window.set_scale_factor(2.);
        appearance::apply_text_sizes(13, 12, window, cx)
    });
    assert!(
        failures.is_empty(),
        "{} labels cut or short:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// Pastes `text` into the focused field, as Primary+V does, in one edit.
fn paste(cx: &mut VisualTestContext, text: &str) {
    let item = gpui_kit::ClipboardItem::new_string(text.to_owned());
    cx.update(|_, cx| cx.write_to_clipboard(item));
    cx.dispatch_action(gpui_kit::component::input::Paste);
    crate::width_walk::frame(cx);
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

/// The editors of Split's sides, Before's and After's.
fn split_editors(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) -> [Entity<EditorState>; 2] {
    cx.update(|_, cx| {
        let split = app.read(cx).split_view.clone().expect("the split view");
        split.read(cx).editors().clone()
    })
}

/// Escape with any of the find bar's controls focused, Match case,
/// Previous, Next or Close, closes Find as Escape in its field does:
/// focus returns to the text it searches and Compare stays, in the
/// unified patch's bar of its own and in Split's shared bar over either
/// side, on one line and on two. Off the field the key is the app's
/// Escape, Back from Compare, so Escape on Next left Compare for History.
#[gpui::test]
async fn escape_on_any_find_bar_control_closes_find_and_stays_in_compare(cx: &mut TestAppContext) {
    let (_fixture, app, cx, _) =
        crate::width_walk::open(crate::width_walk::Page::CompareText, cx).await;
    // The app's keys, as the window binds them: off the field Escape is
    // the app's, which the test window binds to nothing else.
    cx.update(|_, cx| crate::shortcuts::bind_keys(cx));
    for (mode, side, width, name) in [
        (TextMode::Split, 0, 461., "Split's bar over Before"),
        (TextMode::Split, 1, 1480., "Split's bar over After"),
        (TextMode::Unified, 0, 1480., "the unified patch's bar"),
    ] {
        let (mut stops, mut case) = (Vec::new(), false);
        // The bar's four controls follow its field in Tab order.
        for tabs in 1..=4 {
            let at = format!("{name} in {width} × 490, Tab {tabs} from its field");
            open_find_on(&app, cx, mode, side, width);
            paste(cx, "Line");
            let (editor, bar) = cx.update(|_, cx| {
                let app = app.read(cx);
                let editor = match mode {
                    TextMode::Split => app
                        .split_view
                        .as_ref()
                        .expect("the split view")
                        .read(cx)
                        .editors()[side]
                        .clone(),
                    _ => app.patch_editor.clone().expect("the patch editor"),
                };
                let bar = super::panel(&editor, cx).expect("the bar");
                (editor, bar)
            });
            let (within, field, case_focus) = cx.update(|_, cx| {
                let bar = bar.read(cx);
                let field = bar.query.read(cx).focus_handle(cx);
                (bar.focus.clone(), field, bar.case_focus.clone())
            });
            for _ in 0..tabs {
                cx.simulate_keystrokes("tab");
                crate::width_walk::frame(cx);
            }
            let focused = cx
                .update(|window, cx| window.focused(cx))
                .unwrap_or_else(|| panic!("{at}: something holds focus"));
            assert!(
                cx.update(|window, cx| within.contains_focused(window, cx)) && focused != field,
                "{at}: one of the bar's controls holds focus"
            );
            assert!(
                !stops.contains(&focused),
                "{at}: Tab moves on to a control not focused before"
            );
            case |= focused == case_focus;
            stops.push(focused);
            cx.simulate_keystrokes("escape");
            crate::width_walk::frame(cx);
            let (open, compare, back) = cx.update(|window, cx| {
                (
                    bar.read(cx).open,
                    app.read(cx).mode == WorkspaceMode::Compare,
                    editor.focus_handle(cx).is_focused(window),
                )
            });
            assert!(
                !open && compare && back,
                "{at}: Escape closes Find ({}), Compare stays shown ({compare}) and focus \
                 returns to the text Find searched ({back})",
                !open
            );
        }
        assert!(case, "{name}: Match case is one of the controls");
    }
}

/// What Split shows with Find open over Before in the window as it is,
/// checked: the bar's lines, at most two; every control and the count
/// whole inside the bar with its focus ring, and the bar above Compare's
/// footer, or the preview's foot where the footer gave way; both sides'
/// first rows level; and the rows each side shows whole between the
/// bar's foot and the footer, at least three, which it returns with the
/// lines and whether the footer is drawn.
fn split_find_holds(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    at: &str,
) -> (usize, usize, bool) {
    let ring = cx.update(|_, cx| appearance::button_ring_room(cx));
    let (bar, parts, lines) = drawn_lines(cx, at);
    let planned = DRAWN_FORMS
        .with_borrow(|drawn| *drawn)
        .unwrap_or_else(|| panic!("{at}: the controls are laid out"))
        .2;
    assert!(
        lines <= 2 && planned == lines,
        "{at}: the bar {bar:?} draws {lines} lines, planned {planned}, at most two"
    );
    let footer = cx.debug_bounds("compare-footer");
    // The footer's top, or the preview's foot where it gave way.
    let foot = match footer {
        Some(footer) => footer.top(),
        None => drawn(cx, "preview-content", at).bottom(),
    };
    assert!(
        bar.bottom() <= foot + EDGE,
        "{at}: the bar {bar:?} stands above the footer {footer:?}, or the preview's \
         foot at {foot:?}"
    );
    for (part, bounds) in PARTS.iter().chain(&["file-find-count"]).zip(&parts) {
        let ring = if *part == "file-find-count" {
            px(0.)
        } else {
            ring
        };
        assert!(
            bounds.left() - ring >= bar.left() - EDGE
                && bounds.right() + ring <= bar.right() + EDGE
                && bounds.top() - ring >= bar.top() - EDGE
                && bounds.bottom() + ring <= bar.bottom() - px(1.) + EDGE,
            "{at}: {part} {bounds:?} lies whole with its {ring:?} ring inside the bar \
             {bar:?}, above the footer {footer:?}"
        );
    }
    let editors = cx.update(|_, cx| {
        let split = app.read(cx).split_view.clone().expect("the split view");
        split.read(cx).editors().clone()
    });
    let shown: Vec<_> = cx.update(|_, cx| {
        editors
            .iter()
            .map(|editor| {
                let editor = editor.read(cx);
                let viewport = editor.text_bounds().expect("the text is laid out");
                let line = editor.line_height().expect("the text is laid out");
                let first = viewport.top() + editor.scroll_offset().y;
                // The rows standing whole in the text's viewport.
                let whole = (0..editor.value().lines().count())
                    .filter(|row| {
                        let top = first + line * *row as f32;
                        top >= viewport.top() - EDGE && top + line <= viewport.bottom() + EDGE
                    })
                    .count();
                (first, viewport, whole)
            })
            .collect()
    });
    let [
        (before, before_view, before_rows),
        (after, after_view, after_rows),
    ] = [shown[0], shown[1]];
    assert!(
        before == after,
        "{at}: Before's first row stands at {before:?} and After's at {after:?}"
    );
    for (side, view) in [("Before", before_view), ("After", after_view)] {
        assert!(
            view.top() >= bar.bottom() - EDGE && view.bottom() <= foot + EDGE,
            "{at}: {side}'s text {view:?} lies between the bar {bar:?} and the footer \
             {footer:?}, or the preview's foot at {foot:?}"
        );
    }
    let whole = before_rows.min(after_rows);
    assert!(
        whole >= 3,
        "{at}: Before shows {before_rows} rows whole and After {after_rows}, at least \
         three, the footer {footer:?}: {before_view:?}, {after_view:?}"
    );
    (lines, whole, footer.is_some())
}

/// Draws the window at display `scale` again after a resize, which takes
/// the test display's own scale, 2: set before it, a scale of 1.2 was
/// lost, and the walks below ran at scale 2 alone.
fn at_scale(cx: &mut VisualTestContext, scale: f32) {
    cx.update(|window, _| window.set_scale_factor(scale));
    crate::width_walk::frame(cx);
}

/// Compare's footer, drawn whole beneath the preview: as Find closes, or
/// in a window that leaves Split's text its rows beside it.
fn footer_is_back(cx: &mut VisualTestContext, at: &str) {
    let footer = drawn(cx, "compare-footer", at);
    let content = drawn(cx, "preview-content", at);
    assert!(
        (footer.top() - content.bottom()).abs() <= EDGE,
        "{at}: the footer {footer:?} is back beneath the preview {content:?}"
    );
}

/// In Split in a 461 × 490 window, at 13 and 18 pt and display scales 2
/// and 1.2, Find's bar, open over Before and across both sides, takes at
/// most two lines, keeps every control whole inside it and above
/// Compare's footer, and leaves both sides' rows level and three whole
/// in view: at 18 pt Compare's footer gives way to them, where the bar's
/// two lines, 92.5 px, left two whole rows and the top of a third above
/// the footer, and comes back as Find closes, its words kept in the
/// comparison's accessible description while it is away. On a side of
/// its own the bar took four lines, 129 px at 13 pt and 179 at 18, its
/// last cut by the footer, and no row of either side was in view.
#[gpui::test]
async fn split_find_bar_in_a_461_by_490_window_keeps_its_lines_controls_and_rows(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, cx, _) =
        crate::width_walk::open(crate::width_walk::Page::CompareText, cx).await;
    let mut met = Vec::new();
    for scale in [2., 1.2] {
        for text in [13, 18] {
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            crate::views::COMPACT_LABELS.with_borrow_mut(|labels| {
                labels.remove("split-comparison");
            });
            open_find(&app, cx, TextMode::Split, 461.);
            at_scale(cx, scale);
            let at = format!("scale {scale}, {text} pt, Split in 461 × 490");
            let bar = drawn(cx, "file-find-bar", &at);
            let (lines, whole, footer) = split_find_holds(&app, cx, &at);
            if !footer {
                let line = crate::views::COMPACT_LABELS
                    .with_borrow(|labels| labels.get("split-comparison").cloned());
                assert!(
                    line.as_ref().is_some_and(|line| line.contains(" → ")),
                    "{at}: the comparison is described by the footer's words: {line:?}"
                );
            }
            met.push((scale, text, bar.size.height, lines, whole, footer));
            cx.simulate_keystrokes("escape");
            crate::width_walk::frame(cx);
            footer_is_back(cx, &format!("{at}, Find closed"));
        }
    }
    cx.update(|window, cx| {
        window.set_scale_factor(2.);
        appearance::apply_text_sizes(13, 12, window, cx);
    });
    eprintln!("scale, size, bar height, its lines, whole rows and the footer: {met:?}");
    assert!(
        met.iter()
            .any(|(_, text, _, _, _, footer)| *text == 18 && !footer),
        "the footer gives way at 18 pt: {met:?}"
    );
}

/// The same, walked from a 461 px window to a 1,000 px one 12 px at a
/// time at 13 and 18 pt and scales 2 and 1.2, Find open over Before: no
/// width between draws the bar on more than two lines, cuts a control,
/// stands the sides' rows apart or shows fewer than three rows; and
/// Compare's footer is back in a 1,480 px window and as Find closes.
#[gpui::test]
async fn split_find_bar_holds_from_461_to_1000_px(cx: &mut TestAppContext) {
    let (_fixture, app, cx, _) =
        crate::width_walk::open(crate::width_walk::Page::CompareText, cx).await;
    for scale in [2., 1.2] {
        for text in [13, 18] {
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            open_find(&app, cx, TextMode::Split, 461.);
            let mut width = 461.;
            while width <= 1000. {
                cx.simulate_resize(size(px(width), px(490.)));
                at_scale(cx, scale);
                let at = format!("scale {scale}, {text} pt, Split in {width} × 490");
                split_find_holds(&app, cx, &at);
                width += 12.;
            }
            cx.simulate_resize(size(px(1480.), px(490.)));
            at_scale(cx, scale);
            let at = format!("scale {scale}, {text} pt, Split in 1480 × 490");
            split_find_holds(&app, cx, &at);
            footer_is_back(cx, &at);
            cx.simulate_resize(size(px(461.), px(490.)));
            at_scale(cx, scale);
            cx.simulate_keystrokes("escape");
            crate::width_walk::frame(cx);
            let at = format!("scale {scale}, {text} pt, Find closed in 461 × 490");
            footer_is_back(cx, &at);
        }
    }
    cx.update(|window, cx| {
        window.set_scale_factor(2.);
        appearance::apply_text_sizes(13, 12, window, cx);
    });
}

/// Split's footer rule reckons the open Find bar as tall as layout draws
/// it (`views::split_room`, through [`super::shared_bar_height`]): at 13
/// and 18 pt and display scales 1.2 and 2, Find open over Before, in
/// windows from 461 to 1,480 px wide and in the windows a device pixel
/// either side of each width where the bar's lines change, which the
/// walk finds by bisection as
/// `the_find_bar_is_as_tall_as_the_lines_it_draws` does, the height the
/// rule reckoned with in the frame is the drawn bar's: its lines planned
/// from the room inside its insets as layout draws them, and its lines,
/// padding and rule each on the device pixels layout draws them on.
/// Summed from the raw quarter rem and 1 px, the bar's two lines at
/// 13 pt in a 461 × 490 window were reckoned at 66.75 px and drawn
/// 67.5 px at 1.2 and 66.5 at 2.
#[gpui::test]
async fn split_s_footer_rule_reckons_the_find_bar_as_layout_draws_it(cx: &mut TestAppContext) {
    let (_fixture, app, cx, _) =
        crate::width_walk::open(crate::width_walk::Page::CompareText, cx).await;
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let mut failures = Vec::new();
    let mut changes = Vec::new();
    for scale in [1.2f32, 2.] {
        // Windows are counted in device pixels.
        let width = |n: i32| n as f32 / scale;
        let (narrow, wide) = ((461. * scale).ceil() as i32, (1480. * scale) as i32);
        for text in [13, 18] {
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            open_find(&app, cx, TextMode::Split, width(narrow));
            // The lines the bar draws in a window `n` device pixels
            // wide, where the rule must reckon it as tall as drawn.
            let mut lines = |n: i32, cx: &mut VisualTestContext| {
                let at = format!("scale {scale}, {text} pt, Split in {} × 490", width(n));
                cx.simulate_resize(size(px(width(n)), px(490.)));
                crate::views::SPLIT_FIND_BAR.set(None);
                at_scale(cx, scale);
                let bar = drawn(cx, "file-find-bar", &at);
                let lines = DRAWN_FORMS
                    .with_borrow(|drawn| *drawn)
                    .unwrap_or_else(|| panic!("{at}: the controls are laid out"))
                    .2;
                let reckoned = crate::views::SPLIT_FIND_BAR
                    .get()
                    .unwrap_or_else(|| panic!("{at}: the footer's rule reckons the bar"));
                if (reckoned - bar.size.height).abs() > px(0.01) {
                    failures.push(format!(
                        "{at}: the rule reckons the bar's {lines} lines {reckoned:?} tall, \
                         drawn {:?}",
                        bar.size.height
                    ));
                }
                lines
            };
            // Walked 16 px at a time, then bisected where the lines
            // change, and read on both sides of the change.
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
                    let sides = (lines(lo, cx), lines(hi, cx));
                    changes.push((scale, text, width(hi), sides));
                }
                wider = (n, here);
                n += step;
            }
            cx.simulate_keystrokes("escape");
            crate::width_walk::frame(cx);
        }
    }
    cx.update(|window, cx| {
        window.set_scale_factor(2.);
        appearance::apply_text_sizes(13, 12, window, cx);
    });
    eprintln!("scale, size, the wider window and the lines either side: {changes:?}");
    for scale in [1.2, 2.] {
        for text in [13, 18] {
            assert!(
                changes
                    .iter()
                    .any(|change| change.0 == scale && change.1 == text),
                "the walk meets the bar's lines changing at scale {scale} and {text} pt: \
                 {changes:?}"
            );
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Split's footer stays beneath an open Find bar only while it leaves
/// each side three whole rows of its text and a device pixel more
/// (`views::split_room`): at display scales 1.1, 1.2 and 2 and at 13 and
/// 18 pt, Find open over Before in a window 1,480 px wide, in the
/// shortest window that keeps the footer, found by bisection over device
/// pixels, each side's text has that room in view. The rule reckoned the
/// editor's padding above and below its lines at the raw 8 px, which
/// layout draws on 10 device pixels at 1.2, 8.33 px each, and on 9 at
/// 1.1: at 1.2 and 18 pt the footer stayed with each side's text
/// 54.17 px tall, three 18 px rows and 0.17 px, a fifth of the device
/// pixel the rule keeps for the text's edges.
#[gpui::test]
async fn split_s_footer_stays_only_with_three_rows_and_a_device_pixel_to_spare(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, cx, _) =
        crate::width_walk::open(crate::width_walk::Page::CompareText, cx).await;
    let mut failures = Vec::new();
    for scale in [1.1f32, 1.2, 2.] {
        // Windows are counted in device pixels.
        let height = |n: i32| n as f32 / scale;
        for text in [13, 18] {
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            open_find(&app, cx, TextMode::Split, 1480.);
            let editors = split_editors(&app, cx);
            let kept = |n: i32, cx: &mut VisualTestContext| {
                cx.simulate_resize(size(px(1480.), px(height(n))));
                at_scale(cx, scale);
                cx.debug_bounds("compare-footer").is_some()
            };
            let (mut lo, mut hi) = ((200. * scale) as i32, (490. * scale) as i32);
            assert!(
                !kept(lo, cx) && kept(hi, cx),
                "scale {scale}, {text} pt: the footer gives way in a window {} px tall \
                 and stays in one 490 px tall",
                height(lo)
            );
            while hi - lo > 1 {
                let middle = lo + (hi - lo) / 2;
                if kept(middle, cx) {
                    hi = middle;
                } else {
                    lo = middle;
                }
            }
            kept(hi, cx);
            let at = format!("scale {scale}, {text} pt, Split in 1480 × {}", height(hi));
            for (side, editor) in ["Before", "After"].into_iter().zip(&editors) {
                let (viewport, line) = cx.update(|_, cx| {
                    let editor = editor.read(cx);
                    (
                        editor.text_bounds().expect("the text is laid out"),
                        editor.line_height().expect("the text is laid out"),
                    )
                });
                let room = line * 3. + px(1. / scale);
                if viewport.size.height < room - px(1e-3) {
                    failures.push(format!(
                        "{at}: {side}'s text {viewport:?} shows less than three {line:?} \
                         rows and a device pixel, {room:?}, above the footer"
                    ));
                }
            }
            cx.simulate_resize(size(px(1480.), px(490.)));
            at_scale(cx, scale);
            cx.simulate_keystrokes("escape");
            crate::width_walk::frame(cx);
        }
    }
    cx.update(|window, cx| {
        window.set_scale_factor(2.);
        appearance::apply_text_sizes(13, 12, window, cx);
    });
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Split's footer rule reckons the bar with the limit's notice as tall
/// as layout draws it (`FindBar::height_at`): with a query past Find's
/// 4 KiB limit typed, at display scales 1, 1.2, 1.25, 1.5 and 2 and at
/// 13 and 18 pt, Find open over Before in 461 and 1,480 px windows, the
/// bar draws the notice below its controls, and the height the rule
/// reckoned with is the drawn bar's: the gap before the notice on its
/// whole device pixel, and the notice wrapped at the bar's width inside
/// its insets, each line on its device pixel. Reckoned as one line of a
/// whole pixel, the notice was 36 px short at 13 pt in the 461 px window
/// at scale 1, where it wraps on three, and a device pixel over at 1.2
/// and 1.25 in the wide one.
#[gpui::test]
async fn split_s_footer_rule_reckons_the_find_bar_with_its_limit_notice(cx: &mut TestAppContext) {
    let (_fixture, app, cx, _) =
        crate::width_walk::open(crate::width_walk::Page::CompareText, cx).await;
    let query = "z".repeat(super::MAX_QUERY_BYTES + 1);
    let mut failures = Vec::new();
    for scale in [1f32, 1.2, 1.25, 1.5, 2.] {
        for text in [13, 18] {
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            for width in [461., 1480.] {
                let at = format!("scale {scale}, {text} pt, Split in {width} × 490");
                open_find(&app, cx, TextMode::Split, width);
                paste(cx, &query);
                crate::views::SPLIT_FIND_BAR.set(None);
                at_scale(cx, scale);
                let bar = drawn(cx, "file-find-bar", &at);
                let lines = DRAWN_FORMS
                    .with_borrow(|drawn| *drawn)
                    .unwrap_or_else(|| panic!("{at}: the controls are laid out"))
                    .2;
                let last = drawn(cx, super::LINE_SELECTORS[lines - 1], &at);
                assert!(
                    bar.bottom() - last.bottom() > appearance::ui_text(11.),
                    "{at}: the bar {bar:?} states the limit below its last line {last:?}"
                );
                let reckoned = crate::views::SPLIT_FIND_BAR
                    .get()
                    .unwrap_or_else(|| panic!("{at}: the footer's rule reckons the bar"));
                if (reckoned - bar.size.height).abs() > px(0.01) {
                    failures.push(format!(
                        "{at}: the rule reckons the bar with its notice {reckoned:?} tall, \
                         drawn {:?}",
                        bar.size.height
                    ));
                }
                cx.simulate_keystrokes("escape");
                crate::width_walk::frame(cx);
            }
        }
    }
    cx.update(|window, cx| {
        window.set_scale_factor(2.);
        appearance::apply_text_sizes(13, 12, window, cx);
    });
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
