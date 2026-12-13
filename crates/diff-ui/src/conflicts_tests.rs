//! Conflict-view layout, block-review, and draft validation tests.

use crate::conflicts::*;
use core::prelude::v1::test;
use gitturtle_core::{
    ConflictBlockChoice, ConflictContent, ConflictPreview, ConflictResolution, ConflictSide,
    MAX_DIFF_BYTES, MAX_DIFF_LINES, OperationKind, choose_conflict_block,
};
use gitturtle_ui::{
    a11y::written,
    appearance::{ThemeChoiceExt as _, apply_text_sizes, button_ring_room, palette, ui_text},
};
use gpui_kit::{
    self as gpui, AppContext, Bounds, ElementId, Entity, Focusable, Keystroke, Modifiers,
    OperatingSystem, Pixels, Point, ScaledPixels, Styled, TestAppContext, VisualTestContext,
    component::{input::TextareaState, scroll::Scrollbar},
    linear_color_stop, linear_gradient, point, px, rgb, size,
};
use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::Arc};

fn host_os() -> OperatingSystem {
    if cfg!(target_os = "macos") {
        OperatingSystem::Mac
    } else {
        OperatingSystem::Linux
    }
}

fn settle(cx: &mut VisualTestContext) {
    gitturtle_ui::test_support::draw(cx);
}

fn rendered(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("rendered {selector}"))
}

fn logical_bounds(bounds: Bounds<ScaledPixels>, scale: f32) -> Bounds<Pixels> {
    let logical = |value: ScaledPixels| px(value.as_f32() / scale);
    Bounds::from_corners(
        point(logical(bounds.left()), logical(bounds.top())),
        point(logical(bounds.right()), logical(bounds.bottom())),
    )
}

fn holds_bounds(outer: Bounds<Pixels>, inner: Bounds<Pixels>) -> bool {
    let slack = px(0.5);
    inner.left() >= outer.left() - slack
        && inner.right() <= outer.right() + slack
        && inner.top() >= outer.top() - slack
        && inner.bottom() <= outer.bottom() + slack
}

fn painted_thumb(cx: &mut VisualTestContext, track: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
    let thumbs: Vec<_> = cx.update(|window, _| {
        let scale = window.scale_factor();
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| !quad.background.is_transparent())
            .map(|quad| logical_bounds(quad.bounds, scale))
            .filter(|fill| {
                holds_bounds(track, *fill) && fill.size.height < track.size.height - px(0.5)
            })
            .collect()
    });
    assert!(thumbs.len() <= 1, "one thumb in {track:?}, not {thumbs:?}");
    thumbs.first().copied()
}

fn painted_fades(
    cx: &mut VisualTestContext,
    list: Bounds<Pixels>,
) -> (Option<Pixels>, Option<Pixels>) {
    cx.update(|window, cx| {
        let surface: gpui_kit::Hsla = rgb(palette(cx).canvas).into();
        let toward = |angle: f32| {
            linear_gradient(
                angle,
                linear_color_stop(surface.opacity(0.), 0.),
                linear_color_stop(surface, 1.),
            )
        };
        let (up, down) = (toward(0.), toward(180.));
        let near = |a: Pixels, b: Pixels| (a - b).abs() < px(0.5);
        let scale = window.scale_factor();
        let (mut top, mut bottom) = (None, None);
        for quad in window.painted_quads() {
            let band = logical_bounds(quad.bounds, scale);
            if !near(band.left(), list.left()) || !near(band.right(), list.right()) {
                continue;
            }
            if quad.background == up && near(band.top(), list.top()) {
                assert!(top.is_none(), "one fade along {list:?}'s top");
                top = Some(band.size.height);
            } else if quad.background == down && near(band.bottom(), list.bottom()) {
                assert!(bottom.is_none(), "one fade along {list:?}'s bottom");
                bottom = Some(band.size.height);
            }
        }
        (top, bottom)
    })
}

/// The manual result draft is code: it draws in the code family with its
/// features, as the read-only panes' editors do.
#[gpui::test]
fn resolution_textarea_uses_the_code_font(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_kit::component::Theme::global_mut(cx).mono_font_family = "Desktop Mono".into();
    });
    let cx = cx.add_empty_window();
    let text = cx.update(|window, cx| {
        let editor = cx.new(|cx| TextareaState::new(window, cx));
        resolution_textarea(&editor, DRAFT_LINES, cx)
            .style()
            .text
            .clone()
    });
    assert_eq!(text.font_family.as_deref(), Some("Desktop Mono"));
    let features = text.font_features.expect("code features");
    assert_eq!(features.is_calt_enabled(), Some(false));
    assert!(features.tag_value_list().contains(&("liga".into(), 0)));
}

/// A conflict view over the working file `text`, alone in its window,
/// with its result draft open.
fn conflict_window(
    cx: &mut TestAppContext,
    text: String,
) -> (Entity<ConflictView>, &mut VisualTestContext) {
    cx.update(gpui_kit::init);
    let captured = Rc::new(RefCell::new(None));
    let observed = captured.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let mut snapshot = snapshot();
        snapshot.working.as_mut().unwrap().bytes = text.into_bytes();
        let presentation = Arc::new(Presentation::prepare(snapshot));
        let key = gitturtle_prefs::recovery_drafts::Key::conflict(
            std::path::Path::new("isolated-conflict-fixture"),
            &presentation.snapshot.path,
            presentation.identity.durable.clone(),
        );
        let view =
            cx.new(|cx| ConflictView::new(presentation, key, None, MAX_DIFF_BYTES, window, cx));
        *captured.borrow_mut() = Some(view.clone());
        gpui_kit::component::Root::new(view, window, cx)
    });
    let view = observed.borrow_mut().take().unwrap();
    (view, cx)
}

fn draw(cx: &mut VisualTestContext) {
    for _ in 0..2 {
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }
}

/// A review of a two-block conflict with its result draft open and a
/// matching saved draft offered, so every one of its controls is drawn.
fn review_window(cx: &mut TestAppContext) -> (Entity<ConflictView>, &mut VisualTestContext) {
    let mut text = String::new();
    for _ in 0..2 {
        text.push_str("<<<<<<< current\ncurrent\n=======\nincoming\n>>>>>>> incoming\n");
        for line in 0..20 {
            text.push_str(&format!("line {line}\n"));
        }
    }
    let (view, cx) = conflict_window(cx, text);
    cx.update(|_, cx| {
        gitturtle_theme::ThemeChoice::Midnight.apply(None, cx);
        view.update(cx, |view, cx| {
            view.durable_saved = Some((true, "saved\n".into()));
            cx.notify();
        })
    });
    (view, cx)
}

/// The review's controls, by the debug selector each is drawn under,
/// which is also the id its Button tracks focus under.
const REVIEW_CONTROLS: [&str; 19] = [
    "saved-conflict-drafts",
    "conflict-branches",
    "conflict-base",
    "conflict-block-mode",
    "conflict-whole-mode",
    "external-conflict-editor",
    "previous-conflict-block",
    "next-conflict-block",
    "accept-current-block",
    "accept-incoming-block",
    "accept-both-block",
    "copy-saved-conflict",
    "restore-saved-conflict",
    "resolve-current",
    "resolve-incoming",
    "manual-resolution",
    "mark-conflict-resolved",
    "save-conflict-draft",
    "save-conflict-resolution",
];

/// The control of the review holding focus: a Button by its selector,
/// the result draft as `conflict-result-draft`, a version's text as
/// `base-version`, `current-version` or `incoming-version`.
fn focused_control(
    cx: &mut VisualTestContext,
    view: &Entity<ConflictView>,
) -> Option<&'static str> {
    cx.update(|window, cx| {
        let view = view.read(cx);
        if let Some(id) = view.body.focused(window) {
            return REVIEW_CONTROLS
                .into_iter()
                .find(|control| ElementId::from(*control) == id);
        }
        if view.resolution_focused(window, cx) {
            return Some("conflict-result-draft");
        }
        view.readers.iter().enumerate().find_map(|(side, reader)| {
            reader
                .as_ref()
                .filter(|reader| reader.focus_handle(cx).contains_focused(window, cx))
                .map(|_| ["base-version", "current-version", "incoming-version"][side])
        })
    })
}

