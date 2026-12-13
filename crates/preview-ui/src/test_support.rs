//! Shared test helpers for `gitturtle-preview-ui` and downstream `crates/app`
//! view tests.

#![forbid(unsafe_code)]

use crate::PreviewHost;
use gitturtle_ui::{
    a11y::written,
    appearance::{self, ThemeChoice, ThemeChoiceExt as _},
    image_lifetime,
    operations::SerialExecutor,
    phrase_runs, shaped_width,
};
use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, Context, Entity, Font, FontWeight, Hsla, IntoElement,
    Modifiers, ParentElement as _, Pixels, Render, ScaledPixels, SharedString, Styled as _,
    TestAppContext, VisualTestContext, Window, canvas,
    component::{Root, Theme, button::Button},
    div,
    gpui::Empty,
    point,
    prelude::*,
    px, rgb, size,
};
use std::rc::Rc;

#[derive(Default)]
pub struct TestPreviewHost;

impl TestPreviewHost {
    pub fn rc() -> Rc<dyn PreviewHost> {
        Rc::new(Self)
    }
}

impl PreviewHost for TestPreviewHost {
    fn preferences_writer(&self, _cx: &App) -> Option<SerialExecutor> {
        None
    }
}

pub fn init_app(cx: &mut TestAppContext) {
    gitturtle_prefs::fresh_test_settings_directory();
    cx.update(|cx| {
        gpui_kit::init(cx);
        image_lifetime::init(cx);
        ThemeChoice::Midnight.apply(None, cx);
    });
}

pub fn init_window(cx: &mut TestAppContext) -> (Entity<Empty>, &mut VisualTestContext) {
    init_app(cx);
    let mut empty = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|_| Empty);
        empty = Some(view.clone());
        Root::new(view, window, cx)
    });
    let empty = empty.expect("window root view");
    cx.simulate_resize(size(px(1000.), px(680.)));
    draw(cx);
    (empty, cx)
}

pub fn draw(cx: &mut VisualTestContext) {
    gitturtle_ui::test_support::draw(cx);
}

pub fn frame(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
    cx.executor().run_until_parked();
}

pub fn text_mark() -> Hsla {
    rgb(0x4183c4).into()
}

pub fn shaped_code_font(
    cx: &mut TestAppContext,
    container: impl Fn(AnyElement, &App) -> AnyElement + 'static,
) -> Font {
    use std::{cell::RefCell, rc::Rc};

    struct Probe<F>(F, Rc<RefCell<Option<Font>>>);
    impl<F: Fn(AnyElement, &App) -> AnyElement + 'static> Render for Probe<F> {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let seen = self.1.clone();
            let probe = canvas(
                move |_, window, _| *seen.borrow_mut() = Some(window.text_style().font()),
                |_, _, _, _| {},
            )
            .w(px(1.))
            .h(px(1.));
            (self.0)(probe.into_any_element(), cx)
        }
    }
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::global_mut(cx).mono_font_family = "Desktop Mono".into();
    });
    let seen = Rc::new(RefCell::new(None));
    let probe = Probe(container, seen.clone());
    let (_, cx) = cx.add_window_view(move |_, _| probe);
    cx.update(|window, cx| window.draw(cx).clear(cx));
    seen.borrow().clone().expect("the probe painted")
}

pub fn rendered(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("rendered {selector}"))
}

fn logical(bounds: Bounds<ScaledPixels>, scale: f32) -> Bounds<Pixels> {
    let to_logical = |value: ScaledPixels| px(value.as_f32() / scale);
    Bounds::from_corners(
        point(to_logical(bounds.left()), to_logical(bounds.top())),
        point(to_logical(bounds.right()), to_logical(bounds.bottom())),
    )
}

fn holds(outer: Bounds<Pixels>, inner: Bounds<Pixels>) -> bool {
    let slack = px(0.5);
    inner.left() >= outer.left() - slack
        && inner.top() >= outer.top() - slack
        && inner.right() <= outer.right() + slack
        && inner.bottom() <= outer.bottom() + slack
}

pub fn painted_thumb(cx: &mut VisualTestContext, track: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
    let thumbs: Vec<_> = cx.update(|window, _| {
        let scale = window.scale_factor();
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| !quad.background.is_transparent())
            .map(|quad| logical(quad.bounds, scale))
            .filter(|fill| holds(track, *fill) && fill.size.height < track.size.height - px(0.5))
            .collect()
    });
    assert!(thumbs.len() <= 1, "one thumb in {track:?}, not {thumbs:?}");
    thumbs.first().copied()
}

