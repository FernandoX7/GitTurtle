use super::*;
use crate::test_support::allocations;
use ::core::prelude::v1::test;

/// The tab list scrolls, so GPUI clips everything in it to the list's own
/// bounds on both axes. The list keeps room inside that clip for the
/// installed Button focus ring: each tab's and close button's ring, `gap +
/// width` outside its edge, lies within the content mask the list paints
/// its tabs in, at scale factors 2, 1.5 and 1: at 1.5 the 3 px room once
/// laid out as 2⅔ px, as layout rounds a length to the nearest device
/// pixel, and the clip cut each ring's outer device pixel. The list's
/// margin gives the room back, so every tab sits where a list without the
/// room puts it.
#[gpui::test]
async fn repository_tab_list_keeps_room_for_every_focus_ring(cx: &mut TestAppContext) {
    use gpui_kit::component::{FocusRing, Root, Theme};
    use std::{cell::RefCell, rc::Rc};

    /// Each tab with its close button.
    const TABS: [[&str; 2]; 2] = [
        ["repository-tab-0", "repository-tab-close-0"],
        ["repository-tab-1", "repository-tab-close-1"],
    ];
    fn draw(cx: &mut VisualTestContext) {
        for _ in 0..3 {
            cx.update(|window, cx| {
                window.simulate_next_frame(cx);
                window.draw(cx).clear(cx);
            });
            cx.executor().run_until_parked();
        }
    }
    fn rendered(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
        cx.debug_bounds(selector)
            .unwrap_or_else(|| panic!("rendered {selector}"))
    }
    /// Every tab control, then the header below the strip.
    fn layout(cx: &mut VisualTestContext) -> Vec<Bounds<Pixels>> {
        TABS.into_iter()
            .flatten()
            .chain(["repository-header"])
            .map(|selector| rendered(cx, selector))
            .collect()
    }
    /// The content mask the tab list paints its tabs in, read from the
    /// fill behind the selected tab and its close button: GPUI keeps a
    /// filled quad's mask whole, and nothing between the list and that
    /// fill clips.
    fn tab_list_mask(
        cx: &mut VisualTestContext,
        [tab, close]: [&'static str; 2],
    ) -> Bounds<Pixels> {
        let surface = rendered(cx, tab).union(&rendered(cx, close));
        cx.update(|window, _| {
            let scale = window.scale_factor();
            let logical = |bounds: Bounds<ScaledPixels>| {
                let logical = |value: ScaledPixels| px(value.as_f32() / scale);
                Bounds::from_corners(
                    point(logical(bounds.left()), logical(bounds.top())),
                    point(logical(bounds.right()), logical(bounds.bottom())),
                )
            };
            let device = px(1. / scale);
            let masks = window
                .painted_quads()
                .into_iter()
                .filter(|quad| {
                    let drawn = logical(quad.bounds);
                    !quad.background.is_transparent()
                        && [
                            (drawn.left(), surface.left()),
                            (drawn.top(), surface.top()),
                            (drawn.right(), surface.right()),
                            (drawn.bottom(), surface.bottom()),
                        ]
                        .into_iter()
                        .all(|(drawn, expected)| (drawn - expected).abs() < device)
                })
                .map(|quad| logical(quad.content_mask.bounds))
                .collect::<Vec<_>>();
            match masks.as_slice() {
                [mask, rest @ ..] if rest.iter().all(|other| other == mask) => *mask,
                _ => panic!("one selected tab surface at {surface:?}, masked by {masks:?}"),
            }
        })
    }
    /// `mask` holds `ring`, within float error of the device pixels both
    /// lie on.
    fn holds(mask: Bounds<Pixels>, ring: Bounds<Pixels>) -> bool {
        let slack = px(0.01);
        mask.left() <= ring.left() + slack
            && mask.top() <= ring.top() + slack
            && mask.right() + slack >= ring.right()
            && mask.bottom() + slack >= ring.bottom()
    }

    cx.executor().allow_parking();
    let fixture = tempfile::tempdir().unwrap();
    let paths = (0..TABS.len())
        .map(|index| {
            crate::views::tests::fixture_repository(
                fixture.path().join(format!("repository-{index}")),
            )
            .path()
            .to_owned()
        })
        .collect::<Vec<_>>();
    let initial = paths[0].clone();
    let destination = isolated_session("isolated-session.json");
    crate::views::tests::init_app(cx);
    let captured: Rc<RefCell<Option<Entity<GitTurtle>>>> = Default::default();
    let observed = captured.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let app = cx.new(|cx| {
            let mut app = GitTurtle::new(
                Some(initial),
                Preferences::default(),
                Session::default(),
                activity::State::default(),
                recovery_drafts::State::default(),
                window,
                cx,
            );
            app.repository_tabs.save_path = Some(destination);
            app
        });
        *captured.borrow_mut() = Some(app.clone());
        Root::new(app, window, cx)
    });
    let app = observed.borrow_mut().take().unwrap();
    settle_tab_test(&app, cx).await;
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.apply_appearance(window, cx);
            app.open_repository_tab(paths[1].clone(), window, cx);
        })
    });
    settle_tab_test(&app, cx).await;
    let installed = cx.read(|cx| Theme::global(cx).button_focus_ring);
    assert_eq!(installed, appearance::BUTTON_FOCUS_RING);
    let footprint = installed.gap + installed.width;

    // The tab opened last is selected, then the first, at each scale.
    for scale in [2., 1.5, 1.] {
        cx.update(|window, _| window.set_scale_factor(scale));
        for selected in [1, 0] {
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.switch_repository_tab(selected, window, cx)
                })
            });
            settle_tab_test(&app, cx).await;
            draw(cx);
            let mask = tab_list_mask(cx, TABS[selected]);
            for selector in TABS.into_iter().flatten() {
                let ring = rendered(cx, selector).dilate(footprint);
                assert!(
                    holds(mask, ring),
                    "at scale {scale}, tab {selected} selected: the ring around \
                     {selector}, {ring:?}, lies outside the tab list's content mask {mask:?}"
                );
            }
        }
    }
    cx.update(|window, _| window.set_scale_factor(2.));
    draw(cx);

    // Without the room the tabs lay out exactly as they do with it, and
    // the list clips every ring: the room alone keeps them whole.
    let with_room = layout(cx);
    cx.update(|window, cx| {
        Theme::global_mut(cx).button_focus_ring = FocusRing {
            width: px(0.),
            gap: px(0.),
            ..installed
        };
        app.update(cx, |_, cx| cx.notify());
        window.refresh();
    });
    draw(cx);
    assert_eq!(layout(cx), with_room, "the margin gives the room back");
    let mask = tab_list_mask(cx, TABS[0]);
    for selector in TABS.into_iter().flatten() {
        let ring = rendered(cx, selector).dilate(footprint);
        assert!(
            !holds(mask, ring),
            "without room the list clips the ring around {selector}, {ring:?}, to {mask:?}"
        );
    }
    cx.update(|window, cx| {
        Theme::global_mut(cx).button_focus_ring = installed;
        window.refresh();
    });
    settle_tab_test(&app, cx).await;
}