/// With the body at its top and focus on its first control, presses
/// `key` until focus reaches the result draft, which keeps Tab and
/// Shift+Tab for indenting, or comes back to a control it has visited,
/// and returns the controls focus lay on in order, the first control
/// among them for Tab. After each press the focused control, grown by its
/// ring's room, lies inside the review's body as drawn, and so it does in
/// every frame painted after the press, the first that draws the focus
/// included.
fn walk(
    cx: &mut VisualTestContext,
    view: &Entity<ConflictView>,
    key: &str,
    at: &str,
) -> Vec<&'static str> {
    const FIRST: &str = "saved-conflict-drafts";
    let body = cx.read(|cx| view.read(cx).body.clone());
    let room = cx.read(button_ring_room);
    let slack = px(0.01);
    cx.update(|window, cx| {
        body.scroll().set_offset(Point::default());
        body.focus(FIRST, cx).focus(window, cx);
    });
    settle(cx);
    assert_eq!(focused_control(cx, view), Some(FIRST), "{at}");
    let mut visited = Vec::new();
    if key == "tab" {
        visited.push(FIRST);
    }
    for _ in 0..REVIEW_CONTROLS.len() + 4 {
        body.take_painted();
        cx.simulate_keystrokes(key);
        settle(cx);
        let control = focused_control(cx, view)
            .unwrap_or_else(|| panic!("{at}: {key} focuses a control of the review"));
        if visited.contains(&control) {
            break;
        }
        let review = cx.debug_bounds("conflict-review").expect("the review");
        let drawn = match control {
            "conflict-result-draft" => cx.debug_bounds(control),
            control if control.ends_with("-version") => None,
            control => cx.debug_bounds(control),
        };
        if let Some(drawn) = drawn {
            let ring = drawn.dilate(room);
            assert!(
                ring.top() + slack >= review.top() && ring.bottom() <= review.bottom() + slack,
                "{at}: after {key}, {control} with its ring, {ring:?}, lies outside the \
                 review's body, {review:?}"
            );
        }
        let frames = body.take_painted();
        assert!(
            !frames.is_empty(),
            "{at}: {key} onto {control} paints the body"
        );
        for (index, frame) in frames.iter().enumerate() {
            let ring = frame
                .control
                .unwrap_or_else(|| panic!("{at}: frame {index} after {key} draws {control}"))
                .dilate(room);
            assert!(
                ring.top() + slack >= frame.viewport.top()
                    && ring.bottom() <= frame.viewport.bottom() + slack,
                "{at}: frame {index} after {key} paints {control} with its ring, {ring:?}, \
                 outside the body, {:?}",
                frame.viewport
            );
        }
        visited.push(control);
        if control == "conflict-result-draft" {
            break;
        }
    }
    visited
}

/// Every control Tab or Shift+Tab reaches in a short window is drawn
/// whole with its ring inside the review's body, which scrolls, in every
/// frame after the key. In a 461 × 490 half tile, at 13 pt with 12 pt
/// code and at 18 pt with 18 pt code, the review is taller than the
/// window: laid out at the window's height, it left Save draft… at
/// y 643.5 and 1,008.5 and every action below the result draft under the
/// window's foot, out of reach, and the result draft cut by it. The body
/// scrolls as one, the versions keeping their 100 px and the draft its
/// eight whole lines, and its scrollbar runs in a gutter at its right,
/// clear of every control and ring. Once the draft has no unresolved
/// block, Shift+Tab reaches Save and stage result… whole too.
#[gpui::test]
async fn a_short_window_scrolls_the_review_and_tab_reveals_each_control(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (view, cx) = review_window(cx);
    cx.simulate_resize(size(px(461.), px(490.)));
    let body = cx.read(|cx| view.read(cx).body.clone());
    let room = cx.read(button_ring_room);
    for (interface, code, pitch) in [(13, 12, px(18.)), (18, 18, px(27.))] {
        let at = format!("{interface} pt, code {code} pt, two blocks unresolved");
        cx.update(|window, cx| {
            apply_text_sizes(interface, code, window, cx);
            body.scroll().set_offset(Point::default());
        });
        settle(cx);
        assert!(
            body.scroll().max_offset().y > px(0.),
            "{at}: the review is taller than its body"
        );
        assert_eq!(
            rendered(cx, "conflict-versions").size.height,
            px(100.),
            "{at}: the versions keep their 100 px"
        );
        assert_eq!(
            rendered(cx, "conflict-result-draft").size.height,
            pitch * 8. + px(18.),
            "{at}: the draft keeps its eight whole lines"
        );

        // The scrollbar runs the body's height in its gutter, at its
        // right, and the controls and their rings end before it.
        let review = rendered(cx, "conflict-review");
        assert!(
            cx.debug_bounds("conflict-review-scrollbar").is_some(),
            "{at}: the body draws its scrollbar"
        );
        let track = Bounds::from_corners(
            point(review.right() - Scrollbar::width(), review.top()),
            review.bottom_right(),
        );
        assert!(
            painted_thumb(cx, track).is_some(),
            "{at}: the scrollbar paints its thumb at the body's right, in {track:?}"
        );
        for control in REVIEW_CONTROLS
            .into_iter()
            .chain(["conflict-result-draft", "conflict-versions"])
        {
            let ring = rendered(cx, control).dilate(room);
            assert!(
                ring.right() <= track.left() + px(0.01),
                "{at}: {control} with its ring, {ring:?}, reaches the scrollbar, {track:?}"
            );
        }

        let forward = walk(cx, &view, "tab", &at);
        assert_eq!(
            forward,
            [
                "saved-conflict-drafts",
                "conflict-branches",
                "conflict-base",
                "conflict-block-mode",
                "conflict-whole-mode",
                "external-conflict-editor",
                "next-conflict-block",
                "accept-current-block",
                "accept-incoming-block",
                "accept-both-block",
                "current-version",
                "incoming-version",
                "copy-saved-conflict",
                "restore-saved-conflict",
                "resolve-current",
                "resolve-incoming",
                "manual-resolution",
                "conflict-result-draft",
            ],
            "{at}: Tab's stops"
        );
        assert!(
            body.scroll().offset().y < px(0.),
            "{at}: Tab scrolled the body"
        );
        let backward = walk(cx, &view, "shift-tab", &at);
        assert_eq!(
            backward,
            ["save-conflict-draft", "conflict-result-draft"],
            "{at}: Shift+Tab's stops"
        );
    }

    // The saved draft, which holds no conflict, restored as Restore
    // saved draft does: once it is parsed, Save and stage result… acts.
    cx.update(|window, cx| view.update(cx, |view, cx| view.restore_saved_draft(window, cx)));
    let parse = cx.update(|_, cx| view.update(cx, |view, _| view.block_task.take()));
    parse.expect("restoring parses the draft").await;
    for (interface, code) in [(13, 12), (18, 18)] {
        let at = format!("{interface} pt, code {code} pt, resolved");
        cx.update(|window, cx| apply_text_sizes(interface, code, window, cx));
        settle(cx);
        assert!(
            body.scroll().max_offset().y > px(0.),
            "{at}: the review is taller than its body"
        );
        assert_eq!(
            walk(cx, &view, "tab", &at),
            [
                "saved-conflict-drafts",
                "conflict-branches",
                "conflict-base",
                "conflict-whole-mode",
                "external-conflict-editor",
                "resolve-current",
                "resolve-incoming",
                "manual-resolution",
                "conflict-result-draft",
            ],
            "{at}: Tab's stops"
        );
        assert_eq!(
            walk(cx, &view, "shift-tab", &at),
            [
                "save-conflict-resolution",
                "save-conflict-draft",
                "conflict-result-draft"
            ],
            "{at}: Shift+Tab's stops"
        );
    }
    cx.update(|window, cx| apply_text_sizes(13, 12, window, cx));
}

