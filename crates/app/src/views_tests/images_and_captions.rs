use super::super::*;
use super::helpers::*;
use core::prelude::v1::test;

/// Where the captions cannot hold an open control beside its side's
/// name, as at 13 and 18 pt in a 461 × 490 window, both stand as their
/// icons in the comparison's toolbar, on the zoom menu's row after it,
/// Before's first, and never over the image: beneath the names they took
/// a line of their own, 48 px of the image's room at 18 pt. The toolbar
/// keeps the rows it has with no control offered, and the captions and
/// the image keep the room they have then. Away from its side's name,
/// each tooltip names the side, as its accessible name does. Reached by
/// Tab on its name's line in a wide window, where it draws its ring,
/// Before's control keeps focus and its ring as the window narrows and
/// moves it into the toolbar, where Tab moves on to After's.
#[cfg(target_os = "linux")]
#[gpui::test]
async fn narrow_image_open_controls_stand_in_the_toolbar_row(cx: &mut TestAppContext) {
    use crate::system_preview::tests::png;
    let (before, after) = (png(Some(b"before")), png(Some(b"after")));
    let input = file_commits(&[
        ("add", &[("image.png", &before)]),
        ("change", &[("image.png", &after)]),
    ]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    cx.update(|_, cx| appearance::ThemeChoice::Midnight.apply(None, cx));
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    let bounds = |selector: &'static str, cx: &mut VisualTestContext| {
        cx.debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is drawn"))
    };
    let slack = px(0.5);
    // The toolbar, the captions and the image's room in each window, with
    // the controls offered.
    let mut offered = Vec::new();
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(461.), px(490.)));
        CONTROL_TOOLTIPS.with(|tooltips| tooltips.borrow_mut().clear());
        draw(cx);
        let at = format!("{text} pt in 461 × 490");
        let toolbar = bounds("image-toolbar", cx);
        let zoom = bounds("image-zoom-menu", cx);
        let group = bounds("image-open-controls", cx);
        let controls = ["image-system-preview-0", "image-system-preview-1"]
            .map(|selector| bounds(selector, cx));
        assert!(
            holds_with_ring(toolbar, group),
            "{at}: the controls {group:?} lie in the toolbar {toolbar:?}"
        );
        for control in controls {
            assert!(
                group.contains(&control.center())
                    && holds_with_ring(toolbar, control)
                    && (control.center().y - zoom.center().y).abs() <= slack
                    && control.left() >= zoom.right(),
                "{at}: {control:?} stands after the zoom menu {zoom:?} on its row"
            );
        }
        assert!(
            controls[0].right() <= controls[1].left(),
            "{at}: Before's first: {controls:?}"
        );
        let captions = bounds("image-captions-and-stage", cx);
        assert!(
            toolbar.bottom() <= captions.top() + slack,
            "{at}: above the captions and the image {captions:?}"
        );
        for (index, side) in ["Before", "After"].into_iter().enumerate() {
            let tooltip = CONTROL_TOOLTIPS.with(|tooltips| {
                tooltips
                    .borrow()
                    .get(format!("image-system-preview-{index}").as_str())
                    .cloned()
            });
            assert_eq!(
                tooltip.as_deref(),
                Some(
                    format!("Open in default app: {side}, a read-only copy as a PNG image")
                        .as_str()
                ),
                "{at}: its tooltip names its side"
            );
        }
        offered.push([
            toolbar.size.height,
            bounds("image-side-caption-0", cx).size.height,
            bounds("image-canvas-area", cx).size.height,
        ]);
    }
    // Reached by Tab on its name's line, Before's control keeps focus and
    // its ring as the window narrows and moves it.
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(1480.), px(980.)));
    draw(cx);
    let [before_focus, after_focus] = app.read_with(cx, |app, _| {
        app.image_comparison
            .open_focus()
            .expect("the controls' focus handles")
    });
    let caption = bounds("image-side-caption-0", cx);
    assert!(
        caption.contains(&bounds("image-system-preview-0", cx).center()),
        "wide, Before's control follows its name"
    );
    // The control `selector` draws the button's focus ring around it.
    let ringed = |selector: &'static str, cx: &mut VisualTestContext| {
        let ring = bounds(selector, cx).dilate(cx.read(appearance::button_ring_room));
        cx.update(|window, _| {
            let scale = window.scale_factor();
            window.painted_quads().into_iter().any(|quad| {
                let logical = |value: ScaledPixels| px(value.as_f32() / scale);
                let edge = Bounds::new(
                    point(logical(quad.bounds.origin.x), logical(quad.bounds.origin.y)),
                    size(
                        logical(quad.bounds.size.width),
                        logical(quad.bounds.size.height),
                    ),
                );
                quad.border_widths.top.0 > 0.
                    && (edge.left() - ring.left()).abs() < px(0.5)
                    && (edge.right() - ring.right()).abs() < px(0.5)
                    && (edge.top() - ring.top()).abs() < px(0.5)
                    && (edge.bottom() - ring.bottom()).abs() < px(0.5)
            })
        })
    };
    cx.update(|_, cx| {
        shortcuts::bind_keys(cx);
        native_accessibility::bind_keys(cx);
    });
    // From a click on the image toolbar's Fit, Tab reaches it beside its
    // name.
    let zooms = bounds("image-zooms", cx);
    cx.simulate_click(
        point(zooms.left() + px(8.), zooms.center().y),
        Modifiers::default(),
    );
    draw(cx);
    let mut tabs = 0;
    while !cx.update(|window, _| before_focus.is_focused(window)) {
        assert!(tabs < 40, "Tab reaches Before's control beside its name");
        cx.simulate_keystrokes("tab");
        draw(cx);
        tabs += 1;
    }
    assert!(
        ringed("image-system-preview-0", cx),
        "beside its name, Before's control draws its ring"
    );
    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
    assert!(
        bounds("image-open-controls", cx).contains(&bounds("image-system-preview-0", cx).center()),
        "narrow, Before's control stands in the toolbar"
    );
    assert!(
        cx.update(|window, _| before_focus.is_focused(window))
            && ringed("image-system-preview-0", cx),
        "in the toolbar, Before's control keeps focus and its ring"
    );
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert!(
        cx.update(|window, _| after_focus.is_focused(window))
            && ringed("image-system-preview-1", cx),
        "Tab moves from Before's control to After's, which draws the ring"
    );
    // With no control offered, the toolbar, the captions and the image
    // take the same room.
    edit_image_sides(&app, cx, |_, image| image.system_preview = None);
    for (text, offered) in [13, 18].into_iter().zip(offered) {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(461.), px(490.)));
        draw(cx);
        assert!(cx.debug_bounds("image-system-preview-0").is_none());
        let none = [
            bounds("image-toolbar", cx).size.height,
            bounds("image-side-caption-0", cx).size.height,
            bounds("image-canvas-area", cx).size.height,
        ];
        assert_eq!(
            offered, none,
            "{text} pt in 461 × 490: the toolbar, a caption and the image keep their heights"
        );
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The image toolbar keeps the rows it has without the sides' open
/// controls wherever it holds them: from 461 to 520 px, at 13 and 18 pt,
/// side by side and overlaid, the toolbar is as tall with both controls
/// offered as with neither, and the walk meets them in the toolbar.
#[cfg(target_os = "linux")]
#[gpui::test]
async fn the_open_controls_never_add_a_toolbar_row(cx: &mut TestAppContext) {
    use crate::image_compare::Mode;
    use crate::system_preview::tests::png;
    /// The toolbar's height at each text size, mode and sampled width, and
    /// whether it held the controls there.
    fn toolbars(
        app: &Entity<GitTurtle>,
        cx: &mut VisualTestContext,
        widths_by_case: &[Vec<u16>],
    ) -> Vec<(String, Pixels, bool)> {
        let mut toolbars = Vec::new();
        let mut case_index = 0;
        for text in [13, 18] {
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            for mode in [Mode::SideBySide, Mode::Overlay] {
                app.update(cx, |app, cx| {
                    app.set_image_mode(mode);
                    cx.notify();
                });
                for &width in &widths_by_case[case_index] {
                    cx.simulate_resize(size(px(width as f32), px(490.)));
                    draw(cx);
                    let toolbar = cx.debug_bounds("image-toolbar").expect("the toolbar");
                    toolbars.push((
                        format!("{text} pt, {mode:?}, {width} px"),
                        toolbar.size.height,
                        cx.debug_bounds("image-open-controls").is_some(),
                    ));
                }
                case_index += 1;
            }
        }
        cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
        toolbars
    }
    let (before, after) = (png(Some(b"before")), png(Some(b"after")));
    let input = file_commits(&[
        ("add", &[("image.png", &before)]),
        ("change", &[("image.png", &after)]),
    ]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    // Bisect where `image-open-controls` appears in `461..=520` per `(text, mode)`.
    let mut widths_by_case = Vec::new();
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        for mode in [Mode::SideBySide, Mode::Overlay] {
            app.update(cx, |app, cx| {
                app.set_image_mode(mode);
                cx.notify();
            });
            let mut probe = |w: u16| -> bool {
                cx.simulate_resize(size(px(w as f32), px(490.)));
                draw(cx);
                cx.debug_bounds("image-open-controls").is_some()
            };
            let h_461 = probe(461);
            let h_520 = probe(520);
            let mut widths = vec![461u16, 520];
            if h_461 != h_520 {
                let (mut lo, mut hi) = (461u16, 520u16);
                while hi - lo > 1 {
                    let mid = lo + (hi - lo) / 2;
                    if probe(mid) == h_461 {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                widths.extend([lo.saturating_sub(1).max(461), lo, hi, (hi + 1).min(520)]);
            }
            widths.sort_unstable();
            widths.dedup();
            widths_by_case.push(widths);
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    let offered = toolbars(&app, cx, &widths_by_case);
    assert!(
        offered.iter().any(|(_, _, held)| *held),
        "the walk meets the controls in the toolbar"
    );
    edit_image_sides(&app, cx, |_, image| image.system_preview = None);
    let none = toolbars(&app, cx, &widths_by_case);
    for ((at, offered, _), (_, none, held)) in offered.iter().zip(&none) {
        assert!(!held, "{at}: no control offered");
        assert!(
            (*offered - *none).abs() <= px(0.5),
            "{at}: the toolbar is {offered:?} tall with the controls and {none:?} without"
        );
    }
}

/// The room beneath an image comparison's toolbar measures its captions,
/// a click's band and an absent side's reason again only where the
/// column's width, the text sizes or font, or what the captions and the
/// band say changed (`image_compare::CaptionKey`): every redraw laid the
/// captions out twice more, to throw away, and shaped their text, though
/// a pan drag's or a GIF's frames change none of them. A redraw, a zoom,
/// another mode and a taller window measure nothing and make no owned
/// key; a narrower window, a larger interface size and an image's other
/// dimensions each measure once, with one key.
#[gpui::test]
async fn an_image_comparison_measures_its_captions_only_when_they_change(cx: &mut TestAppContext) {
    use crate::system_preview::tests::png;
    /// How often `change` and the frames it draws measured the captions,
    /// each time making one owned key and none where nothing changed.
    fn measures(cx: &mut VisualTestContext, change: impl FnOnce(&mut VisualTestContext)) -> usize {
        use crate::image_compare::{CAPTION_FITS, CAPTION_KEYS};
        let (fits, keys) = (CAPTION_FITS.get(), CAPTION_KEYS.get());
        change(cx);
        draw(cx);
        let (fits, keys) = (CAPTION_FITS.get() - fits, CAPTION_KEYS.get() - keys);
        assert_eq!(keys, fits, "an owned key only for a measurement");
        fits
    }
    let (before, after) = (png(Some(b"before")), png(Some(b"after")));
    let input = file_commits(&[
        ("add", &[("image.png", &before)]),
        ("change", &[("image.png", &after)]),
    ]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    assert!(
        measures(cx, |cx| cx.simulate_resize(size(px(1480.), px(900.)))) > 0,
        "the comparison measures its captions"
    );
    let redraw = |app: &Entity<GitTurtle>| {
        let app = app.clone();
        move |cx: &mut VisualTestContext| app.update(cx, |_, cx| cx.notify())
    };
    assert_eq!(measures(cx, redraw(&app)), 0, "a redraw measures nothing");
    let zoom = app.clone();
    assert_eq!(
        measures(cx, move |cx| zoom.update(cx, |app, cx| {
            app.set_image_zoom(2.);
            cx.notify();
        })),
        0,
        "nor does a zoom"
    );
    let mode = app.clone();
    assert_eq!(
        measures(cx, move |cx| mode.update(cx, |app, cx| {
            app.set_image_mode(crate::image_compare::Mode::Overlay);
            cx.notify();
        })),
        0,
        "nor another mode"
    );
    assert_eq!(
        measures(cx, |cx| cx.simulate_resize(size(px(1480.), px(980.)))),
        0,
        "nor a taller window"
    );
    assert_eq!(
        measures(cx, |cx| cx.simulate_resize(size(px(1400.), px(980.)))),
        1,
        "a narrower window measures once"
    );
    assert_eq!(measures(cx, redraw(&app)), 0, "and then nothing");
    assert_eq!(
        measures(cx, |cx| cx.update(|window, cx| {
            appearance::apply_text_sizes(18, 12, window, cx)
        })),
        1,
        "a larger interface size measures once"
    );
    assert_eq!(measures(cx, redraw(&app)), 0, "and then nothing");
    let sides = app.clone();
    assert_eq!(
        measures(cx, move |cx| edit_image_sides(&sides, cx, |_, side| {
            if let Some(image) = side.image.as_mut() {
                (image.original_width, image.original_height) = (640, 480);
            }
        })),
        1,
        "other dimensions measure once"
    );
    assert_eq!(measures(cx, redraw(&app)), 0, "and then nothing");
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// At a zoom other than Fit the pan follows the zooms and never takes a
/// toolbar row of its own, so the captions and their open controls stay
/// where Fit draws them: at 18 pt in a 461 × 490 window a row of four
/// arrows put the captions 48 px lower, at 350 rather than 302, Before's
/// control under the preview's clip and Compare's footer past its foot.
/// Side by side at 13 and 18 pt, in 461 × 490, 461 × 980, 640 × 680 and
/// 1,480 × 980 windows and every 40 px from 461 to 1,461 px wide 490 px
/// tall, each zoom past Fit draws one form of the pan beside the zooms,
/// whole in the preview with its focus ring: four arrows, a Pan menu, or
/// the zoom menu's own items, which it is then named for ("Zoom and pan:
/// 100%"). The sides' names and open controls stay where Fit drew them
/// and the zooms keep the form Fit drew them in; at 18 pt in 461 × 490
/// both controls lie whole in the preview. Overlaid and wiped too, in
/// the named windows and every 80 px, the zooms keep the place they
/// have side by side (they moved to the toolbar's centre when an
/// adjustment joined it) and the adjustment lies in the column (its
/// labelled line ran past it at 13 pt in 461 px) and its line is read
/// as its whole line, "After opacity · 50%", even where it shows its
/// value alone, as at 18 pt in 461 px (it once read only "50%"), and at
/// every amount the forms and widths stay. Wider, the zooms are never
/// less labelled. The walk meets all three forms, and each moves a large
/// image as the arrow does; at the images' start Pan left and Pan up are
/// unavailable, the drawn arrows disabled and the menus passing over
/// them, and Pan left becomes available once the images have moved
/// right.
#[cfg(target_os = "linux")]
#[gpui::test]
async fn the_pan_never_takes_a_toolbar_row(cx: &mut TestAppContext) {
    use crate::native_accessibility::written;
    use crate::system_preview::tests::png;
    let (before, after) = (png(Some(b"before")), png(Some(b"after")));
    let input = file_commits(&[
        ("add", &[("image.png", &before)]),
        ("change", &[("image.png", &after)]),
    ]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    cx.update(|_, cx| appearance::ThemeChoice::Midnight.apply(None, cx));
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    // Large enough to pan at every zoom past Fit.
    edit_image_sides(&app, cx, |_, side| {
        if let Some(image) = side.image.as_mut() {
            (image.width, image.height) = (2000, 2000);
            (image.original_width, image.original_height) = (2000, 2000);
        }
    });
    let bounds = |selector: &'static str, cx: &mut VisualTestContext| {
        cx.debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is drawn"))
    };
    let zoom = |app: &Entity<GitTurtle>, cx: &mut VisualTestContext, zoom: f32| {
        app.update(cx, |app, cx| {
            app.set_image_zoom(zoom);
            cx.notify();
        });
        draw(cx);
    };
    // Where the sides' names and open controls are drawn, and whether the
    // zooms are labelled.
    let place = |cx: &mut VisualTestContext| {
        (
            [
                "image-side-name-0",
                "image-side-name-1",
                "image-system-preview-0",
                "image-system-preview-1",
            ]
            .map(|selector| bounds(selector, cx)),
            cx.debug_bounds("image-zooms").is_some(),
        )
    };
    let slack = px(0.5);
    let named_sizes = [(461., 490.), (461., 980.), (640., 680.), (1480., 980.)];
    let modes = [
        crate::image_compare::Mode::SideBySide,
        crate::image_compare::Mode::Overlay,
        crate::image_compare::Mode::Wipe,
    ];
    // Where each form of the pan was first met side by side: its text
    // size and window width, 490 px tall.
    let mut met = std::collections::BTreeMap::new();
    // Whether the adjustment's line kept only its value at 18 pt.
    let mut value_only = false;
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        // Bisect `image-zooms` labelling and the 3 pan forms in `461..=1461`
        // (SideBySide, zoom = 1.0, height = 490) per text size.
        app.update(cx, |app, cx| {
            app.set_image_mode(crate::image_compare::Mode::SideBySide);
            cx.notify();
        });
        let mut probe_toolbar = |w: u16| -> (bool, u8) {
            cx.simulate_resize(size(px(w as f32), px(490.)));
            zoom(&app, cx, 1.);
            let pan = if cx.debug_bounds("image-pan-arrows").is_some() {
                2
            } else if cx.debug_bounds("image-pan-menu").is_some() {
                1
            } else {
                0
            };
            (cx.debug_bounds("image-zooms").is_some(), pan)
        };
        let (l_lo, p_lo) = probe_toolbar(461);
        let (l_hi, p_hi) = probe_toolbar(1461);
        let mut key_widths = vec![461u16, 1461];
        let push_bound = |t: u16, key_widths: &mut Vec<u16>| {
            key_widths.extend([t.saturating_sub(1).max(461), t, (t + 1).min(1461)]);
        };
        if l_lo != l_hi {
            let (mut lo, mut hi) = (461u16, 1461u16);
            while hi - lo > 1 {
                let mid = lo + (hi - lo) / 2;
                if probe_toolbar(mid).0 == l_lo {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            push_bound(hi, &mut key_widths);
        }
        let mut overlay_widths = std::collections::BTreeSet::from([461u16, 1461]);
        for target_pan in [1u8, 2u8] {
            if p_lo < target_pan && p_hi >= target_pan {
                let (mut lo, mut hi) = (461u16, 1461u16);
                while hi - lo > 1 {
                    let mid = lo + (hi - lo) / 2;
                    if probe_toolbar(mid).1 < target_pan {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                push_bound(hi, &mut key_widths);
                overlay_widths.insert(hi);
            }
        }
        key_widths.sort_unstable();
        key_widths.dedup();
        let mut sizes = named_sizes.to_vec();
        sizes.extend(key_widths.into_iter().map(|width| (width as f32, 490.)));
        // Labelled zooms at a narrower width stay labelled wider.
        let mut labelled = false;
        for &(width, height) in &sizes {
            cx.simulate_resize(size(px(width), px(height)));
            let mut zoom_place = None;
            for mode in modes {
                // Overlaid and wiped, the named windows and key transition widths.
                if mode != crate::image_compare::Mode::SideBySide
                    && height == 490.
                    && !overlay_widths.contains(&(width as u16))
                {
                    continue;
                }
                app.update(cx, |app, cx| {
                    app.set_image_mode(mode);
                    cx.notify();
                });
                zoom(&app, cx, 0.);
                let at = format!("{text} pt in {width} × {height}, {mode:?}");
                let fit = place(cx);
                if mode == crate::image_compare::Mode::SideBySide && height == 490. {
                    assert!(
                        fit.1 || !labelled,
                        "{at}: the zooms, labelled narrower, stay labelled"
                    );
                    labelled = fit.1;
                }
                for scale in [0.5, 1., 2.] {
                    zoom(&app, cx, scale);
                    let at = format!("{at} at {scale}");
                    assert_eq!(
                        place(cx),
                        fit,
                        "{at}: the names, the open controls and the zooms' form stay as Fit draws them"
                    );
                    let content = bounds("preview-content", cx);
                    let zooms = cx
                        .debug_bounds("image-zooms")
                        .or_else(|| cx.debug_bounds("image-zoom-menu"))
                        .expect("the zooms");
                    // The zooms keep one place in every mode.
                    let here = (zooms.left(), zooms.top());
                    let first = *zoom_place.get_or_insert(here);
                    assert!(
                        (first.0 - here.0).abs() <= slack && (first.1 - here.1).abs() <= slack,
                        "{at}: the zooms {zooms:?} keep their place {first:?} across modes"
                    );
                    // Overlaid or wiped, the adjustment lies in the column.
                    if let Some(adjust) = cx.debug_bounds("image-adjust") {
                        assert!(
                            holds_with_ring(content, adjust),
                            "{at}: the adjustment {adjust:?} lies in the preview {content:?}"
                        );
                    }
                    // Its line is read as its whole line, labelled or
                    // its value alone, which once read only "50%".
                    if mode != crate::image_compare::Mode::SideBySide {
                        let whole = if mode == crate::image_compare::Mode::Wipe {
                            "Before width · 50%"
                        } else {
                            "After opacity · 50%"
                        };
                        let node = written::get("image-adjust-line")
                            .expect("the adjustment's line is drawn")
                            .node;
                        assert_eq!(
                            (node.role(), node.value()),
                            (gpui::accesskit::Role::Label, Some(whole)),
                            "{at}: the adjustment's line is read as its whole line"
                        );
                        let labelled = cx.update(|window, _| {
                            line_widths(&[(whole, appearance::ui_text(11.))], window)
                        });
                        let line = bounds("image-adjust-line", cx);
                        value_only |= text == 18 && line.size.width < labelled / 2.;
                    }
                    let name = COMPACT_LABELS
                        .with(|labels| labels.borrow().get("image-zoom-menu").cloned())
                        .filter(|_| !fit.1);
                    let in_menu = name
                        .as_deref()
                        .is_some_and(|name| name.starts_with("Zoom and pan: "));
                    let forms = [
                        ("arrows", cx.debug_bounds("image-pan-arrows")),
                        ("menu", cx.debug_bounds("image-pan-menu")),
                    ];
                    let drawn: Vec<_> = forms
                        .iter()
                        .filter_map(|(form, pan)| pan.map(|pan| (*form, pan)))
                        .collect();
                    let form = match drawn.as_slice() {
                        [(form, pan)] => {
                            assert!(!in_menu, "{at}: the zoom menu {name:?} keeps only zooms");
                            assert!(
                                (pan.top() - zooms.top()).abs() <= slack
                                    && pan.left() >= zooms.right() - slack,
                                "{at}: the pan's {form} {pan:?} follow the zooms {zooms:?} on their row"
                            );
                            assert!(
                                holds_with_ring(content, *pan),
                                "{at}: the pan's {form} {pan:?} lie in the preview {content:?}"
                            );
                            *form
                        }
                        [] => {
                            assert!(
                                in_menu,
                                "{at}: with neither arrows nor a Pan menu, the zoom menu {name:?} holds the pan"
                            );
                            "zoom menu"
                        }
                        _ => panic!("{at}: one form of the pan, not {drawn:?}"),
                    };
                    if mode == crate::image_compare::Mode::SideBySide && height == 490. {
                        met.entry(form).or_insert((text, width));
                    }
                }
                if (text, width, height) == (18, 461., 490.) {
                    let content = bounds("preview-content", cx);
                    for control in &fit.0[2..] {
                        assert!(
                            control.bottom() <= content.bottom() + slack,
                            "{at}: the open control {control:?} lies whole in the preview {content:?}"
                        );
                    }
                }
            }
        }
    }
    assert_eq!(
        met.keys().copied().collect::<Vec<_>>(),
        ["arrows", "menu", "zoom menu"],
        "the walk meets every form of the pan"
    );
    assert!(
        value_only,
        "the walk meets the adjustment's line as its value alone at 18 pt"
    );
    // Overlaid or wiped, at every amount, the zooms, the pan and the
    // adjustment keep one form and one place: measured at the amount
    // shown, "100%" once took a row from "50%".
    for (text, width) in [(13, 501.), (13, 781.), (18, 941.), (18, 1461.)] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(490.)));
        let mut first = None;
        for mode in [
            crate::image_compare::Mode::Overlay,
            crate::image_compare::Mode::Wipe,
        ] {
            for amount in [0., 0.5, 1.] {
                app.update(cx, |app, cx| {
                    app.set_image_mode(mode);
                    app.set_image_amount(amount);
                    cx.notify();
                });
                zoom(&app, cx, 1.);
                let shown = [
                    "image-zooms",
                    "image-zoom-menu",
                    "image-pan-arrows",
                    "image-pan-menu",
                    "image-adjust",
                    "image-side-caption-0",
                ]
                .map(|selector| cx.debug_bounds(selector).map(|bounds| bounds.size.width));
                let at = format!("{text} pt in {width} × 490, {mode:?} at {amount}");
                assert_eq!(
                    *first.get_or_insert(shown),
                    shown,
                    "{at}: the zooms, the pan, the adjustment and the captions keep their forms"
                );
            }
        }
    }
    app.update(cx, |app, cx| {
        app.set_image_mode(crate::image_compare::Mode::SideBySide);
        cx.notify();
    });

    // Each form moves the images as its arrow does: Pan right shows more
    // of the right. At the images' start Pan left and Pan up cannot move
    // them, so they are unavailable, and Pan left becomes available once
    // the images have moved right.
    let moved = |app: &Entity<GitTurtle>, cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| app.image_pan())
    };
    let room = || crate::image_compare::PAN_ROOM.get();
    // Which drawn arrows answer a pointer over them: an available one
    // lifts with the hover fill, and an unavailable one, disabled, stays
    // flat.
    let lifts = |cx: &mut VisualTestContext| {
        ["pan-left", "pan-right", "pan-up", "pan-down"].map(|arrow| {
            let center = bounds(arrow, cx).center();
            cx.simulate_mouse_move(center, None, Modifiers::default());
            draw(cx);
            let lifted = !painted_fills(cx, arrow).is_empty();
            cx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::default());
            draw(cx);
            lifted
        })
    };
    let (text, width) = met["arrows"];
    cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
    cx.simulate_resize(size(px(width), px(490.)));
    zoom(&app, cx, 1.);
    draw(cx);
    assert_eq!(
        room(),
        [false, true, false, true],
        "left and up are unavailable"
    );
    assert_eq!(
        lifts(cx),
        [false, true, false, true],
        "the drawn Pan left and Pan up are disabled"
    );
    let arrow = bounds("pan-right", cx);
    cx.simulate_click(arrow.center(), Modifiers::default());
    draw(cx);
    assert_eq!(moved(&app, cx), [-80., 0.], "the arrow pans right");
    assert_eq!(room(), [true, true, false, true], "left is available again");
    assert_eq!(
        lifts(cx),
        [true, true, false, true],
        "the drawn Pan left is available again"
    );
    // In the menus Pan left, unavailable, is passed over.
    for (form, menu, presses) in [
        ("menu", "image-pan-menu", "down enter"),
        (
            "zoom menu",
            "image-zoom-menu",
            "down down down down down enter",
        ),
    ] {
        let (text, width) = met[form];
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(490.)));
        zoom(&app, cx, 1.);
        draw(cx);
        let control = bounds(menu, cx);
        cx.simulate_click(control.center(), Modifiers::default());
        draw(cx);
        cx.simulate_keystrokes(presses);
        draw(cx);
        assert_eq!(
            moved(&app, cx),
            [-80., 0.],
            "{text} pt in {width} × 490: {menu}'s Pan right pans right"
        );
        assert_eq!(app.read_with(cx, |app, _| app.zoom), 1., "the zoom stays");
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The line saying why a click on an image side's Open in default app
/// opened nothing takes its own room beneath its side's caption, in the
/// column's flow: laid over the image, a refusal in a 461 × 490 window,
/// where the image had 27 px at 13 pt and none at 18 pt, painted over both
/// of the comparison's notes and ran past the column. In that window and
/// in a taller and a wider one, at 13 and 18 pt, the line lies beneath
/// After's caption and inside the room the captions leave, neither side's
/// name moves, the image starts below the line, and each note lies below
/// it inside the column or, where that room holds no line for it, has
/// left, its words kept in the image's accessible description. Where the
/// room holds them, the line shows at least two of its lines.
#[cfg(target_os = "linux")]
#[gpui::test]
async fn a_refused_open_takes_its_own_room_and_covers_no_note(cx: &mut TestAppContext) {
    use crate::system_preview::tests::{latest_note, png, queue, seen_as_svg};
    let input = file_commits(&[("add", &[("polyglot.png", &png(Some(b"after")))])]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    cx.update(|_, cx| appearance::ThemeChoice::Midnight.apply(None, cx));
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    let bounds = |selector: &'static str, cx: &mut VisualTestContext| {
        cx.debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is drawn"))
    };
    let refusal = "The desktop would open this copy as an SVG document (image/svg+xml) rather than as a PNG image, so nothing was opened.";
    let slack = px(0.5);
    for (text, width, height) in [
        (13, 461., 490.),
        (18, 461., 490.),
        (13, 461., 980.),
        (18, 461., 980.),
        (13, 640., 680.),
    ] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        let at = format!("{text} pt in {width} × {height}");
        let names = ["image-side-name-0", "image-side-name-1"].map(|name| bounds(name, cx));
        queue(Err(seen_as_svg("a PNG image")));
        let control = bounds("image-system-preview-1", cx);
        cx.simulate_click(control.center(), Modifiers::default());
        cx.run_until_parked();
        draw(cx);
        draw(cx);
        assert_eq!(
            cx.read(latest_note),
            Some((format!("Could not open After. {refusal}"), true)),
            "{at}"
        );
        assert_eq!(
            ["image-side-name-0", "image-side-name-1"].map(|name| bounds(name, cx)),
            names,
            "{at}: neither side's name moves"
        );
        let column = bounds("preview-content", cx);
        let caption = bounds("image-side-caption-1", cx);
        let room = bounds("image-stage-room", cx);
        let band = bounds("image-side-note-1", cx);
        let line = bounds("image-system-preview-1/note", cx);
        assert!(
            band.top() >= caption.bottom() - slack
                && band.left() >= caption.left() - slack
                && band.right() <= caption.right() + slack,
            "{at}: the line's band {band:?} lies beneath After's caption {caption:?}"
        );
        assert!(
            band.bottom() <= room.bottom() + slack && line.bottom() <= room.bottom() + slack,
            "{at}: the line {line:?} keeps to the room {room:?} beneath the captions"
        );
        let image = bounds("image-canvas-area", cx);
        assert!(
            image.top() >= band.bottom() - slack,
            "{at}: the image {image:?} starts below the line's band {band:?}"
        );
        let mut drawn = 0;
        for note in ["image-source-scale", "image-interaction-guidance"] {
            let Some(note) = cx.debug_bounds(note) else {
                continue;
            };
            drawn += 1;
            assert!(
                note.top() >= band.bottom() - slack,
                "{at}: the note {note:?} lies below the line's band {band:?}"
            );
            assert!(
                note.top() >= column.top() - slack
                    && note.bottom() <= column.bottom() + slack
                    && note.left() >= column.left() - slack
                    && note.right() <= column.right() + slack,
                "{at}: the note {note:?} lies inside the column {column:?}"
            );
        }
        if drawn == 0 {
            let description = COMPACT_LABELS
                .with(|labels| labels.borrow().get("image-canvas-area").cloned())
                .unwrap_or_default();
            assert!(
                description.contains("100% =")
                    && description.contains("An absent or unavailable side"),
                "{at}: the notes' words stay in the image's description: {description:?}"
            );
        }
        let line_height = cx.update(|window, _| {
            window
                .text_style()
                .line_height
                .to_pixels(appearance::ui_text(11.).into(), window.rem_size())
        });
        if room.size.height >= line_height * 6. {
            assert!(
                line.size.height >= line_height * 2. - slack,
                "{at}: the line {line:?} shows at least two of its lines"
            );
        }
    }
}

/// The polyglot refusal the launcher reports when GIO types a PNG copy
/// as SVG (`system_preview::launch`'s tests pin its words).
#[cfg(target_os = "linux")]
const SVG_REFUSAL: &str = "The desktop would open this copy as an SVG document (image/svg+xml) rather than as a PNG image, so nothing was opened.";

/// When a click on a changed image's Open in default app opens nothing,
/// the band beneath that side's caption says why in a short line that
/// leads with the reason ("Seen as an SVG document, so not opened"), on
/// its own side: its surface spans After's half, where it once spanned
/// both halves while its text wrapped in After's. It shows every line
/// where the image keeps its usable minimum beneath it and otherwise
/// two, so the image stays in view: in a 461 × 490 window the band once
/// took the whole room beneath the captions, showing "Could not / open
/// After." at 18 pt, while the image was hidden. The test fonts' wider
/// glyphs reproduce that room at 13 pt in 461 × 632, where the line now
/// takes two lines above an image that keeps its minimum (461 × 640 gave
/// that room while the header's profile picker was 36 px tall; at 28 px
/// the wrapped header gives the page 8 px more, where every line shows
/// above the image's minimum). At every size checked the band ends at a
/// whole line, and a band of more than two lines leaves the image its
/// minimum.
#[cfg(target_os = "linux")]
#[gpui::test]
async fn a_refusal_band_leads_with_its_reason_on_its_own_side(cx: &mut TestAppContext) {
    use crate::system_preview::tests::{latest_note, png};
    let (before, after) = (png(Some(b"before")), png(Some(b"after")));
    let input = file_commits(&[
        ("add", &[("image.png", &before)]),
        ("change", &[("image.png", &after)]),
    ]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    cx.update(|_, cx| appearance::ThemeChoice::Midnight.apply(None, cx));
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    let slack = px(0.5);
    let surface =
        cx.update(|_, cx| gpui_kit::Background::from(gpui_kit::Hsla::from(rgb(palette(cx).panel))));
    for size in [
        (13, 461., 632.),
        (13, 461., 980.),
        (18, 461., 980.),
        (13, 640., 680.),
        (13, 1480., 980.),
        (18, 1480., 980.),
    ] {
        let at = format!("{} pt in {} × {}", size.0, size.1, size.2);
        let refused = refused(
            cx,
            crate::system_preview::tests::seen_as_svg("a PNG image"),
            size,
        );
        assert_eq!(
            cx.read(latest_note),
            Some((format!("Could not open After. {SVG_REFUSAL}"), true)),
            "{at}: the whole answer stays the line's"
        );
        let RefusedBand {
            caption,
            band,
            line,
            image,
            room,
            line_height,
            lines,
        } = refused;
        assert!(
            (lines - lines.round()).abs() * line_height <= slack && lines.round() >= 1.,
            "{at}: the line {line:?} ends at a whole line of {line_height:?}"
        );
        assert!(
            line.bottom() <= band.bottom() + slack && band.bottom() <= room.bottom() + slack,
            "{at}: the line {line:?} lies whole in its band {band:?} inside the room {room:?}"
        );
        let image = image.unwrap_or_else(|| panic!("{at}: the image stays in view"));
        let minimum = cx.update(|_, _| appearance::ui_size(96.));
        assert!(
            image.size.height >= px(1.) && image.top() >= band.bottom() - slack,
            "{at}: the image {image:?} stays in view below the band {band:?}"
        );
        if lines.round() > 2. {
            assert!(
                image.size.height >= minimum - slack,
                "{at}: a band of {lines} lines leaves the image {image:?} its minimum"
            );
        }
        if size == (13, 461., 632.) {
            assert_eq!(lines.round(), 2., "{at}: two lines of the reason");
            assert!(
                image.size.height >= minimum - slack,
                "{at}: the image {image:?} keeps its minimum beneath them"
            );
        }
        // The band's surface lies in After's half alone.
        let painted = cx.update(|window, _| {
            let scale = window.scale_factor();
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| quad.background == surface)
                .map(|quad| {
                    Bounds::from_corners(
                        point(
                            px(quad.bounds.left().as_f32() / scale),
                            px(quad.bounds.top().as_f32() / scale),
                        ),
                        point(
                            px(quad.bounds.right().as_f32() / scale),
                            px(quad.bounds.bottom().as_f32() / scale),
                        ),
                    )
                })
                .filter(|quad| {
                    quad.top() < band.bottom() - slack && quad.bottom() > band.top() + slack
                })
                .collect::<Vec<_>>()
        });
        assert!(!painted.is_empty(), "{at}: the band has its surface");
        for quad in painted.iter().filter(|quad| {
            quad.left() >= room.left() - slack && quad.right() <= room.right() + slack
        }) {
            assert!(
                quad.left() >= caption.left() - slack && quad.right() <= caption.right() + slack,
                "{at}: the band's surface {quad:?} spans After's half {caption:?} alone"
            );
        }
        // The next showing starts without the line.
        app.update(cx, |app, cx| {
            app.preview_showing = crate::system_preview::Showing::next();
            cx.notify();
        });
        draw(cx);
    }
}

/// A band ends at a whole line: at 13 pt in a 640 × 680 window the
/// scaled 100 px it was capped at cut its last line ("nothing was
/// opened.") through its glyphs. A short line longer than that, naming
/// the longest type a sniffer's answer is shown as, where the image
/// keeps its minimum beneath it, now shows every line, whole, and at
/// 13 pt in 461 × 640, where it would not, two whole lines.
#[cfg(target_os = "linux")]
#[gpui::test]
async fn a_refusal_band_ends_at_a_whole_line(cx: &mut TestAppContext) {
    use crate::system_preview::tests::png;
    let (before, after) = (png(Some(b"before")), png(Some(b"after")));
    let input = file_commits(&[
        ("add", &[("image.png", &before)]),
        ("change", &[("image.png", &after)]),
    ]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    cx.update(|_, cx| appearance::ThemeChoice::Midnight.apply(None, cx));
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    let slack = px(0.5);
    let seen =
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document.glossary+xml.part";
    let long = || {
        crate::system_preview::NotOpened::Failed(crate::system_preview::Failure::new(
            crate::system_preview::Category::SeenAs(seen.into()),
            format!(
                "xdg-open would open this copy as {seen} rather than as a PNG image, so nothing was opened; the desktop portal (xdg-desktop-portal) opens it by its type."
            ),
        ))
    };
    for (size, shown) in [((13, 640., 680.), None), ((13, 461., 640.), Some(2.))] {
        let at = format!("{} pt in {} × {}", size.0, size.1, size.2);
        let RefusedBand {
            band,
            line,
            image,
            line_height,
            lines,
            ..
        } = refused(cx, long(), size);
        assert!(
            (lines - lines.round()).abs() * line_height <= slack,
            "{at}: the line {line:?} ends at a whole line of {line_height:?}"
        );
        assert!(
            line.bottom() <= band.bottom() + slack,
            "{at}: the line {line:?} lies whole in its band {band:?}"
        );
        let image = image.unwrap_or_else(|| panic!("{at}: the image stays in view"));
        let minimum = cx.update(|_, _| appearance::ui_size(96.));
        match shown {
            None => assert!(
                line.size.height > appearance::ui_size(100.) && image.size.height >= minimum,
                "{at}: every line {line:?} shows above an image {image:?} that keeps its minimum"
            ),
            Some(two) => assert_eq!(lines.round(), two, "{at}: two whole lines"),
        }
        app.update(cx, |app, cx| {
            app.preview_showing = crate::system_preview::Showing::next();
            cx.notify();
        });
        draw(cx);
    }
}

/// Beneath a refusal's band the image is drawn only where it has at least
/// a pixel of room, and where it has less the band reaches the column's
/// foot with no rule of its own: once a 1 × 0.5 px sliver of the image
/// lay between the band's rule and the footer's at 13 pt, and at 18 pt
/// the two rules made one 2 px rule. There Compare's footer has given
/// its room to the band, so the rule beneath the band is the status
/// bar's, and the footer's words are the band's accessible description:
/// they were once left only on the image, which was not drawn, so its
/// status, modes and object IDs were on no drawn node. There the band
/// is a group named "Comparison details", for what is drawn, where it
/// was named for the undrawn images. Its line keeps one ID path on both
/// sides of the image's last pixel: the band gained an ID'd group only
/// where the image was not drawn, so its alert's accessibility node, which
/// GPUI derives from the path, changed there and could be announced
/// again at every resize across it. So does the node holding the line,
/// the band's group: the group took its role only there, and GPUI writes
/// a node only for an element with a role, so the alert, the same node,
/// moved from a node around the comparison to the new group, whose added
/// child a screen reader can take for a new line. Walked in half-pixel
/// steps through the heights of a 461 px window where the band's foot
/// meets the image's last pixels, at 13 and 18 pt.
#[cfg(target_os = "linux")]
#[gpui::test]
async fn a_refusal_band_leaves_no_image_sliver_or_second_rule(cx: &mut TestAppContext) {
    use crate::system_preview::tests::{png, queue, seen_as_svg};
    let (before, after) = (png(Some(b"before")), png(Some(b"after")));
    let input = file_commits(&[
        ("add", &[("image.png", &before)]),
        ("change", &[("image.png", &after)]),
    ]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    cx.update(|_, cx| appearance::ThemeChoice::Midnight.apply(None, cx));
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    let bounds = |selector: &'static str, cx: &mut VisualTestContext| {
        cx.debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is drawn"))
    };
    let slack = px(0.5);
    let surface =
        cx.update(|_, cx| gpui_kit::Background::from(gpui_kit::Hsla::from(rgb(palette(cx).panel))));
    for (text, heights) in [(13, 295..=320), (18, 405..=470)] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(461.), px(980.)));
        draw(cx);
        queue(Err(seen_as_svg("a PNG image")));
        let control = bounds("image-system-preview-1", cx);
        cx.simulate_click(control.center(), Modifiers::default());
        cx.run_until_parked();
        let (mut drawn, mut left) = (false, false);
        // The ID path the line saying why is drawn at, which GPUI derives
        // its alert's accessibility node from, and the node holding that
        // node, with its role, on each side of the image's last pixel.
        let mut paths = std::collections::BTreeSet::new();
        let mut parents = std::collections::BTreeSet::new();
        for half_pixels in heights.step_by(1).map(|h| h * 2) {
            for height in [half_pixels as f32 / 2., (half_pixels + 1) as f32 / 2.] {
                // What this frame's drawn nodes record, and nothing else.
                COMPACT_LABELS.with(|labels| {
                    let mut labels = labels.borrow_mut();
                    labels.remove("image-canvas-area");
                    labels.remove("image-open-notes");
                    labels.remove("image-open-notes-name");
                });
                cx.simulate_resize(size(px(461.), px(height)));
                draw(cx);
                crate::native_accessibility::written::forget();
                draw(cx);
                let at = format!("{text} pt in 461 × {height}");
                let band = bounds("image-side-note-1", cx);
                let description =
                    COMPACT_LABELS.with(|labels| labels.borrow().get("image-canvas-area").cloned());
                // The band's half as painted: its surface, then any rule,
                // which GPUI paints as a quad of its own over the half.
                let (painted, rule) = cx.update(|window, _| {
                    let scale = window.scale_factor();
                    let over_band = |quad: &&gpui_kit::Quad| {
                        (quad.bounds.left().as_f32() / scale - band.left().as_f32()).abs() < 0.5
                            && (quad.bounds.top().as_f32() / scale - band.top().as_f32()).abs()
                                < 0.5
                    };
                    let quads = window.painted_quads();
                    (
                        quads
                            .iter()
                            .filter(over_band)
                            .any(|quad| quad.background == surface),
                        quads
                            .iter()
                            .filter(over_band)
                            .map(|quad| quad.border_widths.bottom.as_f32())
                            .fold(0., f32::max),
                    )
                });
                assert!(painted, "{at}: the band's half {band:?} has its surface");
                let path =
                    crate::native_accessibility::written::node_path("image-system-preview-1/note")
                        .unwrap_or_else(|| panic!("{at}: the line is drawn"));
                // The path ends in the line's own ID.
                let line = path.rsplit('.').next().unwrap_or_default().to_owned();
                let alert = crate::native_accessibility::written::get(&line)
                    .unwrap_or_else(|| panic!("{at}: the line {line} is a node"));
                assert_eq!(
                    alert.node.role(),
                    gpui::accesskit::Role::Alert,
                    "{at}: the line is an alert"
                );
                let parent = alert.parent.map(|parent| {
                    let role = crate::native_accessibility::written::get(&parent)
                        .map(|written| written.node.role());
                    (parent, role)
                });
                parents.insert(format!("{parent:?}"));
                paths.insert(path);
                match cx.debug_bounds("image-canvas-area") {
                    Some(image) => {
                        drawn = true;
                        assert!(
                            image.size.height >= px(1.) - px(0.01),
                            "{at}: no sliver of the image {image:?}"
                        );
                        assert!(rule > 0., "{at}: the band's rule parts it from the image");
                        // Where the footer gave way to the image, the
                        // image, drawn, keeps its words.
                        if cx.debug_bounds("compare-footer").is_none() {
                            let description = description.unwrap_or_default();
                            assert!(
                                description.contains("Modified") && description.contains("100644"),
                                "{at}: the footer's words are the drawn image's description: {description:?}"
                            );
                        }
                    }
                    None => {
                        left = true;
                        // The footer gave its room to the band, which
                        // keeps its words, and no undrawn image records
                        // a description.
                        assert!(
                            cx.debug_bounds("compare-footer").is_none(),
                            "{at}: the footer gave way to the band"
                        );
                        assert_eq!(
                            description, None,
                            "{at}: only a drawn image records a description"
                        );
                        let kept = COMPACT_LABELS
                            .with(|labels| labels.borrow().get("image-open-notes").cloned())
                            .unwrap_or_default();
                        assert!(
                            kept.contains("Modified") && kept.contains("100644"),
                            "{at}: the footer's words are the drawn band's description: {kept:?}"
                        );
                        assert_eq!(
                            COMPACT_LABELS.with(|labels| labels
                                .borrow()
                                .get("image-open-notes-name")
                                .cloned()),
                            Some("Comparison details".into()),
                            "{at}: the band is named for what is drawn, not the undrawn images"
                        );
                        assert_eq!(rule, 0., "{at}: no second rule above the status bar's");
                        let foot = bounds("preview-content", cx).bottom();
                        assert!(
                            (band.bottom() - foot).abs() <= slack,
                            "{at}: the band {band:?} reaches the column's foot {foot:?}"
                        );
                    }
                }
            }
        }
        assert!(
            drawn && left,
            "{text} pt: the walk crosses the image's last pixel"
        );
        assert_eq!(
            paths.len(),
            1,
            "{text} pt: the line keeps one accessibility node, so it is not announced again, across the image's last pixel: {paths:?}"
        );
        assert_eq!(
            parents.into_iter().collect::<Vec<_>>(),
            [format!(
                "{:?}",
                Some((
                    "image-open-notes".to_owned(),
                    Some(gpui::accesskit::Role::Group)
                ))
            )],
            "{text} pt: the band's group holds the line on both sides of the image's last pixel, so it is not added to a new node there"
        );
        app.update(cx, |app, cx| {
            app.preview_showing = crate::system_preview::Showing::next();
            cx.notify();
        });
        draw(cx);
    }
}