pub fn hovered_tooltips(cx: &mut VisualTestContext, selector: &'static str) -> usize {
    const SHOW_DELAY: std::time::Duration = std::time::Duration::from_millis(500);
    let popover = cx.read(|cx| gpui_kit::Background::from(Theme::global(cx).tokens.popover));
    let popups = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| quad.background == popover)
                .map(|quad| quad.bounds)
                .collect::<Vec<_>>()
        })
    };
    let before = popups(cx);
    let control = rendered(cx, selector);
    cx.simulate_mouse_move(control.center(), None, Modifiers::default());
    cx.executor().advance_clock(SHOW_DELAY);
    draw(cx);
    let shown = popups(cx)
        .into_iter()
        .filter(|popup| !before.contains(popup))
        .count();
    cx.simulate_mouse_move(point(px(-1.), px(-1.)), None, Modifiers::default());
    cx.executor().advance_clock(SHOW_DELAY);
    draw(cx);
    shown
}

/// Builds each `Button` in `rows`, lays out its inner base button, runs
/// `write_a11y_info`, and returns the resulting `accesskit::Node`s in order.
pub fn row_nodes(cx: &mut VisualTestContext, rows: Vec<Button>) -> Vec<gpui_kit::accesskit::Node> {
    use gpui_kit::Element as _;
    type Nodes = std::rc::Rc<std::cell::RefCell<Vec<gpui_kit::accesskit::Node>>>;

    fn laid_out<E: gpui_kit::Element>(
        mut element: E,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let (_, mut layout) = element.request_layout(None, None, window, cx);
        (&mut layout as &mut dyn std::any::Any)
            .downcast_mut::<Option<AnyElement>>()?
            .take()
    }

    fn of_type<'a, E: gpui_kit::Element>(
        _witness: &E,
        element: &'a mut AnyElement,
    ) -> Option<&'a mut E> {
        element.downcast_mut()
    }

    fn node(row: Button, window: &mut Window, cx: &mut App) -> gpui_kit::accesskit::Node {
        let outer = RenderOnce::render(row, window, cx).into_element();
        let mut base = laid_out(outer, window, cx).expect("the kit's Button renders a base Button");
        let witness =
            RenderOnce::render(gpui_kit::base::Button::new("row-node-witness"), window, cx)
                .into_element();
        let element = of_type(&witness, &mut base)
            .expect("a base Button renders the element that writes its node");
        let mut node =
            gpui_kit::accesskit::Node::new(element.a11y_role().expect("the row has a role"));
        element.write_a11y_info(&mut node);
        node
    }

    struct Probe {
        rows: Vec<Button>,
        nodes: Nodes,
    }

    impl Render for Probe {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let rows = std::mem::take(&mut self.rows);
            let nodes = self.nodes.clone();
            canvas(
                move |_, window, cx| {
                    let rendered = rows.into_iter().map(|row| node(row, window, cx));
                    nodes.borrow_mut().extend(rendered);
                },
                |_, _, _, _| {},
            )
            .size_full()
        }
    }

    let nodes = Nodes::default();
    let (_, probe) = cx.add_window_view({
        let nodes = nodes.clone();
        move |_, _| Probe { rows, nodes }
    });
    probe.update(|window, cx| window.draw(cx).clear(cx));
    nodes.take()
}

pub mod phrase_tests {
    use super::*;

    pub struct Probe {
        pub width: Pixels,
        pub build: Box<dyn Fn() -> AnyElement>,
    }