/// A click that moves focus into the result draft, on Next or Previous or
/// on Edit result, has the body show the draft whole with its ring's
/// room in a 461 × 490 window, at 13 pt with 12 pt code and at 18 pt with
/// 18 pt code: the draft, 162 and 234 px tall, is shorter than the
/// 490 px body at both, so neither shows only its top. Revealed only for
/// the keyboard, a click on Next at 13 pt focused the draft at y 475–637
/// with the body still at its top, about 15 px of it in view.
#[gpui::test]
fn a_click_that_focuses_the_draft_shows_it_whole(cx: &mut TestAppContext) {
    let (view, cx) = review_window(cx);
    cx.simulate_resize(size(px(461.), px(490.)));
    let body = cx.read(|cx| view.read(cx).body.clone());
    let room = cx.read(button_ring_room);
    let slack = px(0.01);
    let assert_draft_shown = |cx: &mut VisualTestContext, after: &str| {
        assert_eq!(
            focused_control(cx, &view),
            Some("conflict-result-draft"),
            "{after} focuses the draft"
        );
        let review = rendered(cx, "conflict-review");
        let ring = rendered(cx, "conflict-result-draft").dilate(room);
        assert!(
            ring.top() + slack >= review.top() && ring.bottom() <= review.bottom() + slack,
            "after {after}, the draft with its ring, {ring:?}, lies outside the body, \
             {review:?}, at offset {:?}",
            body.scroll().offset().y
        );
    };
    for (interface, code, step) in [
        (13, 12, "next-conflict-block"),
        (18, 18, "previous-conflict-block"),
    ] {
        let at = format!("{interface} pt, code {code} pt");
        // Focus elsewhere and the body at its top, where the draft lies
        // past its foot.
        cx.update(|window, cx| {
            apply_text_sizes(interface, code, window, cx);
            window.blur(cx);
            body.scroll().set_offset(Point::default());
        });
        settle(cx);
        let review = rendered(cx, "conflict-review");
        assert!(
            rendered(cx, "conflict-result-draft").bottom() > review.bottom(),
            "{at}: the draft lies past the body's foot"
        );
        let center = rendered(cx, step).center();
        cx.simulate_click(center, Modifiers::default());
        settle(cx);
        assert_draft_shown(cx, &format!("{at}: a click on {step}"));

        // Edit result scrolled to the body's foot, the draft below it.
        cx.update(|window, cx| window.blur(cx));
        settle(cx);
        let edit = rendered(cx, "manual-resolution");
        let offset = body.scroll().offset().y - (edit.bottom() + px(4.) - review.bottom());
        cx.update(|window, _| {
            body.scroll().set_offset(point(px(0.), offset.min(px(0.))));
            window.refresh();
        });
        settle(cx);
        assert!(
            rendered(cx, "conflict-result-draft").bottom() > review.bottom(),
            "{at}: below Edit result, the draft lies past the body's foot"
        );
        let center = rendered(cx, "manual-resolution").center();
        cx.simulate_click(center, Modifiers::default());
        settle(cx);
        assert_draft_shown(cx, &format!("{at}: a click on Edit result"));
    }
    cx.update(|window, cx| apply_text_sizes(13, 12, window, cx));
}

/// Where the review fits, as in a 1,480 × 800 window at 13 pt with 12 pt
/// code and at 18 pt with 18 pt code, nothing scrolls, the body keeps no
/// gutter and draws no scrollbar, and the review and every control lie
/// where they did before the body scrolled, the versions taking the
/// room the rest leaves.
#[gpui::test]
fn a_review_that_fits_scrolls_nothing_and_moves_nothing(cx: &mut TestAppContext) {
    /// An element's debug selector and where it was drawn: x, y, width
    /// and height.
    type Drawn = (&'static str, (f32, f32, f32, f32));
    /// Where each was drawn before the body scrolled (`82f71ae1`), at
    /// 13 pt with 12 pt code.
    const AT_13: [Drawn; 22] = [
        ("conflict-review", (0., 0., 1480., 800.)),
        ("conflict-versions", (0., 110., 1480., 368.)),
        ("saved-conflict-drafts", (9.5, 6.5, 114., 28.)),
        ("conflict-branches", (130., 6.5, 92., 28.)),
        ("conflict-base", (228.5, 6.5, 49., 28.)),
        ("conflict-block-mode", (284., 6.5, 121., 28.)),
        ("conflict-whole-mode", (411.5, 6.5, 92., 28.)),
        ("external-conflict-editor", (1349.5, 6.5, 121., 28.)),
        ("previous-conflict-block", (9.5, 74.5, 78., 28.)),
        ("next-conflict-block", (94., 74.5, 49., 28.)),
        ("accept-current-block", (149.5, 74.5, 121., 28.)),
        ("accept-incoming-block", (277., 74.5, 128., 28.)),
        ("accept-both-block", (411.5, 74.5, 100., 28.)),
        ("copy-saved-conflict", (452., 510., 150., 28.)),
        ("restore-saved-conflict", (608.5, 510., 157., 28.)),
        ("resolve-current", (142., 544.5, 143., 28.)),
        ("resolve-incoming", (291.5, 544.5, 150., 28.)),
        ("manual-resolution", (1370.5, 544.5, 100., 28.)),
        ("conflict-result-draft", (9.5, 597., 1461., 162.)),
        ("mark-conflict-resolved", (9.5, 765.5, 150., 28.)),
        ("save-conflict-draft", (166., 765.5, 100., 28.)),
        ("save-conflict-resolution", (272.5, 765.5, 179., 28.)),
    ];
    /// The same at 18 pt with 18 pt code.
    const AT_18: [Drawn; 22] = [
        ("conflict-review", (0., 0., 1480., 800.)),
        ("conflict-versions", (0., 152., 1480., 193.)),
        ("saved-conflict-drafts", (13.5, 9., 158., 39.)),
        ("conflict-branches", (180.5, 9., 128., 39.)),
        ("conflict-base", (317.5, 9., 68., 39.)),
        ("conflict-block-mode", (394.5, 9., 168., 39.)),
        ("conflict-whole-mode", (571.5, 9., 128., 39.)),
        ("external-conflict-editor", (1298.5, 9., 168., 39.)),
        ("previous-conflict-block", (13.5, 103., 108., 39.)),
        ("next-conflict-block", (130.5, 103., 68., 39.)),
        ("accept-current-block", (207.5, 103., 168., 39.)),
        ("accept-incoming-block", (384.5, 103., 178., 39.)),
        ("accept-both-block", (571.5, 103., 138., 39.)),
        ("copy-saved-conflict", (626.5, 388.5, 208.5, 39.)),
        ("restore-saved-conflict", (844., 388.5, 218., 39.)),
        ("resolve-current", (196.5, 436.5, 198., 39.)),
        ("resolve-incoming", (403.5, 436.5, 208., 39.)),
        ("manual-resolution", (1328.5, 436.5, 138., 39.)),
        ("conflict-result-draft", (13.5, 509., 1453., 234.)),
        ("mark-conflict-resolved", (13.5, 752., 208., 39.)),
        ("save-conflict-draft", (230.5, 752., 138., 39.)),
        ("save-conflict-resolution", (377.5, 752., 248., 39.)),
    ];
    let (view, cx) = review_window(cx);
    cx.simulate_resize(size(px(1480.), px(800.)));
    let body = cx.read(|cx| view.read(cx).body.clone());
    for (interface, code, laid_out) in [(13, 12, AT_13), (18, 18, AT_18)] {
        let at = format!("{interface} pt, code {code} pt");
        cx.update(|window, cx| apply_text_sizes(interface, code, window, cx));
        settle(cx);
        assert_eq!(
            body.scroll().max_offset().y,
            px(0.),
            "{at}: the review fits its body"
        );
        assert_eq!(body.scroll().offset().y, px(0.), "{at}");
        assert!(
            cx.debug_bounds("conflict-review-scrollbar").is_none(),
            "{at}: a body that fits draws no scrollbar"
        );
        let moved: Vec<_> = laid_out
            .into_iter()
            .filter_map(|(selector, (x, y, width, height))| {
                let before = Bounds::new(point(px(x), px(y)), size(px(width), px(height)));
                let drawn = cx.debug_bounds(selector);
                (drawn != Some(before)).then(|| format!("{selector}: {drawn:?}, was {before:?}"))
            })
            .collect();
        assert!(moved.is_empty(), "{at}: moved\n{}", moved.join("\n"));
    }
    cx.update(|window, cx| apply_text_sizes(13, 12, window, cx));
}

/// At 1,480 × 800, where the review fits, its column is measured before
/// layout only where what sets its height changes: a frame drawn again
/// at rest, a caret blink and a keystroke in the result draft measure
/// nothing; a resize, a section opening and Edit result measure it once.
/// It was measured in every frame drawn while the review fit.
#[gpui::test]
async fn the_review_measures_its_column_only_as_its_height_can_change(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (view, cx) = review_window(cx);
    cx.simulate_resize(size(px(1480.), px(800.)));
    settle(cx);
    let body = cx.read(|cx| view.read(cx).body.clone());
    assert_eq!(body.scroll().max_offset().y, px(0.), "the review fits");
    // The measures since the last call.
    let mut last = cx.read(|cx| view.read(cx).measures);
    let mut since = |cx: &mut VisualTestContext| {
        let now = cx.read(|cx| view.read(cx).measures);
        now - std::mem::replace(&mut last, now)
    };
    let editor = cx.read(|cx| view.read(cx).resolution.clone().expect("the draft"));

    cx.update(|window, _| window.refresh());
    settle(cx);
    assert_eq!(since(cx), 0, "a frame drawn again");

    // The caret at the draft's end, where a keystroke changes no block.
    cx.update(|window, cx| {
        let end = editor.read(cx).text().len();
        editor.update(cx, |editor, cx| editor.set_selected_range(end..end, cx));
        window.focus(&editor.focus_handle(cx), cx);
    });
    settle(cx);
    since(cx);
    // A blink redraws the draft, as its caret's timer does.
    editor.update(cx, |_, cx| cx.notify());
    settle(cx);
    assert_eq!(since(cx), 0, "a caret blink");
    cx.simulate_input("x");
    // The block review the edit starts runs on its own thread.
    let parse = cx.update(|_, cx| view.update(cx, |view, _| view.block_task.take()));
    if let Some(parse) = parse {
        parse.await;
    }
    settle(cx);
    assert!(
        cx.read(|cx| view.read(cx).accepted_draft.ends_with('x')),
        "the keystroke edits the draft"
    );
    assert_eq!(since(cx), 0, "a keystroke in the draft");

    cx.simulate_resize(size(px(1480.), px(780.)));
    settle(cx);
    assert_eq!(since(cx), 1, "a resize");

    let base = rendered(cx, "conflict-base");
    cx.simulate_click(base.center(), Modifiers::default());
    settle(cx);
    assert!(cx.read(|cx| view.read(cx).base), "Base opens");
    assert_eq!(since(cx), 1, "opening the base");

    cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.resolution = None;
            cx.notify();
        })
    });
    settle(cx);
    since(cx);
    let edit = rendered(cx, "manual-resolution");
    cx.simulate_click(edit.center(), Modifiers::default());
    settle(cx);
    assert!(
        cx.read(|cx| view.read(cx).resolution.is_some()),
        "Edit result opens the draft"
    );
    assert_eq!(since(cx), 1, "Edit result");
}