/// A changed image's notes beneath it, the scale notice and the
/// interaction guidance, wrap to a second line where the column leaves the
/// image its usable minimum beneath them: at 13 pt in a 640 × 680 window
/// each read one line ending in an ellipsis above an image 270 px tall.
/// There each takes two lines, inside the column and below the image,
/// which keeps its scaled 96 px, and both sides' names keep their shared
/// top. In a 461 × 490 window, at 13 and 18 pt, and in a 640 × 490 one,
/// Compare's footer gives way first, its line kept in the image's
/// accessible description; where one line each would still leave the
/// image less than its minimum, the notes leave too and the image takes
/// the whole room beneath the captions, their words kept in that
/// description.
#[cfg(target_os = "linux")]
#[gpui::test]
async fn image_notes_take_two_lines_where_the_image_keeps_its_room(cx: &mut TestAppContext) {
    use crate::system_preview::tests::png;
    let (before, after) = (png(Some(b"before")), png(Some(b"after")));
    let input = file_commits(&[
        ("add", &[("image.png", &before)]),
        ("change", &[("image.png", &after)]),
    ]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    cx.update(|_, cx| appearance::ThemeChoice::Midnight.apply(None, cx));
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    let bounds = |selector: &'static str, cx: &mut VisualTestContext| {
        cx.debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is drawn"))
    };
    let notes = ["image-source-scale", "image-interaction-guidance"];
    let slack = px(0.5);

    // One line each where the whole note fits, in a full window.
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    cx.simulate_resize(size(px(1480.), px(980.)));
    draw(cx);
    let one_line = notes.map(|note| bounds(note, cx).size.height);

    cx.simulate_resize(size(px(640.), px(680.)));
    draw(cx);
    draw(cx);
    let at = "13 pt in 640 × 680";
    let column = bounds("preview-content", cx);
    let image = bounds("image-canvas-area", cx);
    let line = cx.update(|window, _| {
        window
            .text_style()
            .line_height
            .to_pixels(appearance::ui_text(10.).into(), window.rem_size())
    });
    for (note, one_line) in notes.into_iter().zip(one_line) {
        let drawn = bounds(note, cx);
        assert!(
            (drawn.size.height - (one_line + line)).abs() <= slack,
            "{at}: {note} {drawn:?} takes two lines, one line {one_line:?} and another {line:?}"
        );
        assert!(
            drawn.top() >= image.bottom() - slack
                && drawn.bottom() <= column.bottom() + slack
                && drawn.left() >= column.left() - slack
                && drawn.right() <= column.right() + slack,
            "{at}: {note} {drawn:?} lies below the image {image:?} inside the column {column:?}"
        );
    }
    assert!(
        image.size.height >= appearance::ui_size(96.) - slack,
        "{at}: the image {image:?} keeps its usable minimum"
    );
    let names = ["image-side-name-0", "image-side-name-1"].map(|name| bounds(name, cx));
    assert!(
        (names[0].top() - names[1].top()).abs() <= slack,
        "{at}: the side names share their top: {names:?}"
    );

    // Whether the walk met notes that stay in the footer's room and
    // notes that leave the image their room.
    let (mut stayed, mut left) = (false, false);
    for (text, width) in [(13, 461.), (18, 461.), (13, 640.)] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        COMPACT_LABELS.with(|labels| labels.borrow_mut().remove("image-canvas-area"));
        cx.simulate_resize(size(px(width), px(490.)));
        draw(cx);
        let at = format!("{text} pt in {width} × 490");
        let footer = cx.debug_bounds("compare-footer");
        let description = COMPACT_LABELS
            .with(|labels| labels.borrow().get("image-canvas-area").cloned())
            .unwrap_or_default();
        if footer.is_none() {
            assert!(
                description.contains("Modified") && description.contains("100644"),
                "{at}: the footer's words stay in the image's description: {description:?}"
            );
        }
        let (room, image) = (
            bounds("image-stage-room", cx),
            bounds("image-canvas-area", cx),
        );
        if cx.debug_bounds(notes[0]).is_some() {
            // The notes stay beneath an image that keeps its minimum, in
            // the footer's room where it gave way.
            for note in notes {
                let drawn = bounds(note, cx);
                assert!(
                    drawn.top() >= image.bottom() - slack
                        && drawn.bottom() <= room.bottom() + slack,
                    "{at}: {note} {drawn:?} lies below the image {image:?} in the room {room:?}"
                );
            }
            assert!(
                image.size.height >= appearance::ui_size(96.) - slack,
                "{at}: the image {image:?} keeps its usable minimum beneath the notes"
            );
            stayed = true;
            continue;
        }
        left = true;
        for note in notes {
            assert!(cx.debug_bounds(note).is_none(), "{at}: {note} has left");
        }
        assert!(
            footer.is_none(),
            "{at}: the notes leave only after the footer"
        );
        assert!(
            (room.size.height - image.size.height).abs() <= slack,
            "{at}: the image {image:?} takes the room {room:?} beneath the captions"
        );
        assert!(
            description.contains("100% =") && description.contains("Linked zoom and pan"),
            "{at}: the notes' words stay in the image's description: {description:?}"
        );
    }
    assert!(
        stayed && left,
        "the walk meets notes that stay ({stayed}) and notes that leave ({left})"
    );
}