/// At interface text sizes 11, 12, 13 and 18 pt, at desktop text scale
/// 1.0 and, on Linux (the only desktop that reports one), 0.5, the ring a
/// focused first tab, a focused close button and a focused last tab draw,
/// `gap + width` outside their edge, lies inside the window and inside the
/// content mask the control paints in, the intersection of every
/// ancestor's. The strip is the window's first row, so where its 36 px
/// leave less than the ring's room above and below a tab it grows by
/// exactly what it lacks. Where they already leave the room, at 12 pt and
/// above at desktop scale 1.0, its minimum height is the 36 px it always
/// had, so it lays out at that height with every tab and close button
/// centered above its rule, where they always were. At 11 and 12 pt at
/// scale factors 1.5 and 1.75 the ring stays inside out to its outer
/// device pixel. A larger installed ring grows the strip in turn.
#[gpui::test]
async fn tab_strip_keeps_every_focus_ring_inside_the_window_at_every_text_size(
    cx: &mut TestAppContext,
) {
    use crate::tags::tests::{content_mask, draw, install_ring, rendered};
    use gpui_kit::component::{FocusRing, Root, Theme};
    use std::{cell::RefCell, rc::Rc};

    /// The first tab, its close button and the last tab.
    const CONTROLS: [&str; 3] = [
        "repository-tab-0",
        "repository-tab-close-0",
        "repository-tab-1",
    ];
    /// Moves keyboard focus through the window until `selector` draws a
    /// focus ring.
    fn focus(cx: &mut VisualTestContext, selector: &'static str) {
        cx.update(|window, cx| window.blur(cx));
        for _ in 0..64 {
            cx.update(|window, cx| window.focus_next(cx));
            draw(cx);
            let element = rendered(cx, selector);
            if !appearance::painted_button(cx, element).1.is_empty() {
                return;
            }
        }
        panic!("keyboard focus never reaches {selector}");
    }
    /// `outer` holds `inner`, within float error of the device pixels
    /// both lie on.
    fn holds(outer: Bounds<Pixels>, inner: Bounds<Pixels>) -> bool {
        let slack = px(0.01);
        outer.left() <= inner.left() + slack
            && outer.top() <= inner.top() + slack
            && outer.right() + slack >= inner.right()
            && outer.bottom() + slack >= inner.bottom()
    }
    /// Focuses each control in turn and checks that its ring, out to the
    /// device pixel its outer edge is drawn on (`tab_list_ring_room`),
    /// lies inside the window and inside the content mask the control
    /// paints in.
    fn assert_rings_inside(cx: &mut VisualTestContext, at: &str) {
        let footprint = cx.update(|window, cx| tab_list_ring_room(window, cx));
        let viewport = cx.update(|window, _| {
            Bounds::new(point(Pixels::ZERO, Pixels::ZERO), window.viewport_size())
        });
        for selector in CONTROLS {
            // The ring is the focused Button's child, so it paints in the
            // mask the Button's own fill paints in.
            let mask = content_mask(cx, selector);
            focus(cx, selector);
            let ring = rendered(cx, selector).dilate(footprint);
            assert!(
                holds(viewport, ring),
                "at {at} the ring around focused {selector}, {ring:?}, leaves the window \
                 {viewport:?}"
            );
            assert!(
                holds(mask, ring),
                "at {at} the ring around focused {selector}, {ring:?}, lies outside its \
                 content mask {mask:?}"
            );
        }
        cx.update(|window, cx| window.blur(cx));
        draw(cx);
    }
    /// The strip leaves exactly the ring's room above and below the first
    /// tab, inside its rule.
    fn assert_strip_fits_ring(cx: &mut VisualTestContext, at: &str) {
        let (footprint, device) = cx.update(|window, cx| {
            (
                appearance::button_ring_room(cx),
                px(1. / window.scale_factor()),
            )
        });
        let strip = rendered(cx, "repository-tab-strip");
        let tab = rendered(cx, CONTROLS[0]);
        let above = tab.top() - strip.top();
        let below = strip.bottom() - TAB_STRIP_BORDER - tab.bottom();
        assert!(
            (above - footprint).abs() < device && (below - footprint).abs() < device,
            "at {at} the strip {strip:?} leaves {above:?} above and {below:?} below \
             {tab:?}, not the ring's {footprint:?}"
        );
    }
    fn set_text_size(
        cx: &mut VisualTestContext,
        app: &Entity<GitTurtle>,
        interface: u8,
        desktop: f32,
    ) {
        cx.update(|window, cx| {
            #[cfg(target_os = "linux")]
            appearance::set_desktop_text_scale(desktop, cx);
            #[cfg(not(target_os = "linux"))]
            assert_eq!(desktop, 1.0, "only Linux reports a desktop text scale");
            app.update(cx, |app, cx| {
                app.settings.interface_text_size = interface;
                let code = app.settings.code_text_size;
                appearance::apply_text_sizes(interface, code, window, cx);
                cx.notify();
            })
        });
    }

    cx.executor().allow_parking();
    let fixture = tempfile::tempdir().unwrap();
    let paths = (0..2)
        .map(|index| {
            crate::views::tests::fixture_repository(
                fixture.path().join(format!("repository-{index}")),
            )
            .path()
            .to_owned()
        })
        .collect::<Vec<_>>();
    let initial = paths[0].clone();
    let destination = isolated_session("isolated-session.json");
    crate::views::tests::init_app(cx);
    let captured: Rc<RefCell<Option<Entity<GitTurtle>>>> = Default::default();
    let observed = captured.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let app = cx.new(|cx| {
            let mut app = GitTurtle::new(
                Some(initial),
                Preferences::default(),
                Session::default(),
                activity::State::default(),
                recovery_drafts::State::default(),
                window,
                cx,
            );
            app.repository_tabs.save_path = Some(destination);
            app
        });
        *captured.borrow_mut() = Some(app.clone());
        Root::new(app, window, cx)
    });
    let app = observed.borrow_mut().take().unwrap();
    cx.simulate_resize(size(px(1000.), px(680.)));
    settle_tab_test(&app, cx).await;
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.apply_appearance(window, cx);
            app.open_repository_tab(paths[1].clone(), window, cx);
        })
    });
    settle_tab_test(&app, cx).await;
    let installed = cx.read(|cx| Theme::global(cx).button_focus_ring);
    assert_eq!(installed, appearance::BUTTON_FOCUS_RING);
    let ring_room = installed.gap + installed.width;

    let desktop_scales: &[f32] = if cfg!(target_os = "linux") {
        &[1.0, 0.5]
    } else {
        &[1.0]
    };
    for &desktop in desktop_scales {
        for interface in [11, 12, 13, 18] {
            let at = format!("{interface} pt at desktop scale {desktop}");
            set_text_size(cx, &app, interface, desktop);
            settle_tab_test(&app, cx).await;
            draw(cx);
            assert_rings_inside(cx, &at);

            // The test window draws at scale factor 2 only. At scale
            // factor 1, as on the native host, GPUI rounds each authored
            // length to whole pixels before layout, ties toward zero, and
            // centers a tab in what the strip leaves above its rule: the
            // room there holds the ring too, as at 11 pt at desktop scale
            // 1.0, where 36 px alone leave 5 px around a 24 px tab.
            let whole = |length: Pixels| (f32::from(length) - 0.5).ceil();
            let around = whole(tab_strip_min_height(ring_room))
                - f32::from(TAB_STRIP_BORDER)
                - whole(appearance::ui_size(28.));
            assert!(
                around >= 2. * f32::from(ring_room),
                "at {at} at scale factor 1 the strip leaves {around} px around a tab"
            );

            let device = cx.update(|window, _| px(1. / window.scale_factor()));
            if desktop == 1.0 && interface >= 12 {
                // The strip's 36 px already leave the room, so its minimum
                // height is exactly what it was and nothing in it moves:
                // it keeps that height, and every tab and close button
                // stays centered above its rule.
                assert_eq!(
                    tab_strip_min_height(ring_room),
                    appearance::ui_size(36.),
                    "at {at} the strip keeps its minimum height"
                );
                let strip = rendered(cx, "repository-tab-strip");
                assert!(
                    (strip.size.height - appearance::ui_size(36.)).abs() < device,
                    "at {at} the strip keeps its height, not {strip:?}"
                );
                for selector in CONTROLS {
                    let control = rendered(cx, selector);
                    let above = control.top() - strip.top();
                    let below = strip.bottom() - TAB_STRIP_BORDER - control.bottom();
                    assert!(
                        (control.size.height - appearance::ui_size(28.)).abs() < device
                            && (above - below).abs() <= device,
                        "at {at} {selector}, {control:?}, stays centered in {strip:?}"
                    );
                }
            } else {
                assert!(
                    tab_strip_min_height(ring_room) > appearance::ui_size(36.),
                    "at {at} the strip grows"
                );
                assert_strip_fits_ring(cx, &at);
            }
        }
    }

    // At scale factors 1.5 and 1.75 the ring's 3 px end inside a device
    // pixel, which its outer edge is drawn on: below about 0.875 of the
    // default size the strip grows for the room rounded up to that pixel
    // (`tab_list_ring_room`), where it grew for the unrounded 3 px and
    // the ring's outer pixel fell outside the window above a tab.
    for scale in [1.5, 1.75] {
        cx.update(|window, _| window.set_scale_factor(scale));
        for &desktop in desktop_scales {
            for interface in [11, 12] {
                let at = format!("{interface} pt at desktop scale {desktop}, scale {scale}");
                set_text_size(cx, &app, interface, desktop);
                settle_tab_test(&app, cx).await;
                draw(cx);
                assert_rings_inside(cx, &at);
            }
        }
    }
    cx.update(|window, _| window.set_scale_factor(2.));
    settle_tab_test(&app, cx).await;

    // The room follows the installed ring: a 5 px ring's room exceeds what
    // the strip's 36 px leave at the default size, so the strip grows.
    set_text_size(cx, &app, appearance::DEFAULT_INTERFACE_TEXT_SIZE, 1.0);
    settle_tab_test(&app, cx).await;
    install_ring(
        cx,
        &app,
        FocusRing {
            width: px(3.),
            gap: px(2.),
            opacity: 1.,
        },
    );
    let at = "13 pt with a 5 px ring";
    assert_rings_inside(cx, at);
    assert_strip_fits_ring(cx, at);
    install_ring(cx, &app, installed);
    settle_tab_test(&app, cx).await;
}