/// `text` as the result draft, its block review scheduled, as Restore
/// saved draft sets it.
fn set_draft(cx: &mut VisualTestContext, view: &Entity<ConflictView>, text: &str) {
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            let editor = view.resolution.clone().expect("the draft");
            editor.update(cx, |editor, cx| {
                editor.set_value(text.to_string(), window, cx)
            });
            view.accepted_draft = text.into();
            view.schedule_blocks(window, cx);
        })
    });
}

/// Holds `view`'s block review worker until the returned sender sends,
/// and the job that holds it, so a review started now stays under way.
async fn hold_block_review(
    cx: &mut VisualTestContext,
    view: &Entity<ConflictView>,
) -> (
    std::sync::mpsc::Sender<()>,
    impl std::future::Future<Output = ()> + use<>,
) {
    let (release, wait) = std::sync::mpsc::channel();
    let (started, ready) = std::sync::mpsc::channel();
    let held = cx.update(|_, cx| {
        view.read(cx).block_executor.submit_read(move || {
            let _ = started.send(());
            let _ = wait.recv();
            Ok(())
        })
    });
    ready.recv().unwrap();
    (release, async move {
        held.await.unwrap().unwrap();
    })
}

/// Releases `held` and waits for the block review behind it to land.
async fn land_block_review(
    cx: &mut VisualTestContext,
    view: &Entity<ConflictView>,
    release: std::sync::mpsc::Sender<()>,
    held: impl std::future::Future<Output = ()>,
) {
    release.send(()).unwrap();
    held.await;
    let parse = cx.update(|_, cx| view.update(cx, |view, _| view.block_task.take()));
    parse.expect("the block review is scheduled").await;
    assert!(
        !cx.read(|cx| view.read(cx).block_pending),
        "the block review lands"
    );
}

/// Restore saved draft at 18 pt in a 461 × 490 half tile, where the
/// blocks' status takes two lines: "Updating conflict blocks…" stands in
/// the status's own height from the frame that starts the review to the
/// frame it lands in, and the result draft below it stays where that
/// frame drew it. Its one line replaced the blocks' two, and the draft
/// moved 27 px as the review began and again as it landed.
#[gpui::test]
async fn the_block_status_keeps_its_height_through_the_review(cx: &mut TestAppContext) {
    const AT: &str = "461 × 490, 18 pt, code 18 pt";
    cx.executor().allow_parking();
    let (view, cx) = review_window(cx);
    let (body, saved) = cx.read(|cx| {
        let view = view.read(cx);
        (view.body.clone(), format!("{}kept\n", view.accepted_draft))
    });
    cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.durable_saved = Some((true, saved));
            cx.notify();
        })
    });
    cx.simulate_resize(size(px(461.), px(490.)));
    cx.update(|window, cx| apply_text_sizes(18, 18, window, cx));
    settle(cx);
    let room = cx.read(button_ring_room);
    let two_lines = cx.read(|cx| view.read(cx).block_status());
    let before = rendered(cx, "conflict-block-status").size.height;
    assert!(
        before > ui_text(12.) * 2.,
        "{AT}: {two_lines:?} takes two lines, {before:?}"
    );

    let (release, held) = hold_block_review(cx, &view).await;
    cx.update(|window, cx| {
        body.reveal_next_focus();
        body.focus("restore-saved-conflict", cx).focus(window, cx);
    });
    settle(cx);
    let restore = rendered(cx, "restore-saved-conflict");
    cx.simulate_click(restore.center(), Modifiers::default());
    settle(cx);
    assert!(
        cx.read(|cx| view.read(cx).block_pending),
        "{AT}: Restore saved draft starts a block review"
    );
    assert_eq!(
        rendered(cx, "conflict-block-status").size.height,
        before,
        "{AT}: the status keeps its height as the review runs"
    );
    assert!(
        written::announced("conflict-block-status").is_some(),
        "{AT}: the status stays a live region"
    );
    let draft = rendered(cx, "conflict-result-draft");

    body.take_painted();
    land_block_review(cx, &view, release, held).await;
    settle(cx);
    assert_eq!(
        cx.read(|cx| view.read(cx).block_status()),
        two_lines,
        "{AT}: the review lands the blocks' status"
    );
    assert_eq!(
        rendered(cx, "conflict-block-status").size.height,
        before,
        "{AT}: the landed status is as tall as the review's"
    );
    assert_eq!(
        rendered(cx, "conflict-result-draft"),
        draft,
        "{AT}: the draft stays as the review lands"
    );
    assert_drawn_where_it_stays(cx, &view, room, &format!("{AT}: the review lands"));
    cx.update(|window, cx| apply_text_sizes(13, 12, window, cx));
}

/// Every side of `view` with no reader draws its message whole inside
/// the versions, above the footer, the versions no shorter than their
/// 100 px and the body scrolling for it.
fn assert_messages_stay_inside_the_versions(
    cx: &mut VisualTestContext,
    view: &Entity<ConflictView>,
    at: &str,
) {
    let body = cx.read(|cx| view.read(cx).body.clone());
    let versions = rendered(cx, "conflict-versions");
    assert!(
        versions.size.height >= px(100.),
        "{at}: the versions keep their 100 px, {versions:?}"
    );
    let mut shown = 0;
    for (side, selector) in [
        "conflict-side-message-0",
        "conflict-side-message-1",
        "conflict-side-message-2",
    ]
    .into_iter()
    .enumerate()
    {
        let Some(message) = cx.debug_bounds(selector) else {
            continue;
        };
        shown += 1;
        assert!(
            message.top() >= versions.top() - px(0.01)
                && message.bottom() <= versions.bottom() + px(0.01),
            "{at}: side {side}'s message, {message:?}, lies inside the versions, \
             {versions:?}"
        );
    }
    assert!(shown > 0, "{at}: a side draws its message");
    assert!(
        body.scroll().max_offset().y > Pixels::ZERO,
        "{at}: the body scrolls rather than cut the message"
    );
}