/// The words of an image's notes always reach a drawn node: the accessible
/// description of the image where it is drawn, of a click's band where
/// only that is, and otherwise of the captions. Where the room beneath the
/// toolbar was shorter than the captions and no click had been answered,
/// the image had no pixel, Compare's footer stayed, having nothing to give
/// its room to, and the notes, a line each, left: their words went into a
/// description no drawn node carried. There the captions, a group in
/// every layout, are named "Comparison details" and described by them.
/// Walked down a 461 px window, at 13 and 18 pt, through the heights where
/// the image loses its last pixel and on to where the captions leave the
/// preview.
#[cfg(target_os = "linux")]
#[gpui::test]
async fn an_image_s_notes_reach_a_drawn_node_whatever_the_room(cx: &mut TestAppContext) {
    use crate::native_accessibility::written;
    use crate::system_preview::tests::png;
    let (before, after) = (png(Some(b"before")), png(Some(b"after")));
    let input = file_commits(&[
        ("add", &[("image.png", &before)]),
        ("change", &[("image.png", &after)]),
    ]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    let notes = ["image-source-scale", "image-interaction-guidance"];
    // Each node that can keep the notes' words, by element ID.
    let keepers = ["image-canvases", "image-open-notes", "image-captions"];
    let mut met = std::collections::BTreeSet::new();
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        // Bisect the 3 monotonic thresholds (captions shown, image shown,
        // notes drawn) in `200..=980` and sample ±1 px / ±4 px around each.
        let mut probe_state = |h: u16| -> u8 {
            cx.simulate_resize(size(px(461.), px(h as f32)));
            draw(cx);
            let shown = cx
                .debug_bounds("image-side-caption-0")
                .zip(cx.debug_bounds("preview-content"))
                .is_some_and(|(caption, column)| caption.top() < column.bottom());
            if !shown {
                0
            } else if notes.iter().any(|note| cx.debug_bounds(note).is_some()) {
                3
            } else if cx.debug_bounds("image-canvas-area").is_some() {
                2
            } else {
                1
            }
        };
        let mut heights = vec![200u16, 980];
        let s_lo = probe_state(200);
        let s_hi = probe_state(980);
        for threshold in [1u8, 2, 3] {
            if s_lo < threshold && s_hi >= threshold {
                let (mut lo, mut hi) = (200u16, 980u16);
                while hi - lo > 1 {
                    let mid = lo + (hi - lo) / 2;
                    if probe_state(mid) < threshold {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                heights.extend([lo.saturating_sub(4).max(200), lo, hi, (hi + 4).min(980)]);
            }
        }
        heights.sort_unstable();
        heights.dedup();
        // Down to the height where the toolbar leaves the captions no
        // room in the preview, which then draws nothing beneath it.
        for height in heights.into_iter().rev() {
            cx.simulate_resize(size(px(461.), px(height as f32)));
            draw(cx);
            written::forget();
            draw(cx);
            let at = format!("{text} pt in 461 × {height}");
            let shown = cx
                .debug_bounds("image-side-caption-0")
                .zip(cx.debug_bounds("preview-content"))
                .is_some_and(|(caption, column)| caption.top() < column.bottom());
            if !shown {
                met.insert((text, "the captions leave the preview"));
                break;
            }
            let drawn = notes.map(|note| cx.debug_bounds(note).is_some());
            if drawn.contains(&true) {
                assert_eq!(drawn, [true; 2], "{at}: the notes stay or leave together");
                met.insert((text, "notes drawn"));
                continue;
            }
            let keeping: Vec<(&str, Option<String>)> = keepers
                .into_iter()
                .filter_map(|id| {
                    let node = written::get(id)?.node;
                    let description = node.description()?;
                    (description.contains("100% =") && description.contains("Linked zoom and pan"))
                        .then(|| (id, node.label().map(str::to_owned)))
                })
                .collect();
            let keeper = if cx.debug_bounds("image-canvas-area").is_some() {
                met.insert((text, "the image keeps them"));
                ("image-canvases", Some("Before and After images".to_owned()))
            } else {
                met.insert((text, "the captions keep them"));
                ("image-captions", Some("Comparison details".to_owned()))
            };
            assert_eq!(
                keeping,
                vec![keeper],
                "{at}: one drawn node, named for what is drawn, keeps the notes' words"
            );
        }
    }
    let walk = [
        "notes drawn",
        "the image keeps them",
        "the captions keep them",
        "the captions leave the preview",
    ];
    for text in [13, 18] {
        for step in walk {
            assert!(
                met.contains(&(text, step)),
                "{text} pt: the walk meets {step:?}"
            );
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Compare's footer gives way to the image's captions where they alone do
/// not fit above it, and the captions keep its words. It stayed wherever
/// giving way drew no pixel of the image, and ran past the preview's foot
/// there: at 18 pt in a 461 × 490 window, zoomed, it was drawn wholly
/// beneath the preview's 454 px foot, at 456 to 489, beneath captions
/// the clip cut. Down a 461 px window at 13 and 18 pt, to the height where
/// the captions leave the preview, a drawn footer lies whole in the
/// preview beneath both captions, and where it has given way with neither
/// the image nor a click's band drawn, the captions' group is described by
/// its line. The walk meets a drawn footer, one that gave way to the
/// image, and one that gave way to the captions alone.
#[cfg(target_os = "linux")]
#[gpui::test]
async fn compare_s_footer_gives_way_to_the_image_captions(cx: &mut TestAppContext) {
    use crate::native_accessibility::written;
    use crate::system_preview::tests::png;
    let (before, after) = (png(Some(b"before")), png(Some(b"after")));
    let input = file_commits(&[
        ("add", &[("image.png", &before)]),
        ("change", &[("image.png", &after)]),
    ]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    let slack = px(0.5);
    let mut met = std::collections::BTreeSet::new();
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        let mut probe_state = |h: u16| -> u8 {
            cx.simulate_resize(size(px(461.), px(h as f32)));
            draw(cx);
            let content = cx.debug_bounds("preview-content").expect("the preview");
            let caption0 = cx
                .debug_bounds("image-side-caption-0")
                .expect("both captions");
            if caption0.top() >= content.bottom() {
                0
            } else if cx.debug_bounds("compare-footer").is_some() {
                3
            } else if cx.debug_bounds("image-canvas-area").is_some() {
                2
            } else {
                1
            }
        };
        let mut heights = vec![200u16, 980];
        let s_lo = probe_state(200);
        let s_hi = probe_state(980);
        for threshold in [1u8, 2, 3] {
            if s_lo < threshold && s_hi >= threshold {
                let (mut lo, mut hi) = (200u16, 980u16);
                while hi - lo > 1 {
                    let mid = lo + (hi - lo) / 2;
                    if probe_state(mid) < threshold {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                heights.extend([lo.saturating_sub(3).max(200), lo, hi, (hi + 3).min(980)]);
            }
        }
        heights.sort_unstable();
        heights.dedup();
        for height in heights.into_iter().rev() {
            cx.simulate_resize(size(px(461.), px(height as f32)));
            draw(cx);
            written::forget();
            draw(cx);
            let at = format!("{text} pt in 461 × {height}");
            let content = cx.debug_bounds("preview-content").expect("the preview");
            let captions = [0, 1].map(|index| {
                cx.debug_bounds(format!("image-side-caption-{index}").leak())
                    .expect("both captions")
            });
            if captions[0].top() >= content.bottom() {
                break;
            }
            let image = cx.debug_bounds("image-canvas-area");
            match cx.debug_bounds("compare-footer") {
                Some(footer) => {
                    met.insert((text, "drawn"));
                    assert!(
                        footer.bottom() <= content.bottom() + slack
                            && captions
                                .iter()
                                .all(|caption| footer.top() >= caption.bottom() - slack),
                        "{at}: the footer {footer:?} lies whole in the preview {content:?} beneath the captions {captions:?}"
                    );
                }
                None if image.is_some() => {
                    met.insert((text, "gave way to the image"));
                }
                None => {
                    met.insert((text, "gave way to the captions"));
                    let description = written::get("image-captions")
                        .and_then(|written| written.node.description().map(str::to_owned))
                        .unwrap_or_default();
                    assert!(
                        description.contains("Modified") && description.contains("100644"),
                        "{at}: the captions keep the footer's words: {description:?}"
                    );
                }
            }
        }
    }
    for text in [13, 18] {
        for step in ["drawn", "gave way to the image", "gave way to the captions"] {
            assert!(
                met.contains(&(text, step)),
                "{text} pt: the walk meets a footer {step}"
            );
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A changed image's captions give way before the image beneath them, as
/// labels give way before content: each side's dimensions stay beneath
/// its name only where the image keeps its usable minimum, a scaled
/// 96 px, below the captions, and otherwise leave, their words staying in
/// the name's accessible name and tooltip. In a 461 × 490 window, before
/// any click, the image had 83 px at 13 pt and 60 at 18 pt beneath a
/// line of dimensions (two at 18 pt). Compare's footer, a label line, then
/// gives way too, its words staying in the image's accessible
/// description: at 18 pt in that window the toolbar and the names left the
/// image about 109 px above the footer's 33, under its scaled 133 px
/// minimum. The test fonts' glyphs are wider than the interface font's,
/// so in a 461 px window the toolbar's menus take two rows, the second
/// holding both sides' controls, and that room falls at 461 × 490 at
/// 13 pt and 461 × 530 at 18 pt (461 × 560 and 461 × 590 while the
/// controls sat below their names): there the image now keeps its scaled
/// minimum. At every height of a 461 px window from 490 to 980, the
/// dimensions and the footer are drawn only above an image that keeps
/// it; the dimensions leave before the footer, the footer before the
/// notes beneath the image, and only where the image would keep less
/// with it and the notes on a line each; and neither side's name moves
/// when they leave. A full window keeps them.
#[cfg(target_os = "linux")]
#[gpui::test]
async fn image_dimensions_give_way_before_the_image(cx: &mut TestAppContext) {
    use crate::system_preview::tests::png;
    let (before, after) = (png(Some(b"before")), png(Some(b"after")));
    let input = file_commits(&[
        ("add", &[("image.png", &before)]),
        ("change", &[("image.png", &after)]),
    ]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    cx.update(|_, cx| appearance::ThemeChoice::Midnight.apply(None, cx));
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    let bounds = |selector: &'static str, cx: &mut VisualTestContext| {
        cx.debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is drawn"))
    };
    let slack = px(0.5);
    let details = ["image-side-details-0", "image-side-details-1"];
    let names = ["image-side-name-0", "image-side-name-1"];
    let notes = ["image-source-scale", "image-interaction-guidance"];
    let mut gave_way = [false; 2];
    let mut footer_gave_way = [false; 2];
    let mut notes_left = [false; 2];
    let mut notes_in_its_room = [false; 2];
    for (index, text) in [13, 18].into_iter().enumerate() {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        let minimum = cx.update(|_, _| appearance::ui_size(96.));
        // A note on one line: its line and its `py_1` either side.
        let notes_one = cx.update(|window, _| {
            (window
                .text_style()
                .line_height
                .to_pixels(appearance::ui_text(10.).into(), window.rem_size())
                + window.rem_size() * 0.5)
                * 2.
        });
        // Bisect the 3 thresholds (`notes`, `footer`, `details`) in `490..=980`.
        let mut probe_flags = |h: u16| -> (bool, bool, bool) {
            cx.simulate_resize(size(px(461.), px(h as f32)));
            draw(cx);
            (
                cx.debug_bounds(notes[0]).is_some(),
                cx.debug_bounds("compare-footer").is_some(),
                cx.debug_bounds(details[0]).is_some(),
            )
        };
        let f_lo = probe_flags(490);
        let f_hi = probe_flags(980);
        let mut heights = vec![490u16, 980];
        let mut t_notes = None;
        let mut t_footer = None;
        for kind in 0..3 {
            let get = |f: (bool, bool, bool)| match kind {
                0 => f.0,
                1 => f.1,
                _ => f.2,
            };
            if get(f_lo) != get(f_hi) {
                let (mut lo, mut hi) = (490u16, 980u16);
                while hi - lo > 1 {
                    let mid = lo + (hi - lo) / 2;
                    if get(probe_flags(mid)) == get(f_lo) {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                if kind == 0 {
                    t_notes = Some(hi);
                } else if kind == 1 {
                    t_footer = Some(lo);
                }
                heights.extend([lo.saturating_sub(2).max(490), lo, hi, (hi + 2).min(980)]);
            }
        }
        if let (Some(tn), Some(tf)) = (t_notes, t_footer)
            && tn < tf
        {
            heights.push((tn + tf) / 2);
        }
        heights.sort_unstable();
        heights.dedup();
        for height in heights {
            cx.simulate_resize(size(px(461.), px(height as f32)));
            draw(cx);
            let at = format!("{text} pt in 461 × {height}");
            let image = bounds("image-canvas-area", cx);
            let drawn = details.map(|selector| cx.debug_bounds(selector).is_some());
            assert_eq!(drawn[0], drawn[1], "{at}: both sides keep or leave them");
            if drawn[0] {
                assert!(
                    image.size.height >= minimum - slack,
                    "{at}: the dimensions stay only above an image {image:?} that keeps its minimum"
                );
            } else {
                gave_way[index] = true;
            }
            // The notes beneath the image, on however many lines they
            // take, and what both take on one line each.
            let shown = notes.map(|note| cx.debug_bounds(note));
            assert_eq!(
                shown[0].is_some(),
                shown[1].is_some(),
                "{at}: both notes stay or leave"
            );
            let noted: Pixels = shown.iter().flatten().map(|note| note.size.height).sum();
            if shown[0].is_none() {
                notes_left[index] = true;
                assert!(
                    cx.debug_bounds("compare-footer").is_none(),
                    "{at}: the notes leave only after the footer"
                );
            }
            match cx.debug_bounds("compare-footer") {
                Some(footer) => assert!(
                    image.size.height >= minimum - slack,
                    "{at}: the footer {footer:?} stays only beneath an image {image:?} that keeps its minimum"
                ),
                None => {
                    footer_gave_way[index] = true;
                    notes_in_its_room[index] |= shown[0].is_some();
                    assert!(!drawn[0], "{at}: the footer leaves after the dimensions");
                    let footer = cx.update(|window, _| {
                        window.pixel_snap(appearance::ui_size(COMPARE_FOOTER_HEIGHT))
                    });
                    assert!(
                        image.size.height + noted - footer - notes_one < minimum - slack,
                        "{at}: the footer leaves only where the image {image:?} would keep less than its minimum with it and the notes on a line each"
                    );
                }
            }
        }
        // Where the test fonts reproduce the 461 × 490 window's room, the
        // image keeps at least 96 px (the scaled minimum at 13 pt), and
        // the names stay where they were with the dimensions beneath them.
        let tall = if text == 13 { 560. } else { 590. };
        cx.simulate_resize(size(px(461.), px(980.)));
        draw(cx);
        let kept = names.map(|name| bounds(name, cx).top() - bounds("preview-content", cx).top());
        COMPACT_LABELS.with(|labels| labels.borrow_mut().remove("image-canvas-area"));
        cx.simulate_resize(size(px(461.), px(tall)));
        draw(cx);
        let at = format!("{text} pt in 461 × {tall}");
        let image = bounds("image-canvas-area", cx);
        assert!(
            image.size.height >= minimum - slack,
            "{at}: the image {image:?} keeps its minimum {minimum:?}"
        );
        for detail in details {
            assert!(cx.debug_bounds(detail).is_none(), "{at}: {detail} gave way");
        }
        let footer = cx.debug_bounds("compare-footer");
        assert!(
            text == 13 || footer.is_none(),
            "{at}: the footer {footer:?} gave way to the image"
        );
        if footer.is_none() {
            let description = COMPACT_LABELS
                .with(|labels| labels.borrow().get("image-canvas-area").cloned())
                .unwrap_or_default();
            assert!(
                description.contains("Modified") && description.contains("100644"),
                "{at}: the footer's words stay in the image's description: {description:?}"
            );
        }
        assert_eq!(
            names.map(|name| bounds(name, cx).top() - bounds("preview-content", cx).top()),
            kept,
            "{at}: neither name moves"
        );
    }
    assert_eq!(
        gave_way, [true; 2],
        "the narrow window's dimensions give way"
    );
    assert_eq!(
        footer_gave_way, [true; 2],
        "the narrow window's footer gives way"
    );
    assert_eq!(notes_left, [true; 2], "the narrow window's notes leave");
    assert_eq!(
        notes_in_its_room, [true; 2],
        "the notes stay in the room the footer gave way"
    );
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(1480.), px(980.)));
        draw(cx);
        for detail in details {
            assert!(
                cx.debug_bounds(detail).is_some(),
                "{text} pt in 1480 × 980: {detail} stays"
            );
        }
        assert!(
            cx.debug_bounds("compare-footer").is_some(),
            "{text} pt in 1480 × 980: the footer stays"
        );
    }
}

/// What an assistive technology reaches of an image side's caption and
/// of its reason in the image's room, through AccessKit's filter and, on
/// Linux, the AT-SPI adapter: each name with its role. Each node stands
/// where it was drawn, among them the image's node where it carries the
/// words that gave way.
#[cfg(target_os = "linux")]
fn image_sides_read(
    cx: &mut VisualTestContext,
    at: &str,
    sides: &[usize],
) -> Vec<(gpui::accesskit::Role, String)> {
    use crate::native_accessibility::{reachable, written};
    use gpui::accesskit::Role;
    written::forget();
    draw(cx);
    let mut tree = written::Assembly::default();
    for &side in sides {
        tree = tree.written(&format!("image-side-description-{side}"), None);
    }
    tree = tree.written("image-canvases", None);
    for &side in sides {
        tree = tree.written(&format!("image-side-empty-{side}"), None);
    }
    let viewport = cx.update(|window, _| window.viewport_size());
    let scale = f64::from(cx.update(|window, _| window.scale_factor()));
    let update = tree.tree(
        gpui::accesskit::Rect {
            x0: 0.,
            y0: 0.,
            x1: f64::from(f32::from(viewport.width)) * scale,
            y1: f64::from(f32::from(viewport.height)) * scale,
        },
        None,
    );
    let mut filtered: Vec<(Role, String)> = reachable(update.clone())
        .into_iter()
        .filter(|node| node.role != Role::Window)
        .filter_map(|node| Some((node.role, node.name?)))
        .collect();
    #[cfg(target_os = "linux")]
    {
        use crate::native_accessibility::atspi_state_tests::reached;
        let mut served: Vec<String> = reached(update)
            .into_iter()
            .map(|node| node.name)
            .filter(|name| !name.is_empty())
            .collect();
        let mut names: Vec<String> = filtered.iter().map(|(_, name)| name.clone()).collect();
        served.sort();
        names.sort();
        assert_eq!(
            served, names,
            "{at}: the AT-SPI adapter reads what the filter does"
        );
    }
    filtered.sort_by(|a, b| a.1.cmp(&b.1));
    filtered
}

/// A side without an image says so whatever the room: an added image's
/// Before reads "No image on this side" and, on a second line, "The file
/// was added" (joined by " · " where its room holds one line; it once
/// read the first line alone, the cause unsaid), and a side whose image could
/// not be shown reads why, which can be a long error. Once each side's
/// dimensions gave way to the image, that line went with them, beneath
/// the name where it stood, so in a 461 × 490 window at 13 pt Before said
/// nothing on screen though a 640 × 680 one still drew it.
///
/// Side by side, and across a source image's room, it stands where the
/// side's image would be, in that side's room of the image's area, inside
/// the preview, at 13 and 18 pt in 461 × 490 and 640 × 680 windows: whole
/// where two lines ending between words hold it, and otherwise on two,
/// or the one its room holds, the last ending in an ellipsis with the
/// whole line in its tooltip; it takes one line where two fit only for
/// the word its second line would start with, not for a later word that
/// does not fit beside the ellipsis (the check once accepted any such
/// word, so a one-line cut of the JPX reason passed). It
/// is static text read by its whole line, once: the caption neither
/// draws it nor repeats it in the name's accessible name, and where the
/// notes have given way the area is named for the images it draws ("After
/// image", or, a source image without one, "Source details"), never for a
/// side without one. That node holds only the images it draws, the line
/// lying over it as its sibling: drawn inside the "After image" node, the
/// line was reached by no screen reader, which presents an image by its
/// name alone.
///
/// Overlaid, where Before has no room of its own, it stays beneath
/// Before's name, inside the preview: whole where After's dimensions
/// stay, and on one line ending in an ellipsis where they give way, a
/// reason of two lines joined there by " · " as an absent side's are
/// (it was drawn unjoined), with the whole line in the name's tooltip
/// and accessible name where that cuts it. A long reason of about a hundred characters once wrapped to
/// five lines at 18 pt in a 461 × 490 window and ran past the footer and
/// the preview's clip. After's dimensions give way only where that frees
/// room: beside a one-line reason as tall as they are, they stay.
#[cfg(target_os = "linux")]
#[gpui::test]
async fn an_image_less_side_says_so_whatever_the_room(cx: &mut TestAppContext) {
    use crate::system_preview::tests::png;
    use gpui::accesskit::Role;
    let input = file_commits(&[("add", &[("polyglot.png", &png(Some(b"after")))])]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    cx.update(|_, cx| appearance::ThemeChoice::Midnight.apply(None, cx));
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    let bounds = |selector: &'static str, cx: &mut VisualTestContext| {
        cx.debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is drawn"))
    };
    // Why Before has no image, with its cause on a second line.
    let absent = "No image on this side\nThe file was added";
    // A reason on one line, beside which After's dimensions stay.
    let short = "Unsupported image format";
    let failure = "Could not read the image: Format error decoding Png: Corrupt deflate stream: invalid distance too far back";
    let slack = px(0.5);
    let sizes = [
        (13, 461., 490.),
        (18, 461., 490.),
        (13, 640., 680.),
        (18, 640., 680.),
        (13, 1061., 490.),
        (18, 1480., 490.),
    ];
    let inside_preview = |part: Bounds<Pixels>, cx: &mut VisualTestContext| {
        let content = bounds("preview-content", cx);
        part.top() >= content.top() - slack
            && part.bottom() <= content.bottom() + slack
            && part.left() >= content.left() - slack
            && part.right() <= content.right() + slack
    };
    // The lines `text` wraps to `width` wide at the captions' size, and
    // one line's height.
    let wraps = |text: &str, width: Pixels, cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            let size = appearance::ui_text(11.);
            (
                crate::image_compare::wrapped_lines(text, size, width, window),
                crate::image_compare::text_line(size, window),
            )
        })
    };
    let caption_text = |caption: &'static str, cx: &mut VisualTestContext| {
        let rem = cx.update(|window, _| window.rem_size());
        bounds(caption, cx).size.width - rem * 1.5
    };
    // Checks side `side`'s reason `text` in its room of the image's
    // area, `half` its half side by side; says whether it was cut.
    let said_in_its_place = |side: usize,
                             text: &str,
                             half: bool,
                             at: &str,
                             cx: &mut VisualTestContext| {
        let (line_id, details_id) = match side {
            0 => ("image-side-empty-0", "image-side-details-0"),
            _ => ("image-side-empty-1", "image-side-details-1"),
        };
        let area = bounds("image-canvas-area", cx);
        let said = bounds(line_id, cx);
        let (left, right) = match (half, side) {
            (false, _) => (area.left(), area.right()),
            (true, 0) => (area.left(), area.center().x),
            (true, _) => (area.center().x, area.right()),
        };
        assert!(
            said.left() >= left - slack
                && said.right() <= right + slack
                && said.top() >= area.top() - slack
                && said.bottom() <= area.bottom() + slack
                && inside_preview(said, cx),
            "{at}: the line {said:?} stands in its side's room of the image's area {area:?}, inside the preview"
        );
        let rem = cx.update(|window, _| window.rem_size());
        // Its room, less its padding, which the drawn line can pass by
        // its snapping to a device pixel.
        let room = ((right - left) - rem * 1.5).max(said.size.width);
        // An absent side draws its two lines where each sentence keeps
        // one line and the room holds both, and otherwise its one short
        // line, whole where that fits: the cause is said either way.
        let (whole_lines, _) = wraps(text, room, cx);
        let brief = (text == absent).then_some("No image: file added");
        let drawn = match brief {
            Some(brief)
                if cx
                    .debug_bounds(format!("image-side-empty-{side}: {brief}").leak())
                    .is_some() =>
            {
                brief
            }
            _ => text,
        };
        assert!(
            cx.debug_bounds(format!("image-side-empty-{side}: {drawn}").leak())
                .is_some(),
            "{at}: the line draws {drawn:?}"
        );
        let (_, line) = wraps(drawn, room, cx);
        let shown = (said.size.height / line).round() as usize;
        assert!(
            (said.size.height - line * shown as f32).abs() <= slack && shown >= 1,
            "{at}: the line {said:?} ends at a whole line of {line:?}"
        );
        // On at most two lines ending between words, the last ending in
        // an ellipsis where they leave words out
        // (`image_compare::render_tests::a_failure_in_the_images_place_takes_two_lines_of_whole_words`).
        let lines = crate::image_compare::IN_PLACE
            .with(|drawn| drawn.borrow()[side].clone())
            .unwrap_or_else(|| panic!("{at}: the side's lines are drawn"))
            .lines;
        assert!(
            shown == lines.len() && shown <= 2,
            "{at}: the line {said:?} draws its lines {lines:?}, two at most"
        );
        let cut = lines.last().is_some_and(|last| last.ends_with('…'));
        let words = |text: &str| {
            text.split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        if cut {
            // Cut only where two lines, or the one its room holds, do
            // not hold it, or sooner where a word no line holds whole,
            // alone on the last line, is cut before its ellipsis
            // ("Unsupported" at 13 pt in a 461 × 490 window), or where
            // a word the second line would start, left out, does not
            // fit beside the ellipsis, which then ends the first line.
            let last = lines.last().map_or("", |last| last.trim_end_matches('…'));
            let word_cut = !last.contains(' ')
                && text
                    .split_whitespace()
                    .any(|word| word != last && word.starts_with(last));
            // Moved to one line only for the word the second line
            // would start with, the first the first line's most words
            // leave out (`image_compare::clamped_lines`): a later word
            // that does not fit beside the ellipsis leaves the second
            // line to the words before it. The reasons cut here are one
            // paragraph each.
            let kept = words(&lines.join(" ")).len();
            let moved = shown == 1
                && cx.update(|window, _| {
                    let weight = window.text_style().font_weight;
                    let width =
                        |line: &str| shaped_width(line, appearance::ui_text(11.), weight, window);
                    let words: Vec<&str> = text.split_whitespace().collect();
                    let mut second = kept;
                    while second < words.len()
                        && width(&words[..=second].join(" ")) <= room - px(1.)
                    {
                        second += 1;
                    }
                    // A word wider than the whole room is cut inside on
                    // the second line ("The JPX is / 32-millio…"), so
                    // only one that fits a line alone moves the cut.
                    words.get(second).is_some_and(|word| {
                        width(word) <= room - px(1.) && width(&format!("{word}…")) > room - px(1.)
                    })
                });
            assert!(
                shown == 2
                    || said.size.height + line > area.size.height - rem + slack
                    || word_cut
                    || moved,
                "{at}: the line {said:?} is cut on {shown} line though {area:?} holds more"
            );
        } else {
            // Uncut, its lines are the words it draws, whole and in
            // order: an absent side's two sentences a line each.
            assert_eq!(
                words(&lines.join(" ")),
                words(drawn),
                "{at}: the lines {lines:?} draw {drawn:?} whole, in order"
            );
            if brief.is_some() && drawn == text {
                assert_eq!(
                    lines,
                    text.split('\n').collect::<Vec<_>>(),
                    "{at}: its two sentences, a line each, in order"
                );
            }
        }
        if brief.is_some() {
            assert!(!cut, "{at}: {drawn:?} says the cause whole");
            assert!(
                drawn == text
                    || whole_lines > 2
                    || line * whole_lines as f32 > area.size.height - rem + slack,
                "{at}: the short line only where the sentences wrap to {whole_lines} lines or do not fit {area:?}"
            );
        }
        let cut = cut || drawn != text;
        assert!(
            cx.debug_bounds(details_id).is_none(),
            "{at}: the caption does not repeat it"
        );
        let read = crate::native_accessibility::written::get(&format!("image-side-empty-{side}"))
            .unwrap_or_else(|| panic!("{at}: the line is a node"));
        assert_eq!(
            read.node.role(),
            Role::Label,
            "{at}: the line is static text"
        );
        assert_eq!(
            read.node.value(),
            Some(text),
            "{at}: read by its whole line"
        );
        let named =
            crate::native_accessibility::written::get(&format!("image-side-description-{side}"))
                .and_then(|written| written.node.value().map(str::to_owned))
                .unwrap_or_default();
        assert!(
            !named.contains(text),
            "{at}: the name {named:?} leaves out what the line reads"
        );
        cut
    };
    // Side `side`'s line, as the window last drew it, is static text no
    // image holds, and the image's node, where it is one, holds only the
    // images it draws: a screen reader presents an image by its name
    // without reading what it holds, and the vendored AT-SPI mapper
    // exposes it as a plain image, so the line inside it was reached by
    // no one, while the side's name left its words out.
    let no_image_holds = |side: usize, at: &str| {
        use crate::native_accessibility::written;
        let line = format!("image-side-empty-{side}");
        let Some(said) = written::get(&line) else {
            return;
        };
        assert_eq!(
            said.node.role(),
            Role::Label,
            "{at}: the line is static text"
        );
        let holders: Vec<_> = written::ancestors(&line)
            .into_iter()
            .map(|(id, holder)| (id, holder.node.role()))
            .collect();
        assert!(
            holders.iter().all(|(_, role)| *role != Role::Image),
            "{at}: no image holds the line: {holders:?}"
        );
        if written::get("image-canvases").is_some() {
            assert_eq!(
                written::inside("image-canvases"),
                Vec::<String>::new(),
                "{at}: the image's node holds only the images it draws"
            );
        }
    };
    let mut met = std::collections::BTreeSet::new();

    // Side by side and overlaid, with Before saying it has no image and
    // then why its image could not be shown.
    // A reason of two lines, overlaid only: beneath the name, once the
    // dimensions give way, its lines are joined on its one line.
    let two_lines = "Could not read the image\nThe PNG header is damaged";
    // A reason with a word past its second line's first that does not
    // fit beside the ellipsis, side by side only: its second line keeps
    // the words before that word (`image_helper`'s Linux JPX reason).
    let jpx = "This JPX file is not JP2-compatible and is not decoded on Linux";
    for message in [None, Some(short), Some(failure), Some(two_lines), Some(jpx)] {
        edit_image_sides(&app, cx, |side, image| {
            if side == 0 {
                image.message = message.map(str::to_owned);
            }
        });
        let text = message.unwrap_or(absent);
        for overlaid in [false, true] {
            if (message == Some(two_lines) && !overlaid) || (message == Some(jpx) && overlaid) {
                continue;
            }
            app.update(cx, |app, cx| {
                app.set_image_mode(if overlaid {
                    crate::image_compare::Mode::Overlay
                } else {
                    crate::image_compare::Mode::SideBySide
                });
                cx.notify();
            });
            for (font, width, height) in sizes {
                cx.update(|window, cx| appearance::apply_text_sizes(font, 12, window, cx));
                cx.simulate_resize(size(px(width), px(height)));
                draw(cx);
                let mode = if overlaid { "overlaid" } else { "side by side" };
                let at = format!("{mode}, {text:?}, at {font} pt in {width} × {height}");
                if !overlaid {
                    crate::native_accessibility::written::forget();
                    draw(cx);
                    let cut = said_in_its_place(0, text, true, &at, cx);
                    if cx
                        .debug_bounds("image-side-empty-0: No image: file added")
                        .is_some()
                    {
                        met.insert("short in its place");
                    }
                    if cut {
                        met.insert("cut in its place");
                        assert!(
                            shows_tooltip(cx, "image-side-empty-0"),
                            "{at}: a cut line shows its whole line in its tooltip"
                        );
                    }
                    assert!(
                        !shows_tooltip(cx, "image-side-name-0"),
                        "{at}: the name has no tooltip repeating the line"
                    );
                    // Read once, as the line, with the area named for the
                    // one image it draws where the notes gave way.
                    let read = image_sides_read(cx, &at, &[0, 1]);
                    let saying: Vec<_> = read
                        .iter()
                        .filter(|(_, name)| name.contains(text))
                        .collect();
                    assert_eq!(
                        saying,
                        vec![&(Role::Label, text.to_owned())],
                        "{at}: the reason is read once, as its line: {read:?}"
                    );
                    assert!(
                        read.contains(&(Role::Label, "Before".to_owned())),
                        "{at}: Before's name is read: {read:?}"
                    );
                    if let Some((role, _)) = read
                        .iter()
                        .find(|(role, _)| matches!(role, Role::Image | Role::Group))
                    {
                        met.insert("area named");
                        assert!(
                            read.contains(&(*role, "After image".to_owned())),
                            "{at}: the area is named for the image it draws: {read:?}"
                        );
                        assert_eq!(*role, Role::Image, "{at}: the area is an image");
                    }
                    no_image_holds(0, &at);
                    continue;
                }
                let line = bounds("image-side-details-0", cx);
                assert!(
                    inside_preview(line, cx),
                    "{at}: Before's line {line:?} lies in the preview"
                );
                assert!(
                    cx.debug_bounds("image-side-empty-0").is_none(),
                    "{at}: said once"
                );
                let room = caption_text("image-side-caption-0", cx).max(line.size.width);
                // An absent side keeps one line whatever the dimensions,
                // so the caption row never grows for it: its two lines
                // joined where that line holds them, and otherwise its
                // short line.
                let kept = message.is_none().then(|| {
                    let joined = text.replace('\n', " · ");
                    if wraps(&joined, room, cx).0 > 1 {
                        "No image: file added".to_owned()
                    } else {
                        joined
                    }
                });
                let (lines, one) = wraps(kept.as_deref().unwrap_or(text), room, cx);
                let shown = (line.size.height / one).round() as usize;
                if let Some(kept) = &kept {
                    assert!(
                        cx.debug_bounds(format!("image-side-details-0: {kept}").leak())
                            .is_some(),
                        "{at}: Before's caption draws {kept:?}"
                    );
                    assert_eq!(shown, 1, "{at}: Before's line {line:?} is one line");
                    if kept.starts_with("No image:") {
                        met.insert("kept short");
                        assert!(
                            shows_tooltip(cx, "image-side-name-0"),
                            "{at}: the short line's sentences are in the name's tooltip"
                        );
                    } else {
                        met.insert("kept joined");
                    }
                }
                let named = crate::native_accessibility::written::get("image-side-description-0")
                    .and_then(|written| written.node.value().map(str::to_owned));
                assert_eq!(
                    named,
                    Some(format!("Before: {text}")),
                    "{at}: the name reads the reason whole"
                );
                let dimensions = cx.debug_bounds("image-side-details-1").is_some();
                if dimensions {
                    if kept.is_none() {
                        assert_eq!(
                            shown, lines,
                            "{at}: beside the dimensions, Before's line {line:?} is whole"
                        );
                        met.insert("kept whole");
                    }
                } else {
                    assert_eq!(
                        shown, 1,
                        "{at}: with the dimensions given way, Before's line {line:?} takes one line"
                    );
                    if message == Some(two_lines) {
                        met.insert("message joined");
                        let joined = text.replace('\n', " · ");
                        assert!(
                            cx.debug_bounds(format!("image-side-details-0: {joined}").leak())
                                .is_some(),
                            "{at}: Before's reason joins its lines, {joined:?}"
                        );
                        // Whole on that line, it is not cut: the cut is
                        // measured on the line drawn, not on its two.
                        if wraps(&joined, room, cx).0 == 1 {
                            met.insert("message joined whole");
                            assert!(
                                !shows_tooltip(cx, "image-side-name-0"),
                                "{at}: the joined reason, whole, adds no tooltip to the name"
                            );
                        }
                    }
                    // After's dimensions gave way only where that frees
                    // room: drawn, either they or Before's reason would
                    // take more than that one line.
                    let after =
                        crate::native_accessibility::written::get("image-side-description-1")
                            .and_then(|written| written.node.value().map(str::to_owned))
                            .unwrap_or_default();
                    let dimensions = after.strip_prefix("After: ").unwrap_or(&after).to_owned();
                    let (after_lines, _) =
                        wraps(&dimensions, caption_text("image-side-caption-1", cx), cx);
                    assert!(
                        lines.max(after_lines) > 1,
                        "{at}: After's dimensions ({after_lines} lines) gave way beside Before's {lines}-line reason, freeing no room"
                    );
                    met.insert("dimensions gave way");
                    // Its lines joined, as the one line draws them.
                    let joined = wraps(&text.replace('\n', " · "), room, cx).0;
                    if kept.is_none() && joined > 1 {
                        met.insert("kept cut");
                        assert!(
                            shows_tooltip(cx, "image-side-name-0"),
                            "{at}: the cut reason is whole in the name's tooltip"
                        );
                    }
                }
                if message != Some(failure) && lines == 1 && width > 1000. {
                    // Beside a reason on one line, as tall as they are,
                    // giving way would free no room.
                    assert!(
                        dimensions,
                        "{at}: After's dimensions stay where giving way frees nothing"
                    );
                    met.insert("dimensions stay");
                }
            }
        }
    }

    // Where the room holds one line, Before draws its short line, the
    // cause whole, with both sentences in its tooltip and its read.
    edit_image_sides(&app, cx, |side, image| {
        if side == 0 {
            image.message = None;
        }
    });
    app.update(cx, |app, cx| {
        app.set_image_mode(crate::image_compare::Mode::SideBySide);
        cx.notify();
    });
    for (font, width, height) in [(13, 640., 340.), (18, 1061., 400.)] {
        cx.update(|window, cx| appearance::apply_text_sizes(font, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        crate::native_accessibility::written::forget();
        draw(cx);
        let at = format!("one line, at {font} pt in {width} × {height}");
        let said = bounds("image-side-empty-0", cx);
        let line = cx
            .update(|window, _| crate::image_compare::text_line(appearance::ui_text(11.), window));
        assert!(
            (said.size.height - line).abs() <= slack,
            "{at}: the room holds one line: {said:?}"
        );
        assert!(
            said_in_its_place(0, absent, true, &at, cx),
            "{at}: the line stands for both sentences"
        );
        assert!(
            cx.debug_bounds("image-side-empty-0: No image: file added")
                .is_some(),
            "{at}: the short line, whole"
        );
        assert!(
            shows_tooltip(cx, "image-side-empty-0"),
            "{at}: its tooltip keeps both sentences"
        );
        met.insert("one line");
    }

    // A source image says why it could not be shown across its room.
    app.update(cx, |app, cx| {
        app.set_image_mode(crate::image_compare::Mode::SideBySide);
        cx.notify();
    });
    show_source(&app, cx, "polyglot").await;
    for (font, width, height) in sizes {
        cx.update(|window, cx| appearance::apply_text_sizes(font, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        assert!(
            cx.debug_bounds("image-side-empties").is_none(),
            "source at {font} pt in {width} × {height}: with its image, no room says it has none"
        );
    }
    edit_image_sides(&app, cx, |side, image| {
        if side == 1 {
            image.image = None;
            image.render = None;
            image.message = Some(failure.to_owned());
        }
    });
    for (font, width, height) in sizes {
        cx.update(|window, cx| appearance::apply_text_sizes(font, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        crate::native_accessibility::written::forget();
        draw(cx);
        let at = format!("source, {failure:?}, at {font} pt in {width} × {height}");
        if said_in_its_place(1, failure, false, &at, cx) {
            met.insert("source cut");
            assert!(
                shows_tooltip(cx, "image-side-empty-1"),
                "{at}: a cut line shows its whole line in its tooltip"
            );
        }
        let read = image_sides_read(cx, &at, &[1]);
        no_image_holds(1, &at);
        assert!(
            read.contains(&(Role::Label, "Source".to_owned())),
            "{at}: the caption reads its name alone: {read:?}"
        );
        if let Some((role, name)) = read
            .iter()
            .find(|(role, _)| matches!(role, Role::Image | Role::Group))
        {
            met.insert("source area named");
            assert_eq!(
                (role, name.as_str()),
                (&Role::Group, "Source details"),
                "{at}: with no image drawn, the area is not an image: {read:?}"
            );
        }
    }
    assert_eq!(
        met.into_iter().collect::<Vec<_>>(),
        [
            "area named",
            "cut in its place",
            "dimensions gave way",
            "dimensions stay",
            "kept cut",
            "kept joined",
            "kept short",
            "kept whole",
            "message joined",
            "message joined whole",
            "one line",
            "short in its place",
            "source area named",
            "source cut",
        ],
        "the walk meets every case"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// An image comparison chooses what gives way beneath its toolbar (each
/// side's dimensions, a click's band, the image's notes and Compare's
/// footer) from the room it has in the frame it is drawn
/// ([`crate::in_frame`]). Chosen from the room the frame before laid out,
/// the first frame after a resize drew the old choice: the footer stayed
/// beneath an image that had lost its minimum, or left a frame late.
/// Every frame drawn after each resize of a 461 px window between 490 and
/// 980 px tall, at 13 and 18 pt, and after a click's answer arrives,
/// lays the comparison out as the frame it settles in. So does every
/// frame after the window narrows or widens by 40 px between 501 and
/// 1,061 px with the answer's band shown, which wraps the band's line to
/// more or fewer lines and changes the toolbars' groups, and so does
/// every frame of the whole preview, those toolbars included: the band's
/// lines, the open controls' form, the notes' second lines and the
/// toolbars' groups (the path's actions, the modes and the zooms) were
/// chosen from the column's width a frame before, so the first frame
/// after a width change drew the old choice.
#[cfg(target_os = "linux")]
#[gpui::test]
async fn an_image_comparison_is_laid_out_in_the_frame_it_is_drawn(cx: &mut TestAppContext) {
    use crate::system_preview::tests::{png, queue, seen_as_svg};
    let (before, after) = (png(Some(b"before")), png(Some(b"after")));
    let input = file_commits(&[
        ("add", &[("image.png", &before)]),
        ("change", &[("image.png", &after)]),
    ]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    crate::in_frame::probe::watch();
    let mut footer_left = false;
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        // Dynamically discover `footer_t` per text size & platform font.
        let mut probe_footer = |h: u16| -> bool {
            crate::in_frame::probe::take();
            cx.simulate_resize(size(px(461.), px(h as f32)));
            draw(cx);
            let settled = crate::in_frame::probe::take()
                .into_iter()
                .rfind(|frame| frame.region == "image-comparison")
                .expect("image-comparison is drawn");
            let stage = settled.part("image-stage-room").expect("the stage");
            stage.bottom() < settled.bounds.bottom() - px(0.5)
        };
        let fl_490 = probe_footer(490);
        let fl_980 = probe_footer(980);
        let mut key_heights = vec![490u16, 980];
        if fl_490 != fl_980 {
            let (mut lo, mut hi) = (490u16, 980u16);
            while hi - lo > 1 {
                let mid = lo + (hi - lo) / 2;
                if probe_footer(mid) == fl_490 {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            key_heights.extend([lo.saturating_sub(1).max(490), lo, (hi + 20).min(980)]);
        }
        key_heights.sort_unstable();
        key_heights.dedup();
        cx.simulate_resize(size(px(461.), px(980.)));
        draw(cx);
        let heights = key_heights
            .iter()
            .copied()
            .rev()
            .chain(key_heights.iter().copied().skip(1));
        for height in heights {
            let at = format!("{text} pt, resized to 461 × {height}");
            let settled =
                frames_match_their_settled_frame(cx, &at, "image-comparison", None, |cx| {
                    cx.simulate_resize(size(px(461.), px(height as f32)));
                    draw(cx);
                });
            let stage = settled.part("image-stage-room").expect("the stage");
            footer_left |= stage.bottom() >= settled.bounds.bottom() - px(0.5);
        }
        // A click's answer brings its band beneath the captions.
        cx.simulate_resize(size(px(461.), px(560.)));
        draw(cx);
        let at = format!("{text} pt in 461 × 560, answered");
        frames_match_their_settled_frame(
            cx,
            &at,
            "image-comparison",
            Some("image-open-notes"),
            |cx| {
                queue(Err(seen_as_svg("a PNG image")));
                let control = cx
                    .debug_bounds("image-system-preview-1")
                    .expect("After's control");
                cx.simulate_click(control.center(), Modifiers::default());
                cx.run_until_parked();
            },
        );
        // Dynamically discover `band_t` and toolbar group transitions (`group_t1`,
        // `group_t2`) in `501..=1061` per text size & platform font.
        let mut probe_width = |w: u16| -> (Pixels, [bool; 4]) {
            cx.simulate_resize(size(px(w as f32), px(980.)));
            draw(cx);
            let band = cx.debug_bounds("image-open-notes").expect("the band");
            let groups_key = [
                "image-modes",
                "image-mode-menu",
                "image-zooms",
                "image-zoom-menu",
            ]
            .map(|group| cx.debug_bounds(group).is_some());
            (band.size.height, groups_key)
        };
        let (bh_lo, gk_lo) = probe_width(501);
        let (bh_hi, gk_hi) = probe_width(1061);
        let mut key_widths = vec![501u16, 1061];
        if bh_lo != bh_hi {
            let (mut lo, mut hi) = (501u16, 1061u16);
            while hi - lo > 1 {
                let mid = lo + (hi - lo) / 2;
                if probe_width(mid).0 > bh_hi {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            key_widths.extend([lo.saturating_sub(20).max(501), lo, (hi + 20).min(1061)]);
        }
        if gk_lo != gk_hi {
            let mut stack = vec![(501u16, 1061u16, gk_lo, gk_hi)];
            while let Some((lo, hi, g_lo, g_hi)) = stack.pop() {
                if hi - lo <= 1 {
                    key_widths.extend([lo, hi]);
                    continue;
                }
                let mid = lo + (hi - lo) / 2;
                let g_mid = probe_width(mid).1;
                if g_mid != g_hi {
                    stack.push((mid, hi, g_mid, g_hi));
                }
                if g_lo != g_mid {
                    stack.push((lo, mid, g_lo, g_mid));
                }
            }
        }
        key_widths.sort_unstable();
        key_widths.dedup();
        // A width change wraps the band's line to more or fewer lines,
        // labels or icons the open controls and wraps the notes, and
        // changes the toolbars' groups above them: the path's actions,
        // the modes and the zooms. Narrowed and widened, every frame
        // lays the preview and the comparison out as it settles, for the
        // width it is drawn at.
        cx.simulate_resize(size(px(1061.), px(980.)));
        draw(cx);
        let mut band_heights = Vec::new();
        let mut groups = std::collections::BTreeSet::new();
        let widths = key_widths
            .iter()
            .copied()
            .rev()
            .chain(key_widths.iter().copied().skip(1));
        for width in widths {
            let at = format!("{text} pt, answered, resized to {width} × 980");
            let settled = regions_match_their_settled_frames(
                cx,
                &at,
                &["compare-preview", "image-comparison"],
                None,
                |cx| {
                    cx.simulate_resize(size(px(width as f32), px(980.)));
                    draw(cx);
                },
            );
            let preview = &settled[0];
            groups.insert(
                [
                    "image-modes",
                    "image-mode-menu",
                    "image-zooms",
                    "image-zoom-menu",
                ]
                .map(|group| preview.part(group).is_some()),
            );
            let band = settled[1].part("image-open-notes").expect("the band");
            band_heights.push(band.size.height);
        }
        assert!(
            band_heights.windows(2).any(|pair| pair[0] < pair[1])
                && band_heights.windows(2).any(|pair| pair[0] > pair[1]),
            "{text} pt: narrowing wraps the band's line to more lines and widening to fewer: {band_heights:?}"
        );
        assert!(
            groups.len() > 1,
            "{text} pt: the walk changes the toolbar's groups: {groups:?}"
        );
        app.update(cx, |app, cx| {
            app.preview_showing = crate::system_preview::Showing::next();
            cx.notify();
        });
        draw(cx);
    }
    crate::in_frame::probe::stop();
    assert!(footer_left, "the walk meets the footer giving way");
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}
