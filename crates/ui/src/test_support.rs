//! Shared `VisualTestContext` helpers for `crates/ui` and downstream view tests.

pub use crate::focus_ring::{
    PaintedOutline, assert_input_ringed, painted_outlines, painted_outlines_where, painted_over,
};
use gpui_kit::{Pixels, Size, VisualTestContext};
use std::marker::PhantomData;

/// Resizes the test window to `viewport`, then applies `scale` and asserts the
/// active scale factor matches.
///
/// GPUI's `VisualTestContext::simulate_resize` resets the test display scale
/// back to `2.0`; applying `set_scale_factor` beforehand silently tests `2.0`
/// on every iteration instead of the intended scale.
#[track_caller]
pub fn resize_at_scale(cx: &mut VisualTestContext, viewport: Size<Pixels>, scale: f32) {
    assert!(
        scale.is_finite() && scale > 0.0,
        "window scale factor must be finite and positive, got {scale}"
    );
    cx.simulate_resize(viewport);
    cx.update(|window, _| {
        window.set_scale_factor(scale);
        assert_eq!(
            window.scale_factor(),
            scale,
            "window scale factor must remain {scale} after resize"
        );
    });
}

/// RAII guard that snapshots the thread-local interface text size, code text
/// size, and desktop text scale and restores all three unconditionally on drop
/// (including across panics), so a multi-size or scaled GPUI test cannot leak
/// `18 pt` or a fractional desktop text scale across `ITERATIONS` seeds or
/// subsequent tests sharing the thread.
///
/// If the same live `Window` keeps drawing after this guard drops, callers must
/// still sync window rem/theme state via `appearance::apply_text_sizes`.
#[must_use = "bind the guard (`let _guard = TextSizeGuard::capture();`) so text sizes are restored when the scope exits"]
pub struct TextSizeGuard {
    interface: u8,
    code: u8,
    desktop_scale: f32,
    _not_send: PhantomData<*const ()>,
}

impl TextSizeGuard {
    pub fn capture() -> Self {
        Self {
            interface: gitturtle_theme::interface_text_size(),
            code: gitturtle_theme::code_text_size(),
            desktop_scale: gitturtle_theme::desktop_text_scale(),
            _not_send: PhantomData,
        }
    }
}

impl Drop for TextSizeGuard {
    fn drop(&mut self) {
        gitturtle_theme::store_text_sizes(self.interface, self.code);
        gitturtle_theme::store_desktop_text_scale(self.desktop_scale);
    }
}

pub fn draw(cx: &mut VisualTestContext) {
    crate::scroll_cue::settling::reset();
    for _ in 0..3 {
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.draw(cx).clear(cx);
        });
        cx.executor().run_until_parked();
    }
}

/// The edge colors of the quads the last frame painted exactly at
/// `selector`'s bounds with a border on all four sides, each color once:
/// GPUI paints a border once per side.
pub fn painted_edges(cx: &mut VisualTestContext, selector: &'static str) -> Vec<gpui_kit::Hsla> {
    let bounds = cx.debug_bounds(selector).expect(selector);
    cx.update(|window, _| {
        let scale = window.scale_factor();
        let near = |device: gpui_kit::ScaledPixels, logical: Pixels| {
            (device.as_f32() - logical.as_f32() * scale).abs() < 0.5
        };
        let mut edges = Vec::new();
        for quad in window.painted_quads() {
            let widths = quad.border_widths;
            if [widths.top, widths.right, widths.bottom, widths.left]
                .into_iter()
                .all(|width| width.as_f32() > 0.)
                && near(quad.bounds.left(), bounds.left())
                && near(quad.bounds.top(), bounds.top())
                && near(quad.bounds.right(), bounds.right())
                && near(quad.bounds.bottom(), bounds.bottom())
                && !edges.contains(&quad.border_color)
            {
                edges.push(quad.border_color);
            }
        }
        edges
    })
}