/// Each side's message where it has no reader, no unresolved blocks
/// left, a binary file or a side missing, stays whole inside the versions
/// at 18 pt in a 461 × 490 half tile. It wraps to several lines beside
/// the other side, and past a fixed 100 px, the footer drawn over its
/// foot. The column's measure counts the message, so the first frame
/// that overflows keeps the scrollbar's gutter. Where the review fits,
/// at 1,480 × 800, the versions still take the room the rest leaves them.
#[gpui::test]
async fn each_sides_message_stays_inside_the_versions_in_a_half_tile(cx: &mut TestAppContext) {
    const BLOCK: &str = "<<<<<<< current\ncurrent\n=======\nincoming\n>>>>>>> incoming\n";
    // A line of the message at 18 pt, by which the gutter can rewrap it.
    const ONE_LINE: Pixels = px(30.);

    // No unresolved block left in the result, in block mode, reached
    // where the review fits, so the frame that first overflows measures
    // the column.
    let (view, cx) = conflict_window(cx, BLOCK.to_string());
    cx.executor().allow_parking();
    let body = cx.read(|cx| view.read(cx).body.clone());
    cx.update(|window, cx| apply_text_sizes(18, 18, window, cx));
    cx.simulate_resize(size(px(1480.), px(800.)));
    settle(cx);
    set_draft(cx, &view, "resolved\n");
    let parse = cx.update(|_, cx| view.update(cx, |view, _| view.block_task.take()));
    parse.expect("the draft schedules a block review").await;
    settle(cx);
    assert!(cx.read(|cx| view.read(cx).blocks.is_empty()));
    assert_eq!(
        body.scroll().max_offset().y,
        Pixels::ZERO,
        "the review fits at 1,480 × 800"
    );
    cx.simulate_resize(size(px(461.), px(490.)));
    settle(cx);
    assert_messages_stay_inside_the_versions(cx, &view, "no unresolved block left");
    let measured = cx.read(|cx| view.read(cx).measured_column);
    let laid = body.scroll().bounds().size.height + body.scroll().max_offset().y;
    assert!(
        measured + ONE_LINE >= laid,
        "the column's measure, {measured:?}, counts the message the layout gives {laid:?}"
    );

    // A binary version and an absent one, in the whole file's versions.
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            let mut snapshot = (*view.presentation.snapshot).clone();
            snapshot.current.as_mut().unwrap().content.bytes = vec![0, 159, 146, 150];
            snapshot.incoming = None;
            view.presentation = Arc::new(Presentation::prepare(snapshot));
            view.block_mode = false;
            view.readers = [None, None, None];
            view.prepare_readers(window, cx);
            cx.notify();
        })
    });
    settle(cx);
    assert_messages_stay_inside_the_versions(cx, &view, "a binary side and an absent one");

    // Where the review fits, the versions take the room the rest leaves.
    cx.simulate_resize(size(px(1480.), px(800.)));
    settle(cx);
    let versions = rendered(cx, "conflict-versions");
    assert!(
        versions.size.height > px(200.),
        "at 1,480 × 800 the versions take the room the rest leaves, {versions:?}"
    );
    cx.update(|window, cx| apply_text_sizes(13, 12, window, cx));
}

/// Restore saved draft with a draft that has no markers, at 18 pt in a
/// 461 × 490 half tile: as the review lands no blocks, the sides' text
/// gives way to their taller messages, and every frame draws the focused
/// draft whole with its ring where it stays, and so do the frames of a
/// review that lands an unclosed marker's issue with still no blocks,
/// takes it away, or brings the blocks back. Left where it lay, the
/// draft was pushed down past the body's foot as the review landed.
#[gpui::test]
async fn a_review_that_lands_no_blocks_draws_the_draft_where_it_stays(cx: &mut TestAppContext) {
    const AT: &str = "461 × 490, 18 pt, code 18 pt";
    cx.executor().allow_parking();
    let (view, cx) = review_window(cx);
    let (body, blocks) = cx.read(|cx| {
        let view = view.read(cx);
        (view.body.clone(), view.accepted_draft.clone())
    });
    cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.durable_saved = Some((true, "resolved\n".into()));
            cx.notify();
        })
    });
    cx.simulate_resize(size(px(461.), px(490.)));
    cx.update(|window, cx| apply_text_sizes(18, 18, window, cx));
    settle(cx);
    let room = cx.read(button_ring_room);

    let (release, held) = hold_block_review(cx, &view).await;
    cx.update(|window, cx| {
        body.reveal_next_focus();
        body.focus("restore-saved-conflict", cx).focus(window, cx);
    });
    settle(cx);
    let restore = rendered(cx, "restore-saved-conflict");
    cx.simulate_click(restore.center(), Modifiers::default());
    settle(cx);
    assert!(
        cx.read(|cx| view.read(cx).block_pending),
        "{AT}: Restore saved draft starts a block review"
    );
    body.take_painted();
    land_block_review(cx, &view, release, held).await;
    settle(cx);
    assert!(
        cx.read(|cx| view.read(cx).blocks.is_empty()),
        "{AT}: the review lands no blocks"
    );
    assert_drawn_where_it_stays(cx, &view, room, &format!("{AT}: no blocks land"));

    // An unclosed marker: still no blocks, but the status and the issue
    // line change, and again as it is taken away.
    for (draft, issue, at) in [
        ("<<<<<<< current\nresolved\n", true, "an unclosed marker"),
        ("resolved\n", false, "the unclosed marker removed"),
    ] {
        let (release, held) = hold_block_review(cx, &view).await;
        set_draft(cx, &view, draft);
        settle(cx);
        body.take_painted();
        land_block_review(cx, &view, release, held).await;
        settle(cx);
        cx.read(|cx| {
            let view = view.read(cx);
            assert!(view.blocks.is_empty(), "{AT}: {at}: no blocks");
            assert_eq!(view.block_issue.is_some(), issue, "{AT}: {at}: the issue");
        });
        assert_drawn_where_it_stays(cx, &view, room, &format!("{AT}: {at}"));
    }

    let (release, held) = hold_block_review(cx, &view).await;
    set_draft(cx, &view, &blocks);
    settle(cx);
    body.take_painted();
    land_block_review(cx, &view, release, held).await;
    settle(cx);
    assert_eq!(
        cx.read(|cx| view.read(cx).blocks.len()),
        2,
        "{AT}: the review brings the blocks back"
    );
    assert_drawn_where_it_stays(cx, &view, room, &format!("{AT}: the blocks come back"));
    cx.update(|window, cx| apply_text_sizes(13, 12, window, cx));
}

/// A block review that lands a status taller than the one it began from,
/// blocks where none remained, measures the review's column again, once:
/// in a 461 px wide half tile at 18 pt with 18 pt code, where the blocks'
/// status takes a line more than "No unresolved blocks in the result",
/// and at a height between the two, the first frame after it lands lays
/// the body out with the gutter, and every frame draws the focused draft
/// where it stays. Kept from while the review ran, the measure left the
/// gutter out of that frame, which drew the draft 434 px wide, and the
/// next drew it 415 px wide beside the gutter. The whole file's versions
/// are shown, so the versions keep their height whatever the review
/// lands.
#[gpui::test]
async fn the_column_is_measured_again_once_a_block_review_lands(cx: &mut TestAppContext) {
    const AT: &str = "461 px wide, 18 pt, code 18 pt";
    cx.executor().allow_parking();
    let (view, cx) = review_window(cx);
    let room = cx.read(button_ring_room);
    let body = cx.read(|cx| view.read(cx).body.clone());
    let (editor, blocks) = cx.read(|cx| {
        let view = view.read(cx);
        (
            view.resolution.clone().expect("the draft"),
            view.accepted_draft.clone(),
        )
    });
    let reach = |cx: &mut VisualTestContext| {
        settle(cx);
        body.scroll().bounds().size.height + body.scroll().max_offset().y
    };
    cx.update(|window, cx| {
        apply_text_sizes(18, 18, window, cx);
        view.update(cx, |view, cx| {
            view.block_mode = false;
            view.readers = [None, None, None];
            view.prepare_readers(window, cx);
            cx.notify();
        });
    });
    // The review's height with the blocks' status, read where it
    // overflows and the draft keeps its eight lines, the draft focused.
    // At this width the gutter rewraps no row, so it is the height the
    // column measures.
    cx.simulate_resize(size(px(461.), px(400.)));
    cx.update(|window, cx| window.focus(&editor.focus_handle(cx), cx));
    let landed = reach(cx);

    // And with no block left, the status a line shorter, and a review
    // that brings the blocks back held on its worker while the window
    // is resized.
    set_draft(cx, &view, "resolved\n");
    let parse = cx.update(|_, cx| view.update(cx, |view, _| view.block_task.take()));
    parse.expect("the draft schedules a block review").await;
    let (release, held) = hold_block_review(cx, &view).await;
    set_draft(cx, &view, &blocks);
    let running = reach(cx);
    assert!(
        cx.read(|cx| view.read(cx).block_pending),
        "{AT}: the draft's block review runs"
    );
    assert!(
        landed > running + px(8.),
        "{AT}: the blocks' status takes a line more than the status the review began \
         from, {landed:?} against {running:?}"
    );

    // The measures since the last call.
    let mut last = cx.read(|cx| view.read(cx).measures);
    let mut since = |cx: &mut VisualTestContext| {
        let now = cx.read(|cx| view.read(cx).measures);
        now - std::mem::replace(&mut last, now)
    };
    cx.simulate_resize(size(px(461.), (landed + running) / 2.));
    settle(cx);
    assert_eq!(
        body.scroll().max_offset().y,
        Pixels::ZERO,
        "{AT}: the review fits while its block review runs"
    );
    assert_eq!(since(cx), 1, "{AT}: a resize while the block review runs");

    // Every frame from here on is drawn after the review lands.
    body.take_painted();
    land_block_review(cx, &view, release, held).await;
    settle(cx);
    assert_eq!(
        cx.read(|cx| view.read(cx).blocks.len()),
        2,
        "{AT}: the review lands the draft's blocks"
    );
    assert!(
        body.scroll().max_offset().y > Pixels::ZERO,
        "{AT}: the review overflows with the blocks' status"
    );
    assert_drawn_where_it_stays(cx, &view, room, &format!("{AT}: the review lands"));
    assert_eq!(since(cx), 1, "{AT}: the block review lands");
    cx.update(|window, cx| apply_text_sizes(13, 12, window, cx));
}