/// A tab or close button focused from the keyboard draws its ring whole:
/// one ring, its four sides on whole device pixels, as wide on every side
/// and as far from its control on every side, inside the strip above its
/// rule and inside the content mask it paints in, covered by nothing
/// painted after it and clear of the tab beside it ([`tab_gap`]); and the
/// focus moves nothing in the strip. Checked for the first tab, its close
/// button and the selected second tab at scale factors 1.25, 1.5, 1.75
/// and 2, at 11, 13 and 18 pt, in a 1480 × 800 and a 461 × 490 window,
/// with the palette applied. At 11 pt and scale factor 1.25 or 2 the
/// tabs' 0.25 rem gap once left the close button's ring reaching a device
/// pixel into the selected tab, whose fill covered it.
#[gpui::test]
async fn a_keyboard_focused_tab_draws_its_ring_whole_on_device_pixels(cx: &mut TestAppContext) {
    use crate::tags::tests::{draw, rendered};
    use gpui_kit::{ScaledPixels, component::ActiveTheme as _};

    /// What the strip lays out, which focus must not move.
    const LAYOUT: [&str; 9] = [
        "repository-tab-strip",
        "repository-tabs",
        "repository-tab-frame-0",
        "repository-tab-frame-1",
        "repository-tab-0",
        "repository-tab-1",
        "repository-tab-close-0",
        "repository-tab-close-1",
        "repository-header",
    ];
    fn layout(cx: &mut VisualTestContext) -> Vec<Bounds<Pixels>> {
        LAYOUT
            .into_iter()
            .map(|selector| rendered(cx, selector))
            .collect()
    }
    /// Focuses the window's first control, then presses Tab until
    /// `selector` draws a ring: with nothing focused a key reaches no
    /// control's context, so Tab alone would focus nothing.
    fn tab_onto(cx: &mut VisualTestContext, selector: &'static str) {
        cx.update(|window, cx| {
            window.blur(cx);
            window.focus_next(cx);
        });
        draw(cx);
        for _ in 0..64 {
            let element = rendered(cx, selector);
            if !appearance::painted_button(cx, element).1.is_empty() {
                return;
            }
            cx.simulate_keystrokes("tab");
            draw(cx);
        }
        panic!("Tab never reaches {selector}");
    }
    /// A ring the last frame painted, in device pixels.
    #[derive(Debug)]
    struct Ring {
        bounds: Bounds<f32>,
        /// Left, top, right and bottom.
        widths: [f32; 4],
        /// The union of the masks its sides are painted in: GPUI paints a
        /// border-only quad once per side.
        mask: Bounds<f32>,
        /// Every filled quad painted after it that reaches into its band.
        covered_by: Vec<Bounds<f32>>,
    }
    fn rings(cx: &mut VisualTestContext) -> Vec<Ring> {
        cx.update(|window, cx| {
            let installed = cx.theme().button_focus_ring;
            let color = cx.theme().ring.alpha(installed.opacity);
            let device = |b: Bounds<ScaledPixels>| {
                Bounds::from_corners(
                    point(b.left().as_f32(), b.top().as_f32()),
                    point(b.right().as_f32(), b.bottom().as_f32()),
                )
            };
            let quads = window.painted_quads();
            let mut rings: Vec<(usize, Ring)> = Vec::new();
            for (index, quad) in quads.iter().enumerate() {
                let w = quad.border_widths;
                let widths = [w.left, w.top, w.right, w.bottom].map(|w| w.as_f32());
                if !quad.background.is_transparent()
                    || quad.border_color != color
                    || widths.iter().all(|w| *w == 0.)
                {
                    continue;
                }
                let (bounds, mask) = (device(quad.bounds), device(quad.content_mask.bounds));
                match rings.iter_mut().find(|(_, ring)| ring.bounds == bounds) {
                    Some((_, ring)) => ring.mask = ring.mask.union(&mask),
                    None => rings.push((
                        index,
                        Ring {
                            bounds,
                            widths,
                            mask,
                            covered_by: Vec::new(),
                        },
                    )),
                }
            }
            for (first, ring) in &mut rings {
                let (outer, [left, top, right, bottom]) = (ring.bounds, ring.widths);
                let inner = Bounds::from_corners(
                    point(outer.left() + left, outer.top() + top),
                    point(outer.right() - right, outer.bottom() - bottom),
                );
                for quad in &quads[*first..] {
                    let drawn = device(quad.bounds);
                    let reaches = drawn.left() < outer.right()
                        && drawn.right() > outer.left()
                        && drawn.top() < outer.bottom()
                        && drawn.bottom() > outer.top();
                    let inside = drawn.left() >= inner.left()
                        && drawn.right() <= inner.right()
                        && drawn.top() >= inner.top()
                        && drawn.bottom() <= inner.bottom();
                    if !quad.background.is_transparent() && reaches && !inside {
                        ring.covered_by.push(drawn);
                    }
                }
            }
            rings.into_iter().map(|(_, ring)| ring).collect()
        })
    }

    let (_fixture, app, cx, paths) = strip_window(cx).await;
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_repository_tab(paths[1].clone(), window, cx)
        })
    });
    settle_tab_test(&app, cx).await;

    let mut failures = Vec::new();
    for (width, height) in [(1480., 800.), (461., 490.)] {
        for scale in [1.25, 1.5, 1.75, 2.] {
            for interface in [11, 13, 18] {
                // A resize puts the test window back at scale 2.
                resize_strip(cx, &app, (interface, width, height)).await;
                cx.update(|window, cx| {
                    window.set_scale_factor(scale);
                    window.blur(cx);
                });
                settle_tab_test(&app, cx).await;
                draw(cx);
                assert_eq!(cx.update(|window, _| window.scale_factor()), scale);
                let resting = layout(cx);
                let strip = rendered(cx, "repository-tab-strip");
                // The second tab is selected: the first close button's
                // ring meets its frame's fill on the right, the second
                // tab's meets the first tab's frame on the left.
                for (control, beside) in [
                    ("repository-tab-0", None),
                    (
                        "repository-tab-close-0",
                        Some(("repository-tab-frame-1", true)),
                    ),
                    ("repository-tab-1", Some(("repository-tab-frame-0", false))),
                ] {
                    let at =
                        format!("{control} at scale {scale}, {interface} pt, {width} x {height}");
                    tab_onto(cx, control);
                    if layout(cx) != resting {
                        failures.push(format!(
                            "{at}: focus moved the strip from {resting:?} to {:?}",
                            layout(cx)
                        ));
                    }
                    let to_device = |b: Bounds<Pixels>| {
                        Bounds::from_corners(
                            point(f32::from(b.left()) * scale, f32::from(b.top()) * scale),
                            point(f32::from(b.right()) * scale, f32::from(b.bottom()) * scale),
                        )
                    };
                    let element = to_device(rendered(cx, control));
                    // The ring around the control; others in the ring's
                    // colour (a list's accent rule) lie elsewhere.
                    let rings = rings(cx)
                        .into_iter()
                        .filter(|ring| ring.bounds.contains(&element.center()))
                        .collect::<Vec<_>>();
                    let [ring] = rings.as_slice() else {
                        failures.push(format!("{at}: one ring, not {rings:?}"));
                        continue;
                    };
                    let (bounds, widths) = (ring.bounds, ring.widths);
                    let strip = to_device(strip);
                    let edges = [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()];
                    let whole = |v: f32| (v - v.round()).abs() < 0.01;
                    let gaps = [
                        element.left() - bounds.left() - widths[0],
                        element.top() - bounds.top() - widths[1],
                        bounds.right() - widths[2] - element.right(),
                        bounds.bottom() - widths[3] - element.bottom(),
                    ];
                    let slack = 0.01;
                    let report = format!(
                        "{ring:?} with gaps {gaps:?} around {element:?} in strip {strip:?}"
                    );
                    if !edges.into_iter().chain(widths).all(whole) {
                        failures.push(format!("{at}: off the device pixel: {report}"));
                    }
                    if widths.iter().any(|w| (w - widths[0]).abs() > slack)
                        || gaps.iter().any(|g| (g - gaps[0]).abs() > slack)
                        || gaps[0] < 1. - slack
                    {
                        failures.push(format!("{at}: uneven ring: {report}"));
                    }
                    // The strip's 1 px rule, as layout rounds a stroke.
                    let rule = (scale - 0.5_f32).ceil().max(1.);
                    if bounds.top() < strip.top() - slack
                        || bounds.bottom() > strip.bottom() - rule + slack
                    {
                        failures.push(format!("{at}: outside the strip: {report}"));
                    }
                    let mask = ring.mask;
                    if mask.left() > bounds.left() + slack
                        || mask.top() > bounds.top() + slack
                        || mask.right() + slack < bounds.right()
                        || mask.bottom() + slack < bounds.bottom()
                    {
                        failures.push(format!("{at}: clipped: {report}"));
                    }
                    if !ring.covered_by.is_empty() {
                        failures.push(format!("{at}: painted over: {report}"));
                    }
                    if let Some((neighbour, right)) = beside {
                        let neighbour = to_device(rendered(cx, neighbour));
                        let reaches = if right {
                            bounds.right() > neighbour.left() + slack
                        } else {
                            bounds.left() < neighbour.right() - slack
                        };
                        if reaches {
                            failures.push(format!(
                                "{at}: into the tab beside it, {neighbour:?}: {report}"
                            ));
                        }
                    }
                }
                cx.update(|window, cx| window.blur(cx));
                draw(cx);
            }
        }
    }
    cx.update(|window, _| window.set_scale_factor(2.));
    reset_strip_text(cx, &app);
    settle_tab_test(&app, cx).await;
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// One case of the strip's ring walk: the window's width and height, its
/// scale factor and the interface text size.
#[cfg(target_os = "linux")]
type StripRingCase = ((f32, f32), f32, u8);

/// The windows, scale factors and text sizes the strip's rings are walked
/// at ([`the_strip_keeps_a_rings_room_beside_its_tabs_at`]), in the order
/// one test walked them: a 1480 × 800 window, then a 461 × 490 one, each
/// at scale factors 1.25, 1.5, 1.75 and 2, and each of those at 11, 13
/// and 18 pt, twelve cases a window. Each part of the walk runs its own
/// slice of this list, below.
#[cfg(target_os = "linux")]
fn strip_ring_cases() -> Vec<StripRingCase> {
    [(1480., 800.), (461., 490.)]
        .into_iter()
        .flat_map(|window| {
            [1.25, 1.5, 1.75, 2.].into_iter().flat_map(move |scale| {
                [11, 13, 18]
                    .into_iter()
                    .map(move |interface| (window, scale, interface))
            })
        })
        .collect()
}

/// The slice of [`strip_ring_cases`] each part of the walk runs, in the
/// list's order: one window's twelve cases, so a part changes the scale
/// factor and the text size in place, in the order the one test did, in
/// a window it lays out at one size.
/// `the_parts_of_the_strip_ring_walk_run_each_case_once` holds them to
/// the list.
#[cfg(target_os = "linux")]
const STRIP_RINGS_IN_THE_WIDE_WINDOW: std::ops::Range<usize> = 0..12;

#[cfg(target_os = "linux")]
const STRIP_RINGS_IN_THE_NARROW_WINDOW: std::ops::Range<usize> = 12..24;