pub mod sweep {
    //! Generic focus-visibility sweep helpers (`walk_keyed`, `ring`,
    //! `accent_outlines`, `backdrop_order`, `assert_whole`, `interface_size`,
    //! `close_dialogs`) shared across UI crates.

    use crate::appearance::{self, PaletteExt as _, ThemeChoice, palette};
    use crate::focus_ring::{PaintedOutline, painted_outlines_where};
    use gpui_kit::{
        Background, Bounds, FocusHandle, Hsla, Modifiers, Pixels, VisualTestContext,
        component::WindowExt as _, point, px, rgb, size,
    };

    /// The interface sizes the sweep walks, in points: the default and the
    /// largest.
    pub const SIZES: [u8; 2] = [13, 18];

    /// More stops than any surface has: a walk that has not come round by then
    /// never will.
    pub const MAX_STOPS: usize = 300;

    /// Draws the window `frames` times, running what each frame started, so a
    /// scroll that a focus change requests lands before the frame is read.
    pub fn draw(cx: &mut VisualTestContext, frames: usize) {
        for _ in 0..frames {
            cx.update(|window, cx| {
                window.simulate_next_frame(cx);
                window.draw(cx).clear(cx);
            });
            cx.executor().run_until_parked();
        }
    }

    /// The last frame's outlines in the accent, at any opacity.
    pub fn accent_outlines(cx: &mut VisualTestContext) -> Vec<PaintedOutline> {
        let accent: Hsla = cx.read(|cx| rgb(palette(cx).accent).into());
        painted_outlines_where(cx, move |color| {
            color.a > 0.
                && Hsla {
                    a: accent.a,
                    ..color
                } == accent
        })
    }