/// Along a track shorter than a scrollbar's thumb moves on, 56 px, as in
/// a window 50 px tall, the body draws no scrollbar and fades the edges
/// it continues past instead: the bottom's at its top, and the top's
/// alone at its end.
#[gpui::test]
fn a_body_too_short_for_a_thumb_fades_the_edges_it_continues_past(cx: &mut TestAppContext) {
    let (view, cx) = review_window(cx);
    cx.simulate_resize(size(px(461.), px(50.)));
    settle(cx);
    let body = cx.read(|cx| view.read(cx).body.clone());
    let review = rendered(cx, "conflict-review");
    assert!(
        body.scroll().max_offset().y > px(0.),
        "the review overflows"
    );
    assert!(
        cx.debug_bounds("conflict-review-scrollbar").is_none(),
        "no scrollbar along a 50 px track"
    );
    assert_eq!(
        painted_fades(cx, review),
        (None, Some(px(8.))),
        "at its top, the bottom edge fades"
    );
    cx.update(|window, _| {
        body.scroll()
            .set_offset(point(px(0.), -body.scroll().max_offset().y));
        window.refresh();
    });
    settle(cx);
    assert_eq!(
        painted_fades(cx, review),
        (Some(px(8.)), None),
        "at its end, the top edge alone fades"
    );
}

/// The manual result draft shows eight whole lines of code at every
/// code size, at the code size's own line height, the pitch of the
/// versions above it: 18 px at the default 12 px, 20 px at 13 and 27 px
/// at 18, whatever the interface size. Its fixed 160 px box drew them
/// at the interface size's 16 px pitch (23 px at 18 pt), so 18 pt code
/// crowded its lines into each other, and held eight whole lines and a
/// cut ninth. The box grows with its lines, and a draft longer than
/// eight lines scrolls inside it.
#[gpui::test]
fn the_result_draft_shows_whole_code_lines_at_the_code_size(cx: &mut TestAppContext) {
    let mut text = String::from("<<<<<<< current\ncurrent\n=======\nincoming\n>>>>>>> incoming\n");
    for line in 0..40 {
        text.push_str(&format!("line {line}\n"));
    }
    let second_line = text.find('\n').unwrap() + 1;
    let (view, cx) = conflict_window(cx, text);
    cx.simulate_resize(size(px(1480.), px(980.)));
    let editor = cx.read(|cx| view.read(cx).resolution.clone().expect("the draft opens"));
    let caret_at = |offset: usize, cx: &mut VisualTestContext| {
        editor.update(cx, |editor, cx| {
            editor.set_selected_range(offset..offset, cx)
        });
        draw(cx);
        cx.read(|cx| editor.read(cx).cursor_layout().expect("a caret").0)
    };
    for (interface, code, pitch) in [
        (13, 12, px(18.)),
        (13, 13, px(20.)),
        (13, 18, px(27.)),
        (18, 12, px(18.)),
        (18, 18, px(27.)),
    ] {
        let at = format!("{interface} pt, code {code} pt");
        cx.update(|window, cx| {
            apply_text_sizes(interface, code, window, cx);
            editor.update(cx, |editor, cx| {
                editor.set_scroll_offset(Point::default(), cx)
            });
        });
        draw(cx);
        let first = caret_at(0, cx);
        let second = caret_at(second_line, cx);
        assert_eq!(
            second.top() - first.top(),
            pitch,
            "{at}: the drawn rows' pitch"
        );
        assert_eq!(
            cx.read(|cx| editor.read(cx).line_height()),
            Some(pitch),
            "{at}"
        );
        let lines = cx.read(|cx| editor.read(cx).input_bounds());
        assert_eq!(
            lines.size.height,
            pitch * 8.,
            "{at}: eight whole lines, none cut"
        );
        let draft = cx.debug_bounds("conflict-result-draft").unwrap();
        assert_eq!(
            draft.size.height,
            pitch * 8. + px(18.),
            "{at}: the lines inside the field's padding and border"
        );

        cx.update(|_, cx| {
            editor.update(cx, |editor, cx| {
                editor.set_scroll_offset(point(px(0.), px(-100_000.)), cx)
            })
        });
        draw(cx);
        let scrolled = cx.read(|cx| editor.read(cx).scroll_offset().y);
        assert!(
            scrolled < -pitch * 30. && scrolled > px(-100_000.),
            "{at}: the 45-line draft scrolls inside its box, to {scrolled:?}"
        );
        assert_eq!(
            cx.debug_bounds("conflict-result-draft"),
            Some(draft),
            "{at}"
        );
    }
    cx.update(|window, cx| apply_text_sizes(13, 12, window, cx));
}

/// Every frame the review's body painted with focus on the result
/// draft of `view` since `body` was last read draws the draft whole with
/// its ring's `room` inside the body, where the last of them draws it.
/// Frames before the draft took focus, as the one a click's press
/// paints with focus on Edit result, are left out.
fn assert_drawn_where_it_stays(
    cx: &mut VisualTestContext,
    view: &Entity<ConflictView>,
    room: Pixels,
    after: &str,
) {
    let (body, draft) = cx.read(|cx| {
        let view = view.read(cx);
        let draft = view
            .resolution
            .as_ref()
            .map(|editor| editor.focus_handle(cx));
        (view.body.clone(), draft)
    });
    let draft = draft.unwrap_or_else(|| panic!("{after}: the draft is open"));
    let frames: Vec<_> = body
        .take_painted()
        .into_iter()
        .filter(|frame| frame.focus.as_ref().is_some_and(|focus| *focus == draft))
        .collect();
    let last = frames
        .last()
        .and_then(|frame| frame.control)
        .unwrap_or_else(|| panic!("{after}: a frame draws the draft"));
    for (index, frame) in frames.iter().enumerate() {
        let draft = frame
            .control
            .unwrap_or_else(|| panic!("{after}: frame {index} draws the draft"));
        let ring = draft.dilate(room);
        assert!(
            ring.top() + px(0.01) >= frame.viewport.top()
                && ring.bottom() <= frame.viewport.bottom() + px(0.01),
            "{after}: frame {index} of {} paints the draft with its ring, {ring:?}, outside \
             the body, {:?}",
            frames.len(),
            frame.viewport
        );
        let moved = (draft.origin - last.origin).map(f32::from);
        assert!(
            moved.x.abs() < 0.01
                && moved.y.abs() < 0.01
                && (draft.size.width - last.size.width).abs() < px(0.01),
            "{after}: frame {index} of {} paints the draft at {draft:?}, not where it stays, \
             {last:?}",
            frames.len()
        );
    }
}