/// The strip keeps a ring's room beside its tab list and between its
/// controls ([`tab_gap`]): Main Menu focused from the keyboard beside a
/// selected first tab draws its ring clear of that tab's frame and
/// covered by nothing painted after it, the first tab's ring stays clear
/// of Menu, and New tab's and Workspaces' rings stay clear of each other,
/// as do the window controls' in a client-decorated window, at 11, 13
/// and 18 pt at scale factors 1.25, 1.5, 1.75 and 2 in a
/// 1480 × 800 and a 461 × 490 window. At 11 pt and scale factor 1.25 or
/// 2 the strip's 0.25 rem gap left Menu's ring a device pixel into the
/// first tab, whose selected fill, painted after it, covered that pixel,
/// and the first tab's ring a device pixel over Menu; the window
/// controls' `gap_1` let each control's ring reach a device pixel into
/// the one beside it.
///
/// Walked at `cases`, cases of [`strip_ring_cases`] in the order given,
/// in a window of its own on two fresh repositories, and every test of
/// it ends as the one test did, its window back at scale factor 2 and
/// the default text size: one test took 58.2 s on a hosted runner,
/// against the 120 s at which nextest ends a test.
#[cfg(target_os = "linux")]
async fn the_strip_keeps_a_rings_room_beside_its_tabs_at(
    cases: &[StripRingCase],
    cx: &mut TestAppContext,
) {
    use crate::tags::tests::{draw, rendered};
    use gpui_kit::{ScaledPixels, component::ActiveTheme as _};

    /// Focuses the window's first control, then presses Tab until
    /// `selector` draws a ring.
    fn tab_onto(cx: &mut VisualTestContext, selector: &'static str) {
        cx.update(|window, cx| {
            window.blur(cx);
            window.focus_next(cx);
        });
        draw(cx);
        for _ in 0..64 {
            let element = rendered(cx, selector);
            if !appearance::painted_button(cx, element).1.is_empty() {
                return;
            }
            cx.simulate_keystrokes("tab");
            draw(cx);
        }
        panic!("Tab never reaches {selector}");
    }
    /// Each ring the last frame painted around the centre of `element`,
    /// in device pixels, with every filled quad painted after it that
    /// reaches into its band.
    type Ring = (Bounds<f32>, Vec<Bounds<f32>>);
    fn rings_around(cx: &mut VisualTestContext, element: Bounds<f32>) -> Vec<Ring> {
        cx.update(|window, cx| {
            let installed = cx.theme().button_focus_ring;
            let color = cx.theme().ring.alpha(installed.opacity);
            let device = |b: Bounds<ScaledPixels>| {
                Bounds::from_corners(
                    point(b.left().as_f32(), b.top().as_f32()),
                    point(b.right().as_f32(), b.bottom().as_f32()),
                )
            };
            let quads = window.painted_quads();
            let mut rings: Vec<Ring> = Vec::new();
            for (index, quad) in quads.iter().enumerate() {
                let w = quad.border_widths;
                let [left, top, right, bottom] =
                    [w.left, w.top, w.right, w.bottom].map(|w| w.as_f32());
                let outer = device(quad.bounds);
                if !quad.background.is_transparent()
                    || quad.border_color != color
                    || [left, top, right, bottom].iter().all(|w| *w == 0.)
                    || !outer.contains(&element.center())
                    || rings.iter().any(|(ring, _)| *ring == outer)
                {
                    continue;
                }
                let inner = Bounds::from_corners(
                    point(outer.left() + left, outer.top() + top),
                    point(outer.right() - right, outer.bottom() - bottom),
                );
                let covered = quads[index..]
                    .iter()
                    .filter(|quad| !quad.background.is_transparent())
                    .map(|quad| device(quad.bounds))
                    .filter(|drawn| {
                        let reaches = drawn.left() < outer.right()
                            && drawn.right() > outer.left()
                            && drawn.top() < outer.bottom()
                            && drawn.bottom() > outer.top();
                        let inside = drawn.left() >= inner.left()
                            && drawn.right() <= inner.right()
                            && drawn.top() >= inner.top()
                            && drawn.bottom() <= inner.bottom();
                        reaches && !inside
                    })
                    .collect();
                rings.push((outer, covered));
            }
            rings
        })
    }

    let _decorated = Decorated::on();

    let (_fixture, app, cx, paths) = strip_window(cx).await;
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_repository_tab(paths[1].clone(), window, cx)
        })
    });
    settle_tab_test(&app, cx).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(0, window, cx)));
    settle_tab_test(&app, cx).await;

    let mut failures = Vec::new();
    for ((width, height), scale, interface) in cases.iter().copied() {
        // A resize puts the test window back at scale 2.
        resize_strip(cx, &app, (interface, width, height)).await;
        cx.update(|window, cx| {
            window.set_scale_factor(scale);
            window.blur(cx);
        });
        settle_tab_test(&app, cx).await;
        draw(cx);
        assert_eq!(cx.update(|window, _| window.scale_factor()), scale);
        assert_eq!(
            cx.update(|_, cx| app.read(cx).repository_tabs.active),
            Some(0),
            "the first tab is selected"
        );
        // Each control and the one beside it, on its right or
        // its left: the first tab's frame is selected, so its
        // fill is painted after Menu's ring.
        for (control, beside, right) in [
            ("main-menu", "repository-tab-frame-0", true),
            ("repository-tab-0", "main-menu", false),
            ("new-repository-tab", "repository-workspaces", true),
            ("repository-workspaces", "new-repository-tab", false),
            ("minimize-window", "maximize-window", true),
            ("maximize-window", "minimize-window", false),
            ("maximize-window", "close-window", true),
            ("close-window", "maximize-window", false),
        ] {
            let at = format!("{control} at scale {scale}, {interface} pt, {width} x {height}");
            tab_onto(cx, control);
            let to_device = |b: Bounds<Pixels>| {
                Bounds::from_corners(
                    point(f32::from(b.left()) * scale, f32::from(b.top()) * scale),
                    point(f32::from(b.right()) * scale, f32::from(b.bottom()) * scale),
                )
            };
            let element = to_device(rendered(cx, control));
            let rings = rings_around(cx, element);
            let [(ring, covered)] = rings.as_slice() else {
                failures.push(format!("{at}: one ring, not {rings:?}"));
                continue;
            };
            let neighbour = to_device(rendered(cx, beside));
            let slack = 0.01;
            let reaches = if right {
                ring.right() > neighbour.left() + slack
            } else {
                ring.left() < neighbour.right() - slack
            };
            if reaches {
                failures.push(format!(
                    "{at}: its ring {ring:?} reaches into {beside} {neighbour:?}"
                ));
            }
            if !covered.is_empty() {
                failures.push(format!(
                    "{at}: its ring {ring:?} is painted over by {covered:?}"
                ));
            }
        }
        cx.update(|window, cx| window.blur(cx));
        draw(cx);
    }
    cx.update(|window, _| window.set_scale_factor(2.));
    reset_strip_text(cx, &app);
    settle_tab_test(&app, cx).await;
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// [`the_strip_keeps_a_rings_room_beside_its_tabs_at`] the twelve cases
/// of the 1480 × 800 window.
#[cfg(target_os = "linux")]
#[gpui::test]
async fn the_strip_keeps_a_rings_room_beside_its_tabs_in_the_wide_window(cx: &mut TestAppContext) {
    let cases = strip_ring_cases();
    let part = &cases[STRIP_RINGS_IN_THE_WIDE_WINDOW];
    the_strip_keeps_a_rings_room_beside_its_tabs_at(part, cx).await;
}

/// [`the_strip_keeps_a_rings_room_beside_its_tabs_at`] the twelve cases
/// of the 461 × 490 window.
#[cfg(target_os = "linux")]
#[gpui::test]
async fn the_strip_keeps_a_rings_room_beside_its_tabs_in_the_narrow_window(
    cx: &mut TestAppContext,
) {
    let cases = strip_ring_cases();
    let part = &cases[STRIP_RINGS_IN_THE_NARROW_WINDOW];
    the_strip_keeps_a_rings_room_beside_its_tabs_at(part, cx).await;
}

/// What only the one walk's order covered. In one window,
/// [`the_strip_keeps_a_rings_room_beside_its_tabs_at`] the largest text
/// size in the 1480 × 800 window and then, at the same scale factor, in
/// the 461 × 490 one: each window's last case in [`strip_ring_cases`].
/// The one walk laid every text size and scale factor out in the wide
/// window before it laid it out in the narrow one; each part lays one
/// window out, so nothing the strip kept for a text size and scale
/// factor in the wide window is ever read in the narrow one. Which of
/// Menu's and Workspaces' labels the strip keeps
/// (`GitTurtle::tab_strip_labels`) depends on the window's width as
/// well: at 18 pt the narrow strip gives both up for its tabs. With the
/// wide window's two labels kept there for the text size and scale
/// factor, the walk finds New tab's ring and Workspaces' painted over,
/// which fails this test as it failed the one walk, and neither part.
#[cfg(target_os = "linux")]
#[gpui::test]
async fn the_strip_keeps_a_rings_room_beside_its_tabs_as_one_window_narrows(
    cx: &mut TestAppContext,
) {
    let cases = strip_ring_cases();
    let wide = cases[STRIP_RINGS_IN_THE_WIDE_WINDOW.end - 1];
    let narrow = cases[STRIP_RINGS_IN_THE_NARROW_WINDOW.end - 1];
    let (.., scale, interface) = wide;
    assert_eq!(
        (narrow.1, narrow.2),
        (scale, interface),
        "one scale factor and text size in both windows"
    );
    assert_eq!(
        cases.iter().map(|(.., interface)| *interface).max(),
        Some(interface),
        "the largest text size, whose narrow strip gives both labels up"
    );
    the_strip_keeps_a_rings_room_beside_its_tabs_at(&[wide, narrow], cx).await;
}

/// The two parts of the strip's ring walk run [`strip_ring_cases`]
/// between them, each case once and in the list's order, and each part
/// runs one case at least: a case added to the list that no part takes
/// fails here, as does one two parts take. Each part holds one window's
/// cases, the wide part the wider window's, so no part resizes between
/// the two.
#[cfg(target_os = "linux")]
#[test]
fn the_parts_of_the_strip_ring_walk_run_each_case_once() {
    let cases = strip_ring_cases();
    let parts = [
        STRIP_RINGS_IN_THE_WIDE_WINDOW,
        STRIP_RINGS_IN_THE_NARROW_WINDOW,
    ];
    assert!(
        parts.iter().all(|part| !part.is_empty()),
        "a part runs no case: {parts:?}"
    );
    let run: Vec<_> = parts
        .iter()
        .flat_map(|part| cases[part.clone()].iter().copied())
        .collect();
    assert_eq!(run, cases);
    let [wide, narrow] = parts.map(|part| {
        let (window, ..) = cases[part.start];
        assert!(
            cases[part.clone()]
                .iter()
                .all(|(other, ..)| *other == window),
            "the part {part:?} walks more than one window"
        );
        window
    });
    assert!(wide.0 > narrow.0, "{wide:?} is no wider than {narrow:?}");
}

/// Draws the test's window as client-decorated, with its controls,
/// while it lives, and as GPUI's test window once it is dropped.
#[cfg(target_os = "linux")]
struct Decorated;

#[cfg(target_os = "linux")]
impl Decorated {
    fn on() -> Self {
        crate::window_chrome::CLIENT_DECORATED.with(|decorated| decorated.set(true));
        Self
    }
}

#[cfg(target_os = "linux")]
impl Drop for Decorated {
    fn drop(&mut self) {
        crate::window_chrome::CLIENT_DECORATED.with(|decorated| decorated.set(false));
    }
}