    impl Render for Probe {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .debug_selector(|| "phrase-probe".into())
                .w(self.width)
                .child(
                    div()
                        .debug_selector(|| "phrase-probe-lines".into())
                        .child((self.build)()),
                )
        }
    }

    #[derive(Debug)]
    pub struct Line {
        pub top: Pixels,
        pub left: Pixels,
        pub right: Pixels,
        pub height: Pixels,
        pub text: String,
    }

    pub fn drawn_lines(cx: &mut VisualTestContext, prefix: &str, text: &str) -> Vec<Line> {
        let mut pieces: Vec<Line> = Vec::new();
        for (index, phrase) in phrase_runs(text).into_iter().enumerate() {
            cx.debug_bounds(format!("{prefix}-{index}").leak())
                .unwrap_or_else(|| panic!("{prefix}-{index} is drawn"));
            for (place, run) in phrase.runs.iter().enumerate() {
                let bounds = cx
                    .debug_bounds(format!("{prefix}-{index}-{place}").leak())
                    .unwrap_or_else(|| panic!("{prefix}-{index}-{place} is drawn"));
                pieces.push(Line {
                    top: bounds.top(),
                    left: bounds.left(),
                    right: bounds.right(),
                    height: bounds.size.height,
                    text: run.to_string(),
                });
            }
        }
        pieces.sort_by(|a, b| a.top.cmp(&b.top).then(a.left.cmp(&b.left)));
        let mut lines: Vec<Line> = Vec::new();
        for piece in pieces {
            let words = piece.text.trim().to_owned();
            match lines.last_mut() {
                Some(line) if (line.top - piece.top).abs() < px(0.5) => {
                    line.right = line.right.max(piece.right);
                    line.text = format!("{} {words}", line.text);
                }
                _ => lines.push(Line {
                    text: words,
                    ..piece
                }),
            }
        }
        lines
    }

    pub fn sweep(
        cx: &mut TestAppContext,
        (label, prefix): (&'static str, &'static str),
        text: &str,
        keys: &[String],
        least: impl Fn(&mut Window) -> Pixels,
        build: impl Fn() -> AnyElement + 'static,
    ) {
        init_app(cx);
        let (probe, cx) = cx.add_window_view(move |_, _| Probe {
            width: px(461.),
            build: Box::new(build),
        });
        cx.simulate_resize(size(px(500.), px(400.)));
        let mut failures = Vec::new();
        let mut swept = 0;
        for interface in [13, 18] {
            cx.update(|window, cx| appearance::apply_text_sizes(interface, 12, window, cx));
            frame(cx);
            let least = cx.update(|window, _| least(window)).ceil();
            let mut width = px(461.);
            while width >= least {
                probe.update(cx, |probe, cx| {
                    probe.width = width;
                    cx.notify();
                });
                frame(cx);
                swept += 1;
                let at = format!("{interface} pt, {width:?}");
                let label_text =
                    written::get(label).and_then(|entry| entry.node.value().map(str::to_owned));
                if label_text.as_deref() != Some(text) {
                    failures.push(format!("{at}: the label reads {label_text:?}"));
                }
                let lines = drawn_lines(cx, prefix, text);
                let shown = cx.debug_bounds("phrase-probe").expect("the probe's box");
                let read: Vec<&str> = lines.iter().map(|line| line.text.as_str()).collect();
                if read.join(" ") != text {
                    failures.push(format!("{at}: the lines {read:?} do not read as {text:?}"));
                }
                if let (Some(first), Some(last)) = (lines.first(), lines.last()) {
                    let measured = cx
                        .debug_bounds("phrase-probe-lines")
                        .expect("the probe's lines")
                        .size
                        .height;
                    let drawn = last.top + last.height - first.top;
                    if (measured - drawn).abs() > px(0.25) {
                        failures.push(format!(
                            "{at}: the box is {measured:?} tall, its lines {drawn:?}: {read:?}"
                        ));
                    }
                }
                for line in &lines {
                    if line.text.starts_with(['·', '/']) {
                        failures.push(format!("{at}: a line starts with \"·\" or \"/\": {read:?}"));
                    }
                    if line.left < shown.left() - px(0.5) || line.right > shown.right() + px(0.5) {
                        failures.push(format!("{at}: {line:?} is cut by the box {shown:?}"));
                    }
                }
                for key in keys {
                    let whole: usize = read
                        .iter()
                        .map(|line| line.matches(key.as_str()).count())
                        .sum();
                    if whole != text.matches(key.as_str()).count() {
                        failures.push(format!("{at}: {key:?} is split across lines: {read:?}"));
                    }
                }
                width -= px(1.);
            }
        }
        cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
        assert!(swept > 200, "the sweep laid out only {swept} widths");
        assert!(
            failures.is_empty(),
            "{} of {swept} layouts fail:\n{}",
            failures.len(),
            failures.join("\n")
        );
    }

    pub fn widest(runs: &[SharedString], size: Pixels, window: &Window) -> Pixels {
        runs.iter()
            .map(|run| shaped_width(run, size, FontWeight::NORMAL, window))
            .fold(px(0.), Pixels::max)
    }
}