/// At 13 pt with 12 pt code and at 18 pt with 18 pt code, each action
/// that moves focus into the result draft from the body's top draws the
/// draft whole with its ring where it stays in every frame it paints:
/// in a 461 × 490 window, where the review overflows, Next and Previous,
/// clicked and by their keys; and at a height
/// where the review fits without the draft and overflows with it, Edit
/// result, whose draft is what makes the body overflow in the frame
/// that first draws it, so that frame lays the body out with the gutter.
#[gpui::test]
fn each_action_into_the_draft_draws_it_where_it_stays(cx: &mut TestAppContext) {
    let (view, cx) = review_window(cx);
    let room = cx.read(button_ring_room);
    let body = cx.read(|cx| view.read(cx).body.clone());
    let from_top = |cx: &mut VisualTestContext, control: &'static str| {
        cx.update(|window, cx| {
            body.scroll().set_offset(Point::default());
            body.reveal_next_focus();
            body.focus(control, cx).focus(window, cx);
        });
        settle(cx);
        body.take_painted();
    };
    let step = |cx: &mut VisualTestContext, previous: bool| {
        let secondary = cx.read(Modifiers::secondary_key);
        let keystroke = Keystroke {
            modifiers: Modifiers {
                alt: true,
                ..secondary
            },
            key: if previous { "up" } else { "down" }.into(),
            key_char: None,
        };
        cx.update(|window, cx| window.dispatch_keystroke(keystroke, cx));
        settle(cx);
    };
    for (interface, code) in [(13, 12), (18, 18)] {
        let at = format!("{interface} pt, code {code} pt");
        cx.update(|window, cx| apply_text_sizes(interface, code, window, cx));
        cx.simulate_resize(size(px(461.), px(490.)));
        settle(cx);
        assert!(
            body.scroll().max_offset().y > Pixels::ZERO,
            "{at}: the review overflows"
        );

        for (control, label) in [
            ("next-conflict-block", "Next"),
            ("previous-conflict-block", "Previous"),
        ] {
            from_top(cx, "saved-conflict-drafts");
            let drawn = rendered(cx, control);
            cx.simulate_click(drawn.center(), Modifiers::default());
            settle(cx);
            assert_drawn_where_it_stays(cx, &view, room, &format!("{at}: {label} clicked"));
        }
        for (previous, label) in [(false, "Next"), (true, "Previous")] {
            from_top(cx, "saved-conflict-drafts");
            step(cx, previous);
            assert_drawn_where_it_stays(cx, &view, room, &format!("{at}: {label}'s key"));
        }
        assert_eq!(cx.read(|cx| view.read(cx).block_selected), 0, "{at}");

        // The review's height with and without the draft, read where
        // it overflows, and a height between them.
        cx.simulate_resize(size(px(461.), px(200.)));
        settle(cx);
        let reach = |cx: &mut VisualTestContext| {
            settle(cx);
            body.scroll().bounds().size.height + body.scroll().max_offset().y
        };
        let with = reach(cx);
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.resolution = None;
                cx.notify();
            })
        });
        let without = reach(cx);
        assert!(
            with > without + px(40.),
            "{at}: {with:?} with the draft, {without:?} without"
        );
        cx.simulate_resize(size(px(461.), (with + without) / 2.));
        settle(cx);
        assert_eq!(
            body.scroll().max_offset().y,
            Pixels::ZERO,
            "{at}: the review fits without the draft"
        );
        from_top(cx, "manual-resolution");
        let edit = rendered(cx, "manual-resolution");
        cx.simulate_click(edit.center(), Modifiers::default());
        settle(cx);
        assert!(
            body.scroll().max_offset().y > Pixels::ZERO,
            "{at}: the review overflows with the draft"
        );
        assert_drawn_where_it_stays(cx, &view, room, &format!("{at}: Edit result"));
    }
    cx.update(|window, cx| apply_text_sizes(13, 12, window, cx));
}

/// The draft's lines follow the review's room: its eight where they fit
/// whole with the ring's room, each line fewer as the room shrinks past
/// a line, never fewer than three.
#[gpui::test]
fn the_draft_takes_the_whole_lines_its_room_shows(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let cx = cx.add_empty_window();
    cx.update(|window, cx| {
        apply_text_sizes(13, 12, window, cx);
        let ring = px(3.);
        // 18 px lines inside 9 px above and below, and the ring's 3 px.
        let room = |lines: f32| px(18.) * lines + px(18.) + ring * 2.;
        assert_eq!(draft_lines(px(800.), ring, window), DRAFT_LINES);
        assert_eq!(draft_lines(room(8.), ring, window), 8.);
        assert_eq!(draft_lines(room(8.) - px(0.5), ring, window), 7.);
        assert_eq!(draft_lines(room(6.) + px(17.), ring, window), 6.);
        assert_eq!(draft_lines(room(3.), ring, window), 3.);
        assert_eq!(draft_lines(px(40.), ring, window), LEAST_DRAFT_LINES);
    });
}

fn snapshot() -> ConflictPreview {
    let side = |label: &str, oid: char, bytes: &[u8]| ConflictSide {
        label: label.into(),
        oid: oid.to_string().repeat(40),
        content: ConflictContent {
            mode: "100644".into(),
            bytes: bytes.to_vec(),
        },
    };
    ConflictPreview {
        path: PathBuf::from("conflicted.txt"),
        head: Some("a".repeat(40)),
        operation: None,
        base: Some(side("Common ancestor", 'b', b"base\n")),
        current: Some(side("feature · current branch", 'c', b"current\n")),
        incoming: Some(side("main · incoming changes", 'd', b"incoming\n")),
        working: Some(ConflictContent {
            mode: "100644".into(),
            bytes: b"draft\n".to_vec(),
        }),
    }
}

#[gpui::test]
async fn restored_conflict_draft_recomputes_blocks_and_stages_exact_visible_text(
    cx: &mut TestAppContext,
) {
    const ORIGINAL: &str = "<<<<<<< current\ncurrent\n=======\nincoming\n>>>>>>> incoming\n";
    const RESTORED: &str = "Resolved together — 確認\n\nKeep this exact result.\n";
    cx.executor().allow_parking();
    cx.update(gpui_kit::init);
    let captured = Rc::new(RefCell::new(None));
    let observed = captured.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let mut snapshot = snapshot();
        snapshot.working.as_mut().unwrap().bytes = ORIGINAL.as_bytes().to_vec();
        let presentation = Arc::new(Presentation::prepare(snapshot));
        let key = gitturtle_prefs::recovery_drafts::Key::conflict(
            std::path::Path::new("isolated-conflict-fixture"),
            &presentation.snapshot.path,
            presentation.identity.durable.clone(),
        );
        let view = cx.new(|cx| {
            let mut view = ConflictView::new(presentation, key, None, MAX_DIFF_BYTES, window, cx);
            view.durable_saved = Some((true, RESTORED.into()));
            view
        });
        *captured.borrow_mut() = Some(view.clone());
        gpui_kit::component::Root::new(view, window, cx)
    });
    let view = observed.borrow_mut().take().unwrap();
    cx.simulate_resize(size(px(1480.), px(981.)));
    let drafts = Rc::new(RefCell::new(Vec::new()));
    let resolutions = Rc::new(RefCell::new(Vec::new()));
    let observed_drafts = drafts.clone();
    let observed_resolutions = resolutions.clone();
    let _subscription = cx.update(|_, cx| {
        cx.subscribe(&view, move |_, event, _| match event {
            ConflictEvent::Draft(text) => observed_drafts.borrow_mut().push(text.clone()),
            ConflictEvent::Resolve(ConflictResolution::Manual { bytes }) => {
                observed_resolutions.borrow_mut().push(bytes.clone());
            }
            _ => {}
        })
    });
    fn click(cx: &mut VisualTestContext, selector: &'static str) {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let bounds = cx
            .debug_bounds(selector)
            .expect("rendered conflict control");
        cx.simulate_click(bounds.center(), Modifiers::default());
    }
    click(cx, "save-conflict-resolution");
    assert!(
        resolutions.borrow().is_empty(),
        "original markers block staging"
    );

    // Hold the actual block worker so the test also exercises the pending
    // state: restored text cannot become stageable before it is parsed.
    let (release, wait) = std::sync::mpsc::channel();
    let (started, ready) = std::sync::mpsc::channel();
    let held = cx.update(|_, cx| {
        view.read(cx).block_executor.submit_read(move || {
            let _ = started.send(());
            let _ = wait.recv();
            Ok(())
        })
    });
    ready.recv().unwrap();
    click(cx, "restore-saved-conflict");
    cx.read(|cx| {
        let view = view.read(cx);
        assert_eq!(view.resolution.as_ref().unwrap().read(cx).value(), RESTORED);
        assert_eq!(view.accepted_draft, RESTORED);
        assert!(view.block_pending);
        assert!(view.durable_saved.is_none());
    });
    assert_eq!(drafts.borrow().as_slice(), &[RESTORED]);
    click(cx, "save-conflict-resolution");
    assert!(
        resolutions.borrow().is_empty(),
        "pending parsing blocks staging"
    );
    release.send(()).unwrap();
    held.await.unwrap().unwrap();
    let parse = cx.update(|_, cx| view.update(cx, |view, _| view.block_task.take()));
    parse.expect("restoration schedules block review").await;
    cx.read(|cx| {
        let view = view.read(cx);
        assert!(!view.block_pending);
        assert!(view.blocks.is_empty());
        assert!(view.block_issue.is_none());
        assert_eq!(view.block_source, RESTORED);
        assert!(view.readers.iter().all(Option::is_none));
        assert_eq!(view.presentation.result.as_deref(), Some(ORIGINAL));
    });
    click(cx, "save-conflict-resolution");
    assert_eq!(resolutions.borrow().as_slice(), &[RESTORED.as_bytes()]);
}