/// In a client-decorated window, whose strip draws the window controls
/// and, after the tabs inside the list, the drag region, the tabs take
/// exactly the room `GitTurtle::tab_list_room` predicts for them, the
/// room `window_chrome::strip_width` leaves: the list, between Menu and
/// New tab, holds that room, one gap and the drag region's least width
/// inside its ring's room on either side, and a tab whose name the strip
/// cuts spans exactly that room. At 13 and 18 pt in 461 × 490 and
/// 640 × 680 windows at scale factors 1.25, 1.5 and 2. The exact-fit
/// tests above lay the strip out undecorated, where the decorated room
/// goes unchecked.
#[cfg(target_os = "linux")]
#[gpui::test]
async fn a_decorated_strip_gives_its_tabs_the_room_predicted(cx: &mut TestAppContext) {
    use crate::tags::tests::{draw, rendered};

    let _decorated = Decorated::on();
    let (_fixture, app, cx, paths) = strip_window(cx).await;
    app.update(cx, |app, cx| {
        app.project_names
            .insert(paths[0].clone(), "a much longer repository name".to_owned());
        cx.notify();
    });
    let mut failures = Vec::new();
    let mut cut = 0;
    for (interface, width, height) in [(13, 461., 490.), (18, 461., 490.), (18, 640., 680.)] {
        for scale in [1.25, 1.5, 2.] {
            // A resize puts the test window back at scale 2.
            resize_strip(cx, &app, (interface, width, height)).await;
            cx.update(|window, _| window.set_scale_factor(scale));
            settle_tab_test(&app, cx).await;
            draw(cx);
            let at = format!("{interface} pt in {width} × {height} at {scale}x");
            for control in ["minimize-window", "maximize-window", "close-window"] {
                if cx.debug_bounds(control).is_none() {
                    failures.push(format!("{at}: {control} is not drawn"));
                }
            }
            let (room, ring, gap, drag, whole) = cx.update(|window, cx| {
                let app = app.read(cx);
                let labels = app.tab_strip_labels(window, cx);
                (
                    app.tab_list_room(labels, app.tab_strip_labelled_actions(window), window, cx),
                    tab_list_ring_room(window, cx),
                    tab_gap(window),
                    window.pixel_snap(appearance::ui_size(32.)),
                    app.tabs_whole_width(window),
                )
            });
            let list = rendered(cx, "repository-tabs").size.width - ring * 2. - gap - drag;
            if (list - room).abs() >= px(0.01) {
                failures.push(format!(
                    "{at}: the list holds {list:?} for its tabs, predicted {room:?}"
                ));
            }
            if whole > room {
                cut += 1;
                let tab = rendered(cx, "repository-tab-frame-0").size.width;
                if (tab - room).abs() >= px(0.01) {
                    failures.push(format!(
                        "{at}: the cut tab is {tab:?} wide, not the {room:?} predicted"
                    ));
                }
            }
        }
    }
    cx.update(|window, _| window.set_scale_factor(2.));
    reset_strip_text(cx, &app);
    settle_tab_test(&app, cx).await;
    assert!(cut > 0, "some window cuts the tab's name");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The text sizes and windows the narrow tab strip tests lay out.
const STRIP_SIZES: [(u8, f32, f32); 6] = [
    (13, 1480., 980.),
    (13, 640., 680.),
    (13, 461., 490.),
    (18, 1480., 980.),
    (18, 640., 680.),
    (18, 461., 490.),
];

/// A 1480 × 980 window on two fresh repositories, "compact" and
/// "second", the first open in the only tab, and their paths. Keep the
/// returned directory until the test ends.
async fn strip_window(
    cx: &mut TestAppContext,
) -> (
    tempfile::TempDir,
    Entity<GitTurtle>,
    &mut VisualTestContext,
    [PathBuf; 2],
) {
    use gpui_kit::component::Root;
    use std::{cell::RefCell, rc::Rc};

    cx.executor().allow_parking();
    let fixture = tempfile::tempdir().unwrap();
    let paths = ["compact", "second"].map(|name| {
        crate::views::tests::fixture_repository(fixture.path().join(name))
            .path()
            .to_owned()
    });
    let initial = paths[0].clone();
    let destination = isolated_session("isolated-session.json");
    crate::views::tests::init_app(cx);
    let captured: Rc<RefCell<Option<Entity<GitTurtle>>>> = Default::default();
    let observed = captured.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let app = cx.new(|cx| {
            let mut app = GitTurtle::new(
                Some(initial),
                Preferences::default(),
                Session::default(),
                activity::State::default(),
                recovery_drafts::State::default(),
                window,
                cx,
            );
            app.repository_tabs.save_path = Some(destination);
            app
        });
        *captured.borrow_mut() = Some(app.clone());
        Root::new(app, window, cx)
    });
    let app = observed.borrow_mut().take().unwrap();
    cx.simulate_resize(size(px(1480.), px(980.)));
    settle_tab_test(&app, cx).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.apply_appearance(window, cx)));
    settle_tab_test(&app, cx).await;
    (fixture, app, cx, paths)
}

/// Lays the strip's window out at `interface` pt in `width` × `height`.
async fn resize_strip(
    cx: &mut VisualTestContext,
    app: &Entity<GitTurtle>,
    (interface, width, height): (u8, f32, f32),
) {
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.settings.interface_text_size = interface;
            let code = app.settings.code_text_size;
            appearance::apply_text_sizes(interface, code, window, cx);
            cx.notify();
        })
    });
    cx.simulate_resize(size(px(width), px(height)));
    settle_tab_test(app, cx).await;
    crate::tags::tests::draw(cx);
}

/// Puts the strip's window back at the default interface size.
fn reset_strip_text(cx: &mut VisualTestContext, app: &Entity<GitTurtle>) {
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let size = appearance::DEFAULT_INTERFACE_TEXT_SIZE;
            app.settings.interface_text_size = size;
            let code = app.settings.code_text_size;
            appearance::apply_text_sizes(size, code, window, cx);
        })
    });
}

/// A tab's width with `name` whole, and at its floor, the name's first
/// character and ellipsis, both with the tab's insets.
fn tab_widths(cx: &mut VisualTestContext, name: &str) -> (Pixels, Pixels) {
    cx.update(|window, _| {
        let weight = window.text_style().font_weight;
        let size = appearance::ui_text(12.);
        let insets = appearance::ui_size(crate::LABEL_INSET * 2.);
        let width = |text: &str| crate::views::shaped_width(text, size, weight, window);
        let cut = format!("{}…", &name[..1]);
        (
            insets + width(name).ceil(),
            insets + width(&cut).floor() + px(1.),
        )
    })
}

/// Content before decoration: a tab too wide for the strip's list cuts
/// its name, never its close button. At 13 and 18 pt in 461 and 640 px
/// windows the close button and the ring a focused one draws,
/// `button_ring_room` outside its edge, lie whole inside the list's clip
/// and the window, right of the tab, which is no wider than its whole
/// label and no narrower than its first character and ellipsis, so it
/// never shows a lone one. The native fixture's "compact" is whole in
/// every window: at 18 pt in the 461 × 490 half tile, where the list's
/// clip was about 116 px beside a labelled Menu and Workspaces and the
/// button was once cut, then the name, both are icons
/// (`tab_strip_actions_become_icons_before_a_tab_name_is_cut`). In a
/// 1480 × 980 window the tab keeps the width it had, the long name its
/// scaled 220 px. With two tabs, the list scrolls only once both names
/// are down to their floors, and no tab overlaps the next.
#[gpui::test]
async fn a_narrow_tab_strip_cuts_the_name_before_the_close_button(cx: &mut TestAppContext) {
    use crate::tags::tests::{content_mask, draw, holds, rendered};

    /// The list's clip, read from the first tab, which the pointer can
    /// always reach, and the window's bounds.
    fn clips(cx: &mut VisualTestContext) -> (Bounds<Pixels>, Bounds<Pixels>) {
        let mask = content_mask(cx, "repository-tab-0");
        cx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::default());
        draw(cx);
        let viewport = cx.update(|window, _| {
            Bounds::new(point(Pixels::ZERO, Pixels::ZERO), window.viewport_size())
        });
        (mask, viewport)
    }

    let (_fixture, app, cx, paths) = strip_window(cx).await;

    let (ring_room, device) = cx.update(|window, cx| {
        (
            appearance::button_ring_room(cx),
            px(1. / window.scale_factor()),
        )
    });

    for name in ["compact", "a much longer repository name"] {
        app.update(cx, |app, cx| {
            app.project_names.insert(paths[0].clone(), name.to_owned());
            cx.notify();
        });
        for sizes in STRIP_SIZES {
            let (interface, width, height) = sizes;
            let at = format!("{name:?} at {interface} pt in {width} × {height}");
            resize_strip(cx, &app, sizes).await;
            let (whole, floor) = tab_widths(cx, name);
            let tab = rendered(cx, "repository-tab-0");
            let close = rendered(cx, "repository-tab-close-0");
            let (mask, viewport) = clips(cx);
            let ring = close.dilate(ring_room);
            assert!(
                holds(mask, ring) && holds(viewport, ring),
                "{at}: the close button {close:?} and its ring {ring:?} are cut by the \
                 list's clip {mask:?} or the window {viewport:?}"
            );
            assert!(
                (close.size.width - appearance::ui_size(28.)).abs() < device
                    && tab.right() <= close.left() + device,
                "{at}: the close button {close:?} keeps its size right of the tab {tab:?}"
            );
            // A tab was never wider than its scaled 220 px.
            let widest = whole.min(appearance::ui_size(220.));
            assert!(
                tab.size.width >= floor - device && tab.size.width <= widest + device,
                "{at}: the tab {tab:?} lies between its first character and ellipsis \
                 {floor:?} and its whole label {whole:?}"
            );
            let cut = tab.size.width < whole - device;
            if width > 1000. {
                assert!(
                    (tab.size.width - widest).abs() < device,
                    "{at}: the tab {tab:?} keeps its width {widest:?}"
                );
            } else if name == "compact" {
                assert!(!cut, "{at}: the name is whole in {tab:?}");
            } else {
                assert!(cut, "{at}: the long name is cut in {tab:?}");
            }
        }
    }

    // Two tabs: each keeps its floor and its close button beside it, and
    // where both close buttons cannot be whole, both names are at their
    // floors and the list scrolls.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_repository_tab(paths[1].clone(), window, cx)
        })
    });
    settle_tab_test(&app, cx).await;
    for sizes in STRIP_SIZES {
        let (interface, width, height) = sizes;
        let at = format!("two tabs at {interface} pt in {width} × {height}");
        resize_strip(cx, &app, sizes).await;
        let (mask, viewport) = clips(cx);
        let tabs = [
            (
                "a much longer repository name",
                "repository-tab-0",
                "repository-tab-close-0",
            ),
            ("second", "repository-tab-1", "repository-tab-close-1"),
        ]
        .map(|(name, tab, close)| {
            let (_, floor) = tab_widths(cx, name);
            let (tab, close) = (rendered(cx, tab), rendered(cx, close));
            assert!(
                tab.size.width >= floor - device && tab.right() <= close.left() + device,
                "{at}: {name:?}, {tab:?}, keeps its floor {floor:?} left of {close:?}"
            );
            (tab, close, floor)
        });
        assert!(
            tabs[0].1.right() <= tabs[1].0.left() + device,
            "{at}: the first close button {:?} overlaps the second tab {:?}",
            tabs[0].1,
            tabs[1].0
        );
        let whole = tabs.iter().all(|(_, close, _)| {
            let ring = close.dilate(ring_room);
            holds(mask, ring) && holds(viewport, ring)
        });
        let floored = tabs
            .iter()
            .all(|(tab, _, floor)| tab.size.width < *floor + device);
        assert!(
            whole || floored,
            "{at}: a close button is cut in {mask:?} before both names reach their \
             floors: {tabs:?}"
        );
    }
    reset_strip_text(cx, &app);
}