    /// The scene order of the open dialog's backdrop, the fill in the kit's
    /// overlay colour over the whole window, in the last frame: whatever the
    /// page beneath the dialog paints lies below it, and what the dialog paints
    /// above. None with no dialog open, or one that dims nothing.
    pub fn backdrop_order(cx: &mut VisualTestContext) -> Option<u32> {
        use gpui_kit::component::Theme;
        let overlay = cx.read(|cx| Background::from(Theme::global(cx).colors.overlay));
        cx.update(|window, cx| {
            if !window.has_active_dialog(cx) || overlay.is_transparent() {
                return None;
            }
            let scale = window.scale_factor();
            let viewport = window.viewport_size();
            let covers = |bounds: Bounds<gpui_kit::ScaledPixels>| {
                bounds.size.width.as_f32() >= viewport.width.as_f32() * scale - 1.
                    && bounds.size.height.as_f32() >= viewport.height.as_f32() * scale - 1.
            };
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| quad.background == overlay && covers(quad.bounds))
                .map(|quad| quad.order)
                .max()
        })
    }

    /// What holding focus on `focus` adds to the frame: the accent outlines that
    /// show with it focused, that a blurred window does not draw, and that show
    /// again once focus is back on `focus`, where it stays.
    pub fn ring(
        cx: &mut VisualTestContext,
        focus: &FocusHandle,
        between: &mut dyn FnMut(&mut VisualTestContext, bool),
    ) -> Vec<PaintedOutline> {
        let focused = accent_outlines(cx);
        let beneath = backdrop_order(cx);
        between(cx, false);
        cx.update(|window, cx| window.blur(cx));
        draw(cx, 1);
        let blurred = accent_outlines(cx);
        between(cx, true);
        cx.update(|window, cx| window.focus(focus, cx));
        draw(cx, 1);
        let refocused = accent_outlines(cx);
        let same = |outline: &PaintedOutline, other: &PaintedOutline| {
            other.bounds == outline.bounds && other.color == outline.color
        };
        focused
            .into_iter()
            .filter(|outline| {
                outline.drawn
                    && beneath.is_none_or(|backdrop| outline.order > backdrop)
                    && !blurred.iter().any(|other| same(outline, other))
                    && refocused.iter().any(|other| same(outline, other))
            })
            .collect()
    }

    /// What a failure calls `key`: Tab, or Shift+Tab for "shift-tab".
    pub fn key_name(key: &str) -> &'static str {
        if key == "tab" { "Tab" } else { "Shift+Tab" }
    }

    /// Where a walk's failure at a stop begins: `surface` at `interface` pt and
    /// the walk's `stop`th stop, counted from 0, by `key`, "tab" or
    /// "shift-tab".
    pub fn place(surface: &str, interface: u8, stop: usize, key: &str) -> String {
        format!(
            "{surface} at {interface} pt, stop {stop} by {}",
            key_name(key)
        )
    }

    /// The key contexts around focus in the last frame, innermost first, which
    /// name a stop well enough to find.
    pub fn focus_contexts(cx: &mut VisualTestContext) -> String {
        cx.update(|window, _| {
            let stack = window.context_stack();
            let names: Vec<_> = stack
                .iter()
                .rev()
                .take(3)
                .map(|context| format!("{context:?}"))
                .collect();
            names.join(" < ")
        })
    }

    /// Walks the surface rooted at `root` with `key`, `"tab"` or `"shift-tab"`,
    /// calling `between` between the frames each stop's ring is read from and
    /// `each` at every stop that holds focus once its ring is read.
    #[expect(clippy::too_many_arguments)]
    pub fn walk_keyed(
        root: &FocusHandle,
        cx: &mut VisualTestContext,
        key: &str,
        surface: &str,
        interface: u8,
        failures: &mut Vec<String>,
        between: &mut dyn FnMut(&mut VisualTestContext, bool),
        each: &mut dyn FnMut(&mut VisualTestContext, &str, &[PaintedOutline]),
    ) -> Vec<Bounds<Pixels>> {
        let name = key_name(key);
        let start = cx.update(|window, cx| window.focused(cx));
        let began = focus_contexts(cx);
        let mut order: Vec<FocusHandle> = Vec::new();
        let mut rings = Vec::new();
        for stop in 0..MAX_STOPS {
            cx.simulate_keystrokes(key);
            draw(cx, 2);
            cx.simulate_mouse_move(point(px(2.), px(2.)), None, Modifiers::none());
            draw(cx, 1);
            let contexts = focus_contexts(cx);
            let at = format!("{} ({contexts})", place(surface, interface, stop, key));
            let Some(focused) = cx.update(|window, cx| window.focused(cx)) else {
                failures.push(format!("{at}: {name} left nothing focused"));
                return rings;
            };
            if let Some(seen) = order.iter().position(|other| *other == focused) {
                if seen + 1 == order.len() {
                    failures.push(if seen == 0 {
                        format!("{at}: {name} meets no stop but this one")
                    } else {
                        format!("{at}: {name} keeps focus where it was")
                    });
                } else if seen > 0 {
                    failures.push(format!(
                        "{at}: {name} returns to stop {seen}, not to the walk's first"
                    ));
                } else if start
                    .as_ref()
                    .is_some_and(|start| start.tab_stop && start != root && !order.contains(start))
                {
                    failures.push(format!(
                        "{at}: {name} comes round without the stop the walk began on ({began})"
                    ));
                }
                return rings;
            }
            if focused == *root {
                failures.push(format!(
                    "{at}: the window's root holds focus and shows none"
                ));
            } else if contexts.is_empty() {
                failures.push(format!(
                    "{at}: focus is on an element the frame does not draw"
                ));
            } else {
                let ring = ring(cx, &focused, between);
                each(cx, &at, &ring);
                rings.extend(ring.iter().map(|outline| outline.bounds));
                if ring.is_empty() {
                    failures.push(format!("{at}: the focused element paints no ring"));
                }
                for outline in ring.iter().filter(|outline| !outline.whole) {
                    let cut: Vec<_> = ["top", "right", "bottom", "left"]
                        .into_iter()
                        .zip(outline.sides)
                        .filter_map(|(side, whole)| (!whole).then_some(side))
                        .collect();
                    failures.push(format!(
                        "{at}: a clip cuts the {} of its ring at {:?}, {:?} wide",
                        cut.join(", "),
                        outline.bounds,
                        outline.width,
                    ));
                }
            }
            order.push(focused);
        }
        failures.push(format!(
            "{surface} at {interface} pt: {name} did not come round in {MAX_STOPS} stops"
        ));
        rings
    }

    /// Walks the shown surface rooted at `root` with Tab.
    pub fn walk_root(
        root: &FocusHandle,
        cx: &mut VisualTestContext,
        surface: &str,
        interface: u8,
        failures: &mut Vec<String>,
    ) -> Vec<Bounds<Pixels>> {
        walk_keyed(
            root,
            cx,
            "tab",
            surface,
            interface,
            failures,
            &mut |_, _| {},
            &mut |_, _, _| {},
        )
    }

    /// Walks the shown surface rooted at `root` with Shift+Tab.
    pub fn walk_root_back(
        root: &FocusHandle,
        cx: &mut VisualTestContext,
        surface: &str,
        interface: u8,
        failures: &mut Vec<String>,
    ) -> Vec<Bounds<Pixels>> {
        walk_keyed(
            root,
            cx,
            "shift-tab",
            surface,
            interface,
            failures,
            &mut |_, _| {},
            &mut |_, _, _| {},
        )
    }

    /// Walks the shown surface rooted at `root` with `key`, invoking `each` at every stop.
    pub fn walk_root_each(
        root: &FocusHandle,
        cx: &mut VisualTestContext,
        key: &str,
        surface: &str,
        interface: u8,
        failures: &mut Vec<String>,
        each: &mut dyn FnMut(&mut VisualTestContext, &str, &[PaintedOutline]),
    ) -> Vec<Bounds<Pixels>> {
        walk_keyed(
            root,
            cx,
            key,
            surface,
            interface,
            failures,
            &mut |_, _| {},
            each,
        )
    }

    /// Whether one of `rings` lies on `pane`'s own edge, as a pane's 1 px
    /// keyboard ring does.
    pub fn rings_edge(rings: &[Bounds<Pixels>], pane: Bounds<Pixels>) -> bool {
        rings.iter().any(|ring| {
            [
                (ring.left(), pane.left()),
                (ring.top(), pane.top()),
                (ring.right(), pane.right()),
                (ring.bottom(), pane.bottom()),
            ]
            .into_iter()
            .all(|(drawn, edge)| (drawn - edge).abs() <= px(0.5))
        })
    }

    /// Fails with every stop that failed.
    pub fn assert_whole(failures: Vec<String>) {
        assert_whole_except::<&str>(failures, &[]);
    }

    /// Fails with every stop that failed, except the known failures.
    pub fn assert_whole_except<S: AsRef<str>>(failures: Vec<String>, known: &[(S, &str)]) {
        let matches = |failure: &String, (at, finding): &(S, &str)| {
            failure.starts_with(at.as_ref()) && failure.contains(finding)
        };
        let unexpected: Vec<_> = failures
            .iter()
            .filter(|failure| !known.iter().any(|entry| matches(failure, entry)))
            .cloned()
            .collect();
        let fixed: Vec<_> = known
            .iter()
            .filter(|entry| !failures.iter().any(|failure| matches(failure, entry)))
            .map(|(at, finding)| format!("{}: {finding}", at.as_ref()))
            .collect();
        assert!(
            unexpected.is_empty() && fixed.is_empty(),
            "stops that fail:\n{}\nknown failures that no longer happen; remove them:\n{}",
            unexpected.join("\n"),
            fixed.join("\n")
        );
    }

    /// Applies the Midnight theme, reduced motion, and a 1280 × 800 window for
    /// standalone crate sweep tests.
    pub fn prepare_window(cx: &mut VisualTestContext) {
        cx.update(|window, cx| {
            cx.set_reduce_motion(true);
            ThemeChoice::Midnight
                .palette()
                .apply(false, Some(window), cx);
        });
        cx.simulate_resize(size(px(1280.), px(800.)));
        draw(cx, 2);
    }

    /// Sets the interface size the next walk uses.
    pub fn interface_size(cx: &mut VisualTestContext, interface: u8) {
        cx.update(|window, cx| appearance::apply_text_sizes(interface, 12, window, cx));
        draw(cx, 2);
    }

    /// Closes `surface`, the open dialog, with Escape, as a person would, so it
    /// closes through its own path; a dialog that Escape leaves open fails.
    pub fn close_dialogs(
        cx: &mut VisualTestContext,
        surface: &str,
        interface: u8,
        failures: &mut Vec<String>,
    ) {
        for _ in 0..4 {
            if !cx.update(|window, cx| window.has_active_dialog(cx)) {
                return;
            }
            cx.simulate_keystrokes("escape");
            draw(cx, 2);
        }
        failures.push(format!(
            "{surface} at {interface} pt: Escape leaves it open"
        ));
        cx.update(|window, cx| window.close_all_dialogs(cx));
        draw(cx, 2);
    }
}