#[test]
fn the_advertised_block_keys_step_between_blocks() {
    let parse = |key: &str| {
        Keystroke::parse_with_os(
            &key.replace(
                "primary",
                if cfg!(target_os = "macos") {
                    "cmd"
                } else {
                    "ctrl"
                },
            ),
            host_os(),
        )
        .unwrap()
    };
    assert_eq!(block_step(&parse(PREVIOUS_BLOCK)), Some(true));
    assert_eq!(block_step(&parse(NEXT_BLOCK)), Some(false));
    assert_eq!(block_step(&parse("alt-down")), None);
    assert_eq!(block_step(&parse("primary-alt-left")), None);
    #[cfg(not(target_os = "macos"))]
    {
        // Super belongs to the desktop on Linux; the tooltip names Ctrl.
        assert_eq!(block_step(&parse("cmd-alt-down")), None);
        assert_eq!(
            gitturtle_ui::shortcuts::key_label(NEXT_BLOCK),
            "Ctrl+Alt+Down"
        );
    }
}

#[test]
fn source_and_resolution_line_limits_preserve_raw_versions_without_building_editors() {
    let mut snapshot = snapshot();
    let large = vec![b'\n'; MAX_DIFF_LINES + 1];
    snapshot.current.as_mut().unwrap().content.bytes = large.clone();
    snapshot.working.as_mut().unwrap().bytes = large.clone();
    let presentation = Presentation::prepare(snapshot);
    assert!(presentation.sources[0].is_some());
    assert!(presentation.sources[1].is_none());
    assert!(presentation.sources[2].is_some());
    assert!(presentation.result.is_none());
    assert_eq!(
        presentation
            .snapshot
            .current
            .as_ref()
            .unwrap()
            .content
            .bytes,
        large
    );
    assert_eq!(presentation.snapshot.working.as_ref().unwrap().bytes, large);
}

#[test]
fn prepared_blocks_and_stash_labels_describe_the_exact_working_result() {
    let mut preview = snapshot();
    preview.working.as_mut().unwrap().bytes = b"<<<<<<< Updated upstream\ncurrent\n||||||| base\nbase\n=======\nstashed\n>>>>>>> Stashed changes\n".to_vec();
    let presentation = Presentation::prepare(preview);
    assert_eq!(presentation.blocks.len(), 1);
    assert!(presentation.blocks[0].base.is_some());
    assert_eq!(presentation.label(1), "Updated upstream · current worktree");
    assert_eq!(presentation.label(2), "Stashed changes · incoming");
    let result = presentation.result.as_ref().unwrap();
    let chosen =
        choose_conflict_block(result, &presentation.blocks[0], ConflictBlockChoice::Both).unwrap();
    assert_eq!(chosen, "current\nstashed\n");
    let draft = Draft {
        identity: presentation.identity.clone(),
        text: chosen,
    };
    assert!(draft.matches(&presentation.snapshot));
    let mut moved = presentation.snapshot.as_ref().clone();
    moved.current.as_mut().unwrap().oid = "9".repeat(40);
    assert!(!draft.matches(&moved));
}

#[test]
fn text_limits_accept_complete_boundary_values_and_reject_binary_or_oversized_edits() {
    let boundary = "é".repeat(MAX_DIFF_BYTES / 2);
    assert_eq!(draft_issue(boundary.as_bytes(), MAX_DIFF_BYTES), None);
    assert_eq!(
        draft_issue(format!("{boundary}x").as_bytes(), MAX_DIFF_BYTES),
        Some(DraftIssue::Bytes)
    );
    assert_eq!(
        draft_issue(&vec![b'\n'; MAX_DIFF_LINES], MAX_DIFF_BYTES),
        None
    );
    assert_eq!(
        draft_issue(&vec![b'\n'; MAX_DIFF_LINES + 1], MAX_DIFF_BYTES),
        Some(DraftIssue::Lines)
    );
    assert_eq!(
        draft_issue(b"resolution\0hidden", MAX_DIFF_BYTES),
        Some(DraftIssue::Nul)
    );
    assert_eq!(
        draft_issue(b"resolution", 4),
        Some(DraftIssue::RetainedBudget)
    );
}

#[test]
fn paste_bounds_apply_to_the_result_after_replacing_a_selection() {
    let original = "é".repeat(MAX_DIFF_BYTES / 2);
    assert_eq!(
        paste_issue(
            &original,
            0..original.len(),
            "replacement\n",
            MAX_DIFF_BYTES
        ),
        None
    );
    assert_eq!(
        paste_issue(&original, 0..0, "é", MAX_DIFF_BYTES),
        Some(DraftIssue::Bytes)
    );
    assert_eq!(
        paste_issue("before\nafter", 0..7, "\0", MAX_DIFF_BYTES),
        Some(DraftIssue::Nul)
    );
    assert_eq!(
        paste_issue("saved draft", 0..0, "larger ", 12),
        Some(DraftIssue::RetainedBudget)
    );
    assert_eq!(original.len(), MAX_DIFF_BYTES);
}

#[test]
fn stale_working_edits_and_new_conflicts_refuse_restoration_but_preserve_text() {
    let original = Arc::new(snapshot());
    let draft = Draft {
        identity: ConflictIdentity::from(original.as_ref()),
        text: "keep this manual resolution\n".into(),
    };
    let mut refreshed = original.as_ref().clone();
    refreshed.working.as_mut().unwrap().bytes = b"saved by an external editor\n".to_vec();
    assert!(!draft.matches(&refreshed));
    refreshed.incoming.as_mut().unwrap().oid = "e".repeat(40);
    assert!(!draft.matches(&refreshed));
    refreshed = original.as_ref().clone();
    refreshed.current.as_mut().unwrap().content.mode = "100755".into();
    assert!(!draft.matches(&refreshed));
    refreshed = original.as_ref().clone();
    refreshed.head = Some("f".repeat(40));
    assert!(!draft.matches(&refreshed));
    refreshed = original.as_ref().clone();
    refreshed.path = PathBuf::from("another-file.txt");
    assert!(!draft.matches(&refreshed));
    let weak = Arc::downgrade(&original);
    drop(original);
    assert!(
        weak.upgrade().is_none(),
        "retained draft identities must not keep raw preview buffers alive"
    );
    assert_eq!(draft.text, "keep this manual resolution\n");
}

#[test]
fn absent_side_labels_keep_merge_and_rebase_branch_roles_explicit() {
    let merge = operation_side_labels(
        OperationKind::Merge,
        "feature/local",
        "origin/main",
        Some("1234567890abcdef"),
    );
    assert_eq!(merge[1], "feature/local · current branch");
    assert_eq!(merge[2], "origin/main · incoming changes");
    let rebase = operation_side_labels(
        OperationKind::Rebase,
        "feature/local",
        "origin/main",
        Some("1234567890abcdef"),
    );
    assert_eq!(rebase[1], "origin/main · updated base");
    assert_eq!(rebase[2], "feature/local · replayed commit 1234567");
    let mut snapshot = snapshot();
    snapshot.base = None;
    snapshot.current = None;
    let presentation = Presentation::prepare(snapshot);
    assert_eq!(presentation.label(0), "Common ancestor · file absent");
    assert_eq!(
        presentation.label(1),
        "Checked-out commit aaaaaaa · file absent"
    );
    assert_eq!(presentation.label(2), "main · incoming changes");
}