/// One responsive order in the tab strip: Menu (on Linux) and Workspaces
/// keep their labels only where every tab's name is whole beside them,
/// and become 28 px icons, keeping their names, "Main Menu" and
/// "Workspaces and tab actions", before a tab's name is cut, one at a
/// time, Workspaces' first, and only where the tabs need the room. At 13
/// and 18 pt in 461 ×
/// 490, 640 × 680 and 1480 × 980 windows, with one tab named "compact" or
/// "a much longer repository name" and then with "second" beside it, the
/// form drawn is the one `tab_strip_labels` decides before layout, and
/// the list takes the room `tab_list_room` predicts for it; a labelled
/// control is as wide as predicted, while one shows every tab is whole,
/// and a control drawn as its icon would not fit its label: the room the
/// whole tabs leave empty in the list is less than the label takes. At 18
/// pt in the 461 × 490 half tile, where "compact" was cut to "com…"
/// beside a 100 px Menu and a 173 px Workspaces and then both became
/// icons with about 175 px of the list empty, Menu keeps its label beside
/// Workspaces' icon and the name is whole.
#[gpui::test]
async fn tab_strip_actions_become_icons_before_a_tab_name_is_cut(cx: &mut TestAppContext) {
    use crate::tags::tests::{draw, rendered};
    use crate::views::{COMPACT_NAMES, TabStripLabels};

    let (_fixture, app, cx, paths) = strip_window(cx).await;
    let (ring_room, device) = cx.update(|window, cx| {
        (
            appearance::button_ring_room(cx),
            px(1. / window.scale_factor()),
        )
    });
    let controls: &[(&str, &str)] = if cfg!(target_os = "linux") {
        &[
            ("main-menu", "Main Menu"),
            ("repository-workspaces", "Workspaces and tab actions"),
        ]
    } else {
        &[("repository-workspaces", "Workspaces and tab actions")]
    };
    let mut forms = std::collections::BTreeSet::new();
    for tabs in [1, 2] {
        if tabs == 2 {
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.open_repository_tab(paths[1].clone(), window, cx)
                })
            });
            settle_tab_test(&app, cx).await;
        }
        for name in ["compact", "a much longer repository name"] {
            app.update(cx, |app, cx| {
                app.project_names.insert(paths[0].clone(), name.to_owned());
                cx.notify();
            });
            for sizes in STRIP_SIZES {
                let (interface, width, height) = sizes;
                let at = format!("{name:?} of {tabs} tabs at {interface} pt in {width} × {height}");
                resize_strip(cx, &app, sizes).await;
                COMPACT_NAMES.with(|names| names.borrow_mut().clear());
                draw(cx);
                let names = COMPACT_NAMES.with(|names| names.borrow().clone());
                let (labels, room, (menu, workspaces), whole, icon) = cx.update(|window, cx| {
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
                        app.tab_strip_labelled_actions(window),
                        app.tabs_whole_width(window),
                        window.pixel_snap(appearance::ui_size(28.)),
                    )
                });
                forms.insert((interface, width as u32, tabs, name, labels));
                // A label is measured as layout lays it out, so a
                // labelled control is predicted as wide as it is drawn.
                for &(control, accessible) in controls {
                    let (labelled, wide) = match control {
                        "main-menu" => (labels.menu, menu),
                        _ => (labels.workspaces, workspaces),
                    };
                    let drawn = rendered(cx, control).size.width;
                    let predicted = if labelled { wide } else { icon };
                    assert!(
                        (drawn - predicted).abs() < px(0.01),
                        "{at}: {control} is {drawn:?}, predicted {predicted:?} wide"
                    );
                    assert_eq!(
                        names.get(control).copied(),
                        (!labelled).then_some(accessible),
                        "{at}: {control}'s compact name"
                    );
                    // Its label gave way because the tabs need its room.
                    assert!(
                        labelled || room - whole < wide - icon,
                        "{at}: {control} is its icon beside {:?} of empty list, which \
                         holds the {:?} its label adds",
                        room - whole,
                        wide - icon
                    );
                }
                // The list's bounds hold the ring's room on either side.
                let list = rendered(cx, "repository-tabs").size.width - ring_room * 2.;
                assert!(
                    (list - room).abs() < px(0.01),
                    "{at}: the tab list takes {list:?}, predicted {room:?}"
                );
                let names = [name, "second"];
                for index in 0..tabs {
                    let (whole, _) = tab_widths(cx, names[index]);
                    let whole = whole.min(appearance::ui_size(220.));
                    let tab = rendered(cx, ["repository-tab-0", "repository-tab-1"][index]);
                    assert!(
                        !labels.any() || tab.size.width >= whole - device,
                        "{at}: tab {index}, {tab:?}, is cut to less than {whole:?} \
                         beside labelled actions"
                    );
                }
            }
        }
    }
    // Each form is reached where its room is: both labels where the tabs
    // leave room, Menu's alone beside "compact" at 18 pt in the 461 × 490
    // half tile, where Linux draws Menu, and both icons beside the long
    // name there.
    let labelled = |menu: bool, workspaces| TabStripLabels {
        menu: menu && cfg!(target_os = "linux"),
        workspaces,
    };
    assert!(
        forms.contains(&(13, 1480, 1, "compact", labelled(true, true))),
        "{forms:?}"
    );
    assert!(
        !cfg!(target_os = "linux")
            || forms.contains(&(18, 461, 1, "compact", labelled(true, false))),
        "{forms:?}"
    );
    assert!(
        forms.iter().any(|form| form.4 == TabStripLabels::default()),
        "{forms:?}"
    );
    reset_strip_text(cx, &app);
}

/// A tab label is laid out once for windows at two scale factors drawn
/// in turn, as a monitor of each shows them: the cache keeps its whole
/// pixel and each read rounds it to that window's device pixels, so at
/// 1.5 it lands on a third of a pixel and at 2 on a half. Keyed by the
/// scale factor, the cache's one entry was laid out again at each change.
#[gpui::test]
async fn tab_labels_are_laid_out_once_across_scale_factors(cx: &mut TestAppContext) {
    let (_fixture, _app, cx, _paths) = strip_window(cx).await;
    let label = "a much longer repository name";
    // The label's width at `scale`, and the lines its read laid out.
    let read = |cx: &mut VisualTestContext, scale: f32| {
        let layouts = || crate::views::LINE_LAYOUTS.with(|count| count.get());
        cx.update(|window, _| {
            window.set_scale_factor(scale);
            let before = layouts();
            let key = crate::views::LineKey::current(window);
            let width = tab_label_widths(label, 0, &key, window).0;
            (width, layouts() - before)
        })
    };
    let first = [read(cx, 1.5).0, read(cx, 2.).0];
    for turn in 0..3 {
        for (scale, width) in [1.5, 2.].into_iter().zip(first) {
            assert_eq!(
                read(cx, scale),
                (width, 0),
                "turn {turn} at {scale}: its own width, with no label laid out again"
            );
        }
    }
    for (width, scale) in first.into_iter().zip([1.5, 2.]) {
        let device = f32::from(width) * scale;
        assert!(
            (device - device.round()).abs() < 0.001,
            "{width:?} on a device pixel at {scale}"
        );
    }
    cx.update(|window, _| window.set_scale_factor(2.));
}