#[cfg(test)]
mod guard_tests {
    use super::{TextSizeGuard, resize_at_scale};
    use core::prelude::v1::test;
    use gpui_kit::{Empty, TestAppContext, px, size};

    #[gpui_kit::test]
    fn resize_at_scale_preserves_requested_scale_across_resizes(cx: &mut TestAppContext) {
        let (_, vcx) = cx.add_window_view(|_, _| Empty);
        for scale in [1.0f32, 1.25, 1.5, 1.75, 2.0] {
            for width in [320.0f32, 640.0] {
                resize_at_scale(vcx, size(px(width), px(200.)), scale);
                assert_eq!(vcx.update(|window, _| window.scale_factor()), scale);
            }
        }
        for invalid in [0.0f32, -1.5, f32::NAN, f32::INFINITY] {
            let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                resize_at_scale(vcx, size(px(320.), px(200.)), invalid);
            }));
            assert!(panicked.is_err(), "expected panic for scale {invalid}");
        }
    }

    #[test]
    fn text_size_guard_restores_global_sizes_on_drop_and_panic() {
        let orig_interface = gitturtle_theme::interface_text_size();
        let orig_code = gitturtle_theme::code_text_size();
        let orig_desktop = gitturtle_theme::desktop_text_scale();
        {
            let _guard = TextSizeGuard::capture();
            gitturtle_theme::store_text_sizes(18, 16);
            gitturtle_theme::store_desktop_text_scale(1.5);
            assert_eq!(gitturtle_theme::interface_text_size(), 18);
            assert_eq!(gitturtle_theme::code_text_size(), 16);
            assert_eq!(gitturtle_theme::desktop_text_scale(), 1.5);
        }
        assert_eq!(gitturtle_theme::interface_text_size(), orig_interface);
        assert_eq!(gitturtle_theme::code_text_size(), orig_code);
        assert_eq!(gitturtle_theme::desktop_text_scale(), orig_desktop);

        let panicked = std::panic::catch_unwind(|| {
            let _guard = TextSizeGuard::capture();
            gitturtle_theme::store_text_sizes(18, 16);
            gitturtle_theme::store_desktop_text_scale(1.75);
            panic!("simulated mid-test failure");
        });
        assert!(panicked.is_err());
        assert_eq!(gitturtle_theme::interface_text_size(), orig_interface);
        assert_eq!(gitturtle_theme::code_text_size(), orig_code);
        assert_eq!(gitturtle_theme::desktop_text_scale(), orig_desktop);
    }
}