/// A tab cut to its floor keeps the floor whole at scale factor 1.5:
/// in a window too narrow for its name, at 13, 17 and 18 pt, the tab
/// lays out at its floor, no narrower than its laid-out insets and the
/// floor's whole pixel, the room its first character and ellipsis need.
/// The floor in whole pixels lies off the device grid there for every
/// other width, as at 13 pt, and layout once rounded such a tab a third
/// of a pixel narrower; the floor is now rounded up to a device pixel, as
/// the label is. The insets are each snapped as layout snaps the label's
/// padding: at 17 pt their scaled sum rounded a device pixel short of
/// the two paddings. The window is too narrow on every platform's strip:
/// where its 160 px leave the drawn tab room past its floor, it gives
/// that room up (macOS 15, without Linux's Menu, drew the tab 56 px wide
/// there at 13 pt).
#[gpui::test]
async fn a_tab_at_its_floor_keeps_it_whole_at_a_fractional_scale(cx: &mut TestAppContext) {
    use crate::tags::tests::rendered;

    let (_fixture, app, cx, paths) = strip_window(cx).await;
    let name = "a much longer repository name";
    app.update(cx, |app, cx| {
        app.project_names.insert(paths[0].clone(), name.to_owned());
        cx.notify();
    });
    let mut off_grid = 0;
    for interface in [13, 17, 18] {
        let at = format!("{interface} pt");
        resize_strip(cx, &app, (interface, 160., 490.)).await;
        // A resize lays the window out at its own scale factor again.
        cx.update(|window, _| window.set_scale_factor(1.5));
        crate::tags::tests::draw(cx);
        let (insets, floor, device) = cx.update(|window, _| {
            assert_eq!(window.scale_factor(), 1.5, "{at}");
            let weight = window.text_style().font_weight;
            let size = appearance::ui_text(12.);
            let cut = crate::views::shaped_width("a…", size, weight, window);
            (
                tab_label_insets(window),
                cut.floor() + px(1.),
                px(1. / window.scale_factor()),
            )
        });
        let device_floor = f32::from(floor) * 1.5;
        off_grid += usize::from((device_floor - device_floor.round()).abs() > 0.01);
        // Too narrow for the name on every platform: 160 px leaves the
        // tab at its floor beside Linux's Menu, but macOS's strip holds
        // no Menu (`TabStripLabels`), and there the list kept 84 px at
        // 13 pt and the tab 56. Where the drawn tab has room past its
        // floor, the window gives up that room and a pixel more.
        let past = rendered(cx, "repository-tab-0").size.width - (insets + floor);
        if past >= device {
            let narrower = 160. - (f32::from(past) * 1.5).ceil() / 1.5 - 1.;
            resize_strip(cx, &app, (interface, narrower, 490.)).await;
            cx.update(|window, _| window.set_scale_factor(1.5));
            crate::tags::tests::draw(cx);
        }
        let tab = rendered(cx, "repository-tab-0");
        assert!(
            tab.size.width >= insets + floor - px(0.01),
            "{at}: the tab {tab:?} is narrower than its insets {insets:?} and floor {floor:?}"
        );
        assert!(
            tab.size.width < insets + floor + device,
            "{at}: the tab {tab:?} stands at its floor {floor:?}, the window too narrow"
        );
    }
    assert!(off_grid > 0, "a floor lies off the device grid at 1.5");
    reset_strip_text(cx, &app);
    cx.update(|window, _| window.set_scale_factor(2.));
}

/// The strip's choice measures every tab's whole label on each frame
/// (`tabs_whole_width`), and on a frame where no tab changed that
/// allocates nothing: each label is written into one buffer the thread
/// keeps and read from the label cache, under the line key the window's
/// root render read as it began (`LineKey::frame`), which reading again
/// within the render allocates nothing either. It once formatted each
/// tab's label, copied its project's name and read the key, three
/// allocations per tab, and collected the widths, one more per frame;
/// then read the key on its own, which builds the window's text style,
/// whose default font features GPUI allocates. In a frame the window
/// draws, the root render reads the key once and the strip, measuring
/// and drawing its tabs, reads none of its own: without the root
/// render's key the strip read two each frame, which the measurements
/// below, each under a key the test opens, would not see. The labels it
/// measures are the tabs' own: a renamed project's name, and a folder's
/// name with a running write's "· working".
#[gpui::test]
async fn the_tab_strip_measures_its_tabs_without_allocating(cx: &mut TestAppContext) {
    let (_fixture, app, cx, paths) = strip_window(cx).await;
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_repository_tab(paths[1].clone(), window, cx)
        })
    });
    settle_tab_test(&app, cx).await;
    app.update(cx, |app, cx| {
        app.project_names
            .insert(paths[0].clone(), "a much longer repository name".into());
        cx.notify();
    });
    crate::tags::tests::draw(cx);
    // One frame the window draws, every view built: the strip's line
    // keys as the strip's own source reads them.
    crate::views::line_key_reads::watch("repository_tabs.rs");
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    let reads = crate::views::line_key_reads::take();
    crate::views::line_key_reads::stop();
    assert_eq!(
        reads,
        crate::views::line_key_reads::Reads {
            frames: 1,
            shared: 2,
            read: 0
        },
        "the root render reads the line key once, and the strip's measurement and its \
         tabs share it"
    );
    // Reading the line key within the window's root render, which reads
    // it once as it begins.
    let key = cx.update(|window, _| {
        let _frame = crate::views::LineKey::frame(window);
        let before = allocations();
        let _ = crate::views::LineKey::current(window);
        allocations() - before
    });
    assert_eq!(key, 0, "reading the line key within the render allocates");
    // The tab list's whole width, and what measuring it allocates within
    // the window's root render.
    let measure = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let _frame = crate::views::LineKey::frame(window);
            let app = app.read(cx);
            let before = allocations();
            let whole = app.tabs_whole_width(window);
            (whole, allocations() - before)
        })
    };
    let labels = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| {
            app.repository_tabs
                .tabs
                .iter()
                .map(|tab| app.tab_label(tab).0)
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(
        labels(cx),
        ["a much longer repository name", "second"],
        "each tab's label is its project's name"
    );
    let (whole, _) = measure(cx);
    for frame in 0..3 {
        assert_eq!(
            measure(cx),
            (whole, 0),
            "frame {frame}: the same width, with nothing allocated"
        );
    }
    // A tab that changes is measured again, and then allocates nothing.
    app.update(cx, |app, cx| {
        app.operation_busy = Some("Fetching…");
        app.operation_repository = Some(paths[1].clone());
        cx.notify();
    });
    crate::tags::tests::draw(cx);
    cx.executor()
        .advance_clock(crate::workspace::BUSY_LOOK_DELAY);
    crate::tags::tests::draw(cx);
    assert_eq!(
        labels(cx),
        ["a much longer repository name", "second · working"],
        "the busy tab's label reports its work"
    );
    let (working, _) = measure(cx);
    assert!(working > whole, "{working:?} for the longer label");
    assert_eq!(measure(cx), (working, 0), "nothing allocated");
    app.update(cx, |app, cx| {
        app.operation_busy = None;
        app.operation_repository = None;
        cx.notify();
    });
}

/// Every clip that keeps room for the ring a focused Button draws outside
/// its edge keeps exactly the installed ring's room,
/// `appearance::button_ring_room`, and follows a ring of another size:
/// the repository tab list, the Tags list, the Reflog list and the Your
/// themes list. The Your themes list's room is also the room its page
/// reveal keeps around a revealed row, and the room its strips cover
/// while the rows stand off a boundary (`rows_off_boundary`).
#[gpui::test]
async fn every_ring_room_follows_the_installed_ring(cx: &mut TestAppContext) {
    use crate::tags::tests::{content_mask, draw, install_ring, rendered, tagged_repository};
    use appearance::{ThemeChoice, custom::CustomTheme};
    use gpui_kit::component::{FocusRing, Root, Theme, WindowExt};
    use std::{cell::RefCell, rc::Rc};

    /// How far inside `mask` the nearest of `control`'s edges stands.
    fn room_kept(mask: Bounds<Pixels>, control: Bounds<Pixels>) -> Pixels {
        [
            control.left() - mask.left(),
            control.top() - mask.top(),
            mask.right() - control.right(),
            mask.bottom() - control.bottom(),
        ]
        .into_iter()
        .fold(Pixels::MAX, Pixels::min)
    }
    fn assert_room(what: &str, kept: Pixels, room: Pixels) {
        assert!(
            (kept - room).abs() < px(0.01),
            "{what} keeps {kept:?} of room, not the installed ring's {room:?}"
        );
    }
    fn shown(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
        settings::shown(cx, selector).unwrap_or_else(|| panic!("{selector} is rendered"))
    }
    fn seed(cx: &mut VisualTestContext, app: &Entity<GitTurtle>, count: u32) {
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                let themes = (1..=count)
                    .map(|n| {
                        let base = ThemeChoice::ALL[(n as usize - 1) % ThemeChoice::ALL.len()];
                        CustomTheme::from_base(n, format!("Seed {n:02}"), base)
                    })
                    .collect();
                app.set_custom_themes(themes, cx);
                cx.notify();
            })
        });
        draw(cx);
    }
    fn scroll_rows(cx: &mut VisualTestContext, app: &Entity<GitTurtle>, y: Pixels) {
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.theme_editor
                    .rows_scroll()
                    .0
                    .borrow()
                    .base_handle
                    .set_offset(point(Pixels::ZERO, y));
                app.notify_settings_page(cx);
            })
        });
        draw(cx);
    }
    fn scroll_page(cx: &mut VisualTestContext, app: &Entity<GitTurtle>, y: Pixels) {
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.theme_editor
                    .page_scroll()
                    .set_offset(point(Pixels::ZERO, y));
                app.notify_settings_page(cx);
            })
        });
        draw(cx);
    }

    cx.executor().allow_parking();
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    let initial = repo.path().to_owned();
    let destination = isolated_session("isolated-session.json");
    crate::views::tests::init_app(cx);
    cx.update(|cx| {
        // A dialog otherwise slides in on a wall-clock animation.
        cx.set_reduce_motion(true);
    });
    let captured: Rc<RefCell<Option<Entity<GitTurtle>>>> = Default::default();
    let observed = captured.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let app = cx.new(|cx| {
            let mut app = GitTurtle::new(
                Some(initial),
                Preferences::default(),
                Session::default(),
                activity::State::default(),
                recovery_drafts::State::default(),
                window,
                cx,
            );
            app.repository_tabs.save_path = Some(destination);
            app
        });
        *captured.borrow_mut() = Some(app.clone());
        Root::new(app, window, cx)
    });
    let app = observed.borrow_mut().take().unwrap();
    cx.simulate_resize(size(px(1000.), px(680.)));
    settle_tab_test(&app, cx).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.apply_appearance(window, cx)));
    settle_tab_test(&app, cx).await;

    // A ring of another size than the palette's: 1 px wide, 1 px out.
    // Smaller, so the window's own edge, 3.5 px above the strip's tabs,
    // does not clip before the tab list does.
    let installed = cx.read(|cx| Theme::global(cx).button_focus_ring);
    assert_eq!(installed, appearance::BUTTON_FOCUS_RING);
    let ring = FocusRing {
        width: px(1.),
        gap: px(1.),
        ..installed
    };
    install_ring(cx, &app, ring);
    let room = cx.read(appearance::button_ring_room);
    assert_eq!(room, px(2.), "the helper follows the installed ring");

    // The repository tab list. The window's deferred open adds the tab
    // before any read, and the settles above ran it, so the frame
    // `install_ring` drew already holds the tab: nothing to wait for.
    let tab = rendered(cx, "repository-tab-0");
    assert_room(
        "the tab list",
        room_kept(content_mask(cx, "repository-tab-0"), tab),
        room,
    );

    // The Tags list.
    // Tags opens once its list, read on the operation executor's own
    // thread, lands: wait for that read rather than for wall-clock time.
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_tags(window, cx)));
    crate::tags::tests::read_lands(&app, cx).await;
    draw(cx);
    let row = rendered(cx, "tag-row-0");
    assert_room(
        "the Tags list",
        room_kept(content_mask(cx, "tag-row-0"), row),
        room,
    );
    cx.update(|window, cx| window.close_all_dialogs(cx));
    draw(cx);

    // The Reflog list.
    // The Reflog reads on a thread of its own; its browser waits for that
    // read to land rather than for wall-clock time.
    let browser =
        cx.update(|window, cx| app.update(cx, |app, cx| app.open_reflog_browser(window, cx)));
    crate::focus_ring::sweep::Opened::finish(browser, cx);
    draw(cx);
    let entry = rendered(cx, "reflog-entry-0");
    assert_room(
        "the Reflog list",
        room_kept(content_mask(cx, "reflog-entry-0"), entry),
        room,
    );
    cx.update(|window, cx| window.close_all_dialogs(cx));
    draw(cx);

    // The Your themes list: the room above its first row and below its
    // last, over the rows' box, which the list clips at its own bounds.
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_settings(window, cx)));
    seed(cx, &app, 4);
    let list = shown(cx, "custom-themes-rows");
    let rows_box = shown(cx, "custom-themes-rows-box");
    let first = shown(cx, "custom-theme-1");
    let last = shown(cx, "custom-theme-4");
    assert_room("the Your themes list above", first.top() - list.top(), room);
    assert_room(
        "the Your themes list below",
        list.bottom() - last.bottom(),
        room,
    );
    assert_eq!(
        (first.top(), last.bottom()),
        (rows_box.top(), rows_box.bottom()),
        "the room moves no row: the rows fill their box"
    );

    // The page reveal keeps the same room around the revealed row: with
    // the rows' box flush against the page's bottom, focusing the last
    // row's Delete… scrolls the page by the room and no further.
    let viewport = shown(cx, "settings-scroll");
    let offset = cx.read(|cx| app.read(cx).theme_editor.page_scroll().offset().y);
    scroll_page(cx, &app, offset + viewport.bottom() - rows_box.bottom());
    assert_eq!(
        shown(cx, "custom-themes-rows-box").bottom(),
        viewport.bottom(),
        "the rows' box is flush against the page's bottom"
    );
    let handle = cx.update(|_, cx| app.read(cx).theme_editor.row_focus(4, cx));
    cx.update(|window, cx| {
        theme_editor::State::focus_row_action(
            &handle,
            theme_editor::RowFocus::Action(2),
            window,
            cx,
        )
    });
    draw(cx);
    let last = shown(cx, "custom-theme-4");
    let list = shown(cx, "custom-themes-rows");
    assert_room(
        "the page reveal below the last row",
        viewport.bottom() - last.bottom(),
        room,
    );
    assert_eq!(
        list.bottom(),
        viewport.bottom(),
        "the page reveals the list's own room, and no more"
    );
    cx.update(|window, cx| window.blur(cx));
    draw(cx);

    // The strips cover exactly the room while the rows stand off a row
    // boundary, and are absent on one.
    seed(cx, &app, 32);
    scroll_page(cx, &app, Pixels::ZERO);
    scroll_rows(cx, &app, px(-10.));
    let list = shown(cx, "custom-themes-rows");
    let rows_box = shown(cx, "custom-themes-rows-box");
    let top = shown(cx, "custom-themes-ring-room-top");
    let bottom = shown(cx, "custom-themes-ring-room-bottom");
    assert_eq!(
        top,
        Bounds::new(list.origin, size(list.size.width, room)),
        "the top strip is the room above the rows"
    );
    assert_eq!(
        bottom,
        Bounds::new(
            point(list.left(), rows_box.bottom()),
            size(list.size.width, room)
        ),
        "the bottom strip is the room below them"
    );
    assert_eq!(bottom.bottom(), list.bottom());
    scroll_rows(cx, &app, Pixels::ZERO);
    assert!(
        !settings::page_shows(cx, "custom-themes-ring-room-top"),
        "on a boundary the room is the ring's"
    );

    cx.update(|window, cx| {
        Theme::global_mut(cx).button_focus_ring = installed;
        window.refresh();
    });
    settle_tab_test(&app, cx).await;
}

#[gpui::test]
async fn closing_the_last_repository_tab_keeps_application_actions_reachable(
    cx: &mut TestAppContext,
) {
    use gpui_kit::component::Root;
    use std::{cell::RefCell, rc::Rc};

    cx.executor().allow_parking();
    let fixture = tempfile::tempdir().unwrap();
    let repository = crate::views::tests::fixture_repository(fixture.path().join("repository"));
    let path = repository.path().to_owned();
    let destination = isolated_session("isolated-session.json");
    crate::views::tests::init_app(cx);
    let captured: Rc<RefCell<Option<Entity<GitTurtle>>>> = Default::default();
    let observed = captured.clone();
    let (_, window_cx) = cx.add_window_view(move |window, cx| {
        let app = cx.new(|cx| {
            let mut app = GitTurtle::new(
                Some(path),
                Preferences::default(),
                Session::default(),
                activity::State::default(),
                recovery_drafts::State::default(),
                window,
                cx,
            );
            app.repository_tabs.save_path = Some(destination);
            app
        });
        *captured.borrow_mut() = Some(app.clone());
        Root::new(app, window, cx)
    });
    let app = observed.borrow_mut().take().unwrap();
    settle_tab_test(&app, window_cx).await;
    window_cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        app.update(cx, |app, cx| {
            assert_eq!(app.repository_tabs.tabs.len(), 1);
            app.focus.focus(window, cx);
            app.page_return_focus = Some(app.focus.clone());
            app.close_repository_tab(0, window, cx);
            assert!(app.page == AppPage::Projects);
            assert!(app.page_return_focus.is_none());
        });
        window.draw(cx).clear(cx);
        // Focus is on the page's selected action tab, drawn with its
        // ring, inside the window's own handlers.
        app.update(cx, |app, cx| {
            assert!(app.hub.read(cx).selected_mode_focused(window));
            assert!(app.app_focus.contains_focused(window, cx));
        });
        window.dispatch_action(Box::new(ShowSettings), cx);
    });
    window_cx.executor().run_until_parked();
    assert!(app.read_with(window_cx, |app, _| app.page == AppPage::Settings));
    settle_tab_test(&app, window_cx).await;
}

/// Under More contrast the selected repository tab, whose `selected`
/// frame joins its Button to its close button, draws one 1 px edge in the
/// kit's resting edge over that frame (`appearance::resting_edge`), at
/// rest and with the pointer over its Button, and none over either
/// Button inside it: its Button rests on the frame's fill with none of
/// its own (`appearance::control_button_variant_on_fill`), so the kit
/// draws no second edge. Off, the frame draws no edge and its Button
/// keeps the shared helper's selected fill, in Midnight and Braden; the
/// frame and both Buttons keep their bounds.
#[gpui::test]
async fn the_selected_tab_draws_one_resting_edge_over_its_frame(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = views::tests::history_window(cx).await;
    cx.update(|_, cx| cx.set_reduce_motion(true));
    views::tests::settle(&app, cx).await;
    let selectors = [
        "repository-tab-frame-0",
        "repository-tab-0",
        "repository-tab-close-0",
    ];
    for theme in [
        appearance::ThemeChoice::Midnight,
        appearance::ThemeChoice::Daylight,
    ] {
        for hovered in [false, true] {
            let [off, on] = [false, true].map(|more| {
                cx.update(|window, cx| {
                    appearance::set_more_contrast(more, cx);
                    theme.apply(Some(window), cx);
                });
                views::tests::draw(cx);
                let bounds = selectors.map(|selector| {
                    cx.debug_bounds(selector)
                        .unwrap_or_else(|| panic!("{selector} drawn"))
                });
                let pointer = if hovered {
                    bounds[1].center()
                } else {
                    point(px(1.), px(1.))
                };
                cx.simulate_mouse_move(pointer, None, Modifiers::default());
                views::tests::draw(cx);
                let edges = appearance::painted_edges(cx, bounds[0]);
                let tab = appearance::painted_button(cx, bounds[1]).0;
                (bounds, edges, tab)
            });
            let at = format!("{theme:?} hovered {hovered}");
            assert_eq!(on.0, off.0, "{at}: the frame and Buttons keep their bounds");
            assert!(off.1.is_empty(), "{at}: off, no edge: {:?}", off.1);
            let (edge, selected) = cx.update(|_, cx| {
                let palette = appearance::palette(cx);
                (palette.resting_edge(), palette.selected)
            });
            let [drawn] = on.1[..] else {
                panic!("{at}: one edge in the frame: {:?}", on.1);
            };
            let over = |a: Bounds<Pixels>, b: Bounds<Pixels>| {
                [
                    (a.left(), b.left()),
                    (a.top(), b.top()),
                    (a.right(), b.right()),
                    (a.bottom(), b.bottom()),
                ]
                .into_iter()
                .all(|(a, b)| (a - b).abs() < px(0.5))
            };
            assert!(
                drawn.one_px && drawn.color == edge && over(drawn.bounds, on.0[0]),
                "{at}: #{edge:06x} over the frame {:?}: {drawn:?}",
                on.0[0]
            );
            if !hovered {
                let fill = gpui_kit::Background::from(gpui_kit::Hsla::from(rgb(selected)));
                assert_eq!(off.2, [fill], "{at}: off, the Button fills as the helper");
                assert!(on.2.is_empty(), "{at}: on, no fill of its own: {:?}", on.2);
            }
        }
    }
    cx.update(|window, cx| {
        appearance::set_more_contrast(false, cx);
        appearance::ThemeChoice::Midnight.apply(Some(window), cx);
    });
}
