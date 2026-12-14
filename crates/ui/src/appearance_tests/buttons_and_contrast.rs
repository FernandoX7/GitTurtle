use super::*;
use core::prelude::v1::test;

/// The kit's ghost hover read 1.16:1 the wrong way over a hovered row. The
/// tightest built-in lift is Rosé Pine's 1.078:1 over its canvas, from a
/// hover that is only 1.087:1 on its own panel (DESIGN.md records that limit).
const CONTROL_HOVER_LIFT: f64 = 1.07;

/// Selected surfaces keep 1.15:1 from panels; the tightest pressed lift is
/// Kanagawa Wave's 1.128:1 over a hovered row.
const CONTROL_PRESS_LIFT: f64 = 1.12;

/// The kit's ghost pressed fill differed from its hover by (1, 2, 2). This
/// is the pressed-step readability rule's distance: Sandstone and Porcelain
/// were tuned past it (from 3 and 4 to 8), and Catppuccin Mocha and Nord
/// hold it exactly over their selected rows.
const CONTROL_PRESS_DISTANCE: u32 = custom::PRESSED_STEP;

/// Two Buttons a light palette presses: the kit's secondary (Fetch, Pull,
/// the branch and profile pickers), whose pressed fill is `selected` over
/// its hovered `hover`, and the shared helper, whose layers repeat that
/// step, each on the panel and on `subtle`.
struct PressTargets;

impl gpui::Render for PressTargets {
    fn render(&mut self, _: &mut Window, cx: &mut gpui::Context<Self>) -> impl gpui::IntoElement {
        use gpui_kit::component::button::{Button, ButtonVariants as _};
        use gpui_kit::{InteractiveElement as _, ParentElement as _, div};

        let p = palette(cx);
        div()
            .flex()
            .flex_col()
            .children(
                [("panel", p.panel), ("subtle", p.subtle)].map(|(surface, color)| {
                    div().flex().gap_4().p_4().bg(rgb(color)).children(
                        [("secondary", "Fetch"), ("control", "Options")].map(|(kind, label)| {
                            let button = Button::new(disabled_selector(kind, surface))
                                .debug_selector(move || format!("{kind}-{surface}"))
                                .label(label)
                                .on_click(|_, _, _| {});
                            if kind == "secondary" {
                                button.secondary()
                            } else {
                                button.with_variant(control_button_variant(false))
                            }
                        }),
                    )
                }),
            )
    }
}

/// Braden (`daylight`) and Rosé Pine Dawn press deeper than they hover.
/// Braden's pressed fill had the brightness of its hover and differed by
/// hue, 1.02:1 lighter over its selected row, and Dawn's stood exactly the
/// pressed step, 6 of 255 in one channel, from its hover. Now on each of
/// the six surfaces the shared button's pressed layer reads at least
/// 1.02:1 darker than its hover layer and at least 10 from it, four past
/// the step, and so does the kit's secondary, `selected` over `hover`, as
/// the scene paints both Buttons hovered and held down. Text and secondary
/// text keep 4.75:1 on the darker selected rows.
#[gpui::test]
fn braden_and_rose_pine_dawn_press_deeper_than_they_hover(cx: &mut gpui::TestAppContext) {
    use gpui_kit::{Modifiers, MouseButton, point};

    const DEEPER: f64 = 1.02;
    const STEP: u32 = custom::PRESSED_STEP + 4;
    // How much darker `pressed` reads than `hovered`: below 1 when lighter.
    let deeper =
        |hovered: u32, pressed: u32| (luminance(hovered) + 0.05) / (luminance(pressed) + 0.05);
    let mut failures = Vec::new();
    for choice in [ThemeChoice::Daylight, ThemeChoice::RosePineDawn] {
        let palette = choice.palette();
        let (hover, pressed) = (
            palette.control_fill(palette.hover),
            palette.control_fill(palette.selected),
        );
        let surfaces = [
            palette.canvas,
            palette.panel,
            palette.subtle,
            palette.hover,
            palette.selected,
            palette.row_hover(true),
        ];
        let mut fills = surfaces
            .map(|surface| {
                (
                    composite_color(hover, surface),
                    composite_color(pressed, surface),
                )
            })
            .to_vec();
        fills.push((palette.hover, palette.selected));
        for (hovered, held) in fills {
            let (depth, step) = (deeper(hovered, held), channel_distance(hovered, held));
            if depth < DEEPER || step < STEP {
                failures.push(format!(
                    "{choice:?} pressed {held:06x} under hover {hovered:06x}: {depth:.3}:1, {step} apart"
                ));
            }
        }
        if palette.pressed_step() < STEP {
            failures.push(format!(
                "{choice:?} pressed step {}",
                palette.pressed_step()
            ));
        }
        for row in [palette.selected, palette.row_hover(true)] {
            for (what, color) in [("text", palette.text), ("muted", palette.muted)] {
                let ratio = contrast(color, row);
                if ratio < LABEL_RULE + LABEL_MARGIN {
                    failures.push(format!("{choice:?} {what} on {row:06x} {ratio:.3}:1"));
                }
            }
        }
    }

    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|_, _| PressTargets);
    for choice in [ThemeChoice::Daylight, ThemeChoice::RosePineDawn] {
        cx.update(|window, cx| choice.apply(Some(window), cx));
        let palette = choice.palette();
        for (surface, color) in [("panel", palette.panel), ("subtle", palette.subtle)] {
            for kind in ["secondary", "control"] {
                let selector = disabled_selector(kind, surface);
                let bounds = cx.debug_bounds(selector).expect("the button");
                let painted = |cx: &mut gpui_kit::VisualTestContext| {
                    cx.update(|window, cx| window.draw(cx).clear(cx));
                    let (fills, _) = painted_button(cx, bounds);
                    fills.iter().fold(color, |beneath, fill| {
                        composite(fill.as_solid().expect("a solid fill").to_rgb(), beneath)
                    })
                };
                cx.simulate_mouse_move(bounds.center(), None, Modifiers::default());
                let hovered = painted(cx);
                cx.simulate_mouse_down(bounds.center(), MouseButton::Left, Modifiers::default());
                let held = painted(cx);
                cx.simulate_mouse_up(bounds.center(), MouseButton::Left, Modifiers::default());
                cx.simulate_mouse_move(point(px(-1.), px(-1.)), None, Modifiers::default());
                let (depth, step) = (deeper(hovered, held), channel_distance(hovered, held));
                if hovered == color || depth < DEEPER || step < STEP {
                    failures.push(format!(
                        "{choice:?} {kind} on the {surface}: hovered {hovered:06x}, held {held:06x}, {depth:.3}:1, {step} apart"
                    ));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The Omarchy fitter's rule (`omarchy::palette`'s `HOVER_STEP`) for the
/// built-ins too: a secondary control's hover stays distinguishable from its
/// resting `subtle` fill.
#[test]
fn every_built_in_hover_steps_off_subtle() {
    let short: Vec<_> = ThemeChoice::ALL
        .into_iter()
        .map(|choice| (choice, choice.palette()))
        .map(|(choice, p)| (choice, p.hover, p.subtle, contrast(p.hover, p.subtle)))
        .filter(|(.., ratio)| *ratio < 1.08)
        .collect();
    assert!(
        short.is_empty(),
        "hover too close to subtle: {}",
        short
            .iter()
            .map(|(choice, hover, subtle, ratio)| format!(
                "{choice:?} #{hover:06x} on #{subtle:06x} {ratio:.4}"
            ))
            .collect::<Vec<_>>()
            .join("; ")
    );
}

#[test]
fn shared_button_fills_lift_every_surface_and_keep_the_label_readable() {
    assert_eq!(ThemeChoice::ALL.len(), 20);
    for choice in ThemeChoice::ALL {
        let palette = choice.palette();
        let (hover, pressed) = (
            palette.control_fill(palette.hover),
            palette.control_fill(palette.selected),
        );
        let label = palette.control_label();
        // Only the two palettes whose `text` falls below the rule over a
        // fill move their label; every other palette keeps `text`.
        assert_eq!(
            label == palette.text,
            !matches!(choice, ThemeChoice::KanagawaLotus | ThemeChoice::OneDark),
            "{choice:?} label {label:06x}, text {:06x}",
            palette.text
        );
        for (layer, state) in [(hover, palette.hover), (pressed, palette.selected)] {
            let over_panel = composite_color(layer, palette.panel);
            assert!(
                channel_distance(over_panel, state) <= 1,
                "{choice:?} fill over panel {over_panel:06x}, not {state:06x}"
            );
        }
        // The filled color, and its contrast with the surface when it moves
        // the way hover moves in this theme (0 otherwise).
        let lift = |layer, beneath| {
            let filled = composite_color(layer, beneath);
            let lifted = if choice.is_light() {
                luminance(filled) < luminance(beneath)
            } else {
                luminance(filled) > luminance(beneath)
            };
            let ratio = if lifted {
                contrast(filled, beneath)
            } else {
                0.
            };
            (filled, ratio)
        };
        for (surface, beneath) in [
            ("panel", palette.panel),
            ("subtle", palette.subtle),
            ("canvas", palette.canvas),
            ("hovered row", palette.hover),
            ("selected row", palette.selected),
            ("hovered selected row", palette.row_hover(true)),
        ] {
            let (hovered, ratio) = lift(hover, beneath);
            assert!(
                ratio >= CONTROL_HOVER_LIFT,
                "{choice:?} hover {hovered:06x} over the {surface} {beneath:06x}: {ratio:.4}"
            );
            let (held, ratio) = lift(pressed, beneath);
            assert!(
                ratio >= CONTROL_PRESS_LIFT,
                "{choice:?} pressed {held:06x} over the {surface} {beneath:06x}: {ratio:.4}"
            );
            for (state, filled) in [("hover", hovered), ("pressed", held)] {
                // A moved label clears the rule with the margin as well.
                let ratio = contrast(label, filled);
                let margin = if label == palette.text {
                    0.
                } else {
                    RASTERIZATION_MARGIN
                };
                assert!(
                    ratio >= 4.5 + margin,
                    "{choice:?} label {label:06x} on the {state} fill {filled:06x} over \
                     the {surface}: {ratio:.3}"
                );
            }
            let distance = channel_distance(held, hovered);
            assert!(
                distance >= CONTROL_PRESS_DISTANCE,
                "{choice:?} pressed {held:06x} is {distance} from hover {hovered:06x} \
                 on the {surface}"
            );
        }
    }
}

#[test]
fn selected_shared_button_hover_stays_a_pressed_step_from_rest() {
    for choice in ThemeChoice::ALL {
        let palette = choice.palette();
        // Both fills are opaque, so the step is the same on every surface.
        let (resting, hovered) = (palette.selected, palette.row_hover(true));
        let distance = channel_distance(hovered, resting);
        assert!(
            distance >= CONTROL_PRESS_DISTANCE,
            "{choice:?} selected hover {hovered:06x} is {distance} from {resting:06x}"
        );
        let label = palette.control_label();
        let margin = if label == palette.text {
            0.
        } else {
            RASTERIZATION_MARGIN
        };
        let ratio = contrast(label, hovered);
        assert!(
            ratio >= 4.5 + margin,
            "{choice:?} label {label:06x} on the selected hover {hovered:06x}: {ratio:.3}"
        );
    }
}

/// The ring a focused Button draws, as the palette application installs it,
/// against the same pixel unfocused. Ring and gap lie outside the edge, on
/// the surface beneath, so the Button's fill never reaches them; only an
/// opacity a state sets on the whole Button dims the ring with it.
#[gpui::test]
fn focused_button_ring_clears_the_graphic_rule_on_every_surface_and_state(
    cx: &mut gpui::TestAppContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        let mut failures = Vec::new();
        for choice in ThemeChoice::ALL {
            choice.apply(None, cx);
            let palette = choice.palette();
            let theme = Theme::global(cx);
            let (setting, ring) = (theme.button_focus_ring, theme.colors.ring.to_rgb());
            if setting.width < px(2.) || setting.gap < px(1.) {
                failures.push(format!(
                    "{choice:?} ring {:?} wide, {:?} outside the edge",
                    setting.width, setting.gap
                ));
            }
            // The kit fades no state the helper paints (only a loading
            // Button), so the helper's selected hover is the one to read.
            let selected_hover = control_selected_hover(StyleRefinement::default())
                .opacity
                .unwrap_or(1.);
            let states = [
                ("at rest", 1.),
                ("selected", 1.),
                ("selected and hovered", selected_hover),
                ("hovered", 1.),
                ("pressed", 1.),
                ("disabled", 1.),
            ];
            for (surface, beneath) in [
                ("panel", palette.panel),
                ("subtle", palette.subtle),
                ("canvas", palette.canvas),
                ("hovered row", palette.hover),
                ("selected row", palette.selected),
                ("hovered selected row", palette.row_hover(true)),
            ] {
                let below = states
                    .iter()
                    .filter_map(|&(state, opacity)| {
                        let layer = Rgba {
                            a: ring.a * setting.opacity * opacity,
                            ..ring
                        };
                        let ratio = contrast(composite(layer, beneath), beneath);
                        (ratio < custom::GRAPHIC).then(|| format!("{state} {ratio:.2}:1"))
                    })
                    .collect::<Vec<_>>();
                if !below.is_empty() {
                    failures.push(format!(
                        "{choice:?} on the {surface} {beneath:06x}: {}",
                        below.join(", ")
                    ));
                }
            }
        }
        assert!(
            failures.is_empty(),
            "focused Button ring below {}:1 or not 2 px wide, 1 px outside the edge\n{}",
            custom::GRAPHIC,
            failures.join("\n")
        );
    });
}

/// Every focus ring a kit control draws, a text field's, a checkbox's and
/// a Switch's, read from the frame with the control focused: each quad in
/// the theme's ring colour around it, at the opacity it is painted with,
/// over each surface such a control rests on (the canvas a dialog shows,
/// the panel and `subtle`), reads 3:1 (WCAG 1.4.11), in every built-in
/// palette with More contrast off and on, with the ring the palette's
/// accent. All three draw the Button's ring, 2 px of the full accent 1 px
/// outside their edge, and each must paint a quad of the ring's width:
/// the field's own 1 px accent edge, in the same colour, is not its ring.
/// The field and the checkbox drew the kit's, 3 px at half opacity
/// directly outside it, which read under 3:1 in 16 of the 20 palettes:
/// 2.27:1 on Porcelain's canvas, 2.06:1 on Sandstone's `subtle`.
#[gpui::test]
fn every_palette_draws_kit_focus_rings_at_three_to_one(cx: &mut gpui::TestAppContext) {
    use gpui_kit::component::checkbox::Checkbox;
    use gpui_kit::component::input::{Input, InputState};
    use gpui_kit::component::switch::Switch;
    use gpui_kit::{
        AppContext as _, Bounds, Context, Entity, FocusHandle, Focusable as _,
        InteractiveElement as _, IntoElement, ParentElement as _, Render, ScaledPixels,
        Styled as _, div, point,
    };

    struct Controls {
        field: Entity<InputState>,
        checkbox: FocusHandle,
        switch: FocusHandle,
    }
    impl Render for Controls {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .flex()
                .items_start()
                .gap_8()
                .p_8()
                .child(
                    div()
                        .debug_selector(|| "ring-field".into())
                        .w(px(160.))
                        .child(Input::new(&self.field)),
                )
                .child(
                    div().debug_selector(|| "ring-checkbox".into()).child(
                        Checkbox::new("ring-checkbox")
                            .track_focus(&self.checkbox)
                            .label("Include"),
                    ),
                )
                .child(
                    div()
                        .debug_selector(|| "ring-switch".into())
                        .child(Switch::new("ring-switch").track_focus(&self.switch)),
                )
        }
    }

    cx.update(gpui_kit::init);
    let (view, cx) = cx.add_window_view(|window, cx| Controls {
        field: cx.new(|cx| InputState::new(window, cx)),
        checkbox: cx.focus_handle(),
        switch: cx.focus_handle(),
    });
    let handles = cx.update(|_, cx| {
        let view = view.read(cx);
        [
            ("ring-field", view.field.read(cx).focus_handle(cx)),
            ("ring-checkbox", view.checkbox.clone()),
            ("ring-switch", view.switch.clone()),
        ]
    });
    let mut failures = Vec::new();
    for more in [false, true] {
        for choice in ThemeChoice::ALL {
            cx.update(|window, cx| {
                set_more_contrast(more, cx);
                choice.apply(Some(window), cx);
            });
            for (id, handle) in &handles {
                cx.update(|window, cx| window.focus(handle, cx));
                crate::test_support::draw(cx);
                let control = cx.debug_bounds(id).expect("the control");
                let (applied, ring, width, mut rings) = cx.update(|window, cx| {
                    let scale = window.scale_factor();
                    let logical = |value: ScaledPixels| px(value.as_f32() / scale);
                    let theme = Theme::global(cx);
                    let (ring, width) = (packed(theme.ring), theme.button_focus_ring.width);
                    let rings = window
                        .painted_quads()
                        .into_iter()
                        .filter(|quad| quad.border_widths.top.as_f32() > 0.)
                        .filter(|quad| {
                            packed(quad.border_color) == ring && quad.border_color.a > 0.
                        })
                        .filter(|quad| {
                            let drawn = Bounds::from_corners(
                                point(logical(quad.bounds.left()), logical(quad.bounds.top())),
                                point(logical(quad.bounds.right()), logical(quad.bounds.bottom())),
                            );
                            control.dilate(px(8.)).contains(&drawn.origin)
                        })
                        .map(|quad| (quad.border_color.to_rgb(), logical(quad.border_widths.top)))
                        .collect::<Vec<_>>();
                    (palette(cx), ring, width, rings)
                });
                // GPUI paints a border-only quad once per side.
                rings.dedup();
                if ring != applied.accent {
                    failures.push(format!(
                        "{choice:?} more {more}: ring {ring:06x}, not the accent {:06x}",
                        applied.accent
                    ));
                }
                // The field's own 1 px edge takes the accent too, so a
                // quad in the ring colour alone does not show its ring.
                if !rings
                    .iter()
                    .any(|(_, drawn)| (*drawn - width).abs() < px(0.01))
                {
                    failures.push(format!(
                        "{choice:?} more {more}: {id} draws no {width:?} ring, only {rings:?}"
                    ));
                }
                for (layer, _) in rings {
                    for (surface, beneath) in [
                        ("canvas", applied.canvas),
                        ("panel", applied.panel),
                        ("subtle", applied.subtle),
                    ] {
                        let ratio = contrast(composite(layer, beneath), beneath);
                        if ratio < custom::GRAPHIC {
                            failures.push(format!(
                                "{choice:?} more {more}: {id} at {:.2} on the {surface} \
                                 {beneath:06x}: {ratio:.2}:1",
                                layer.a
                            ));
                        }
                    }
                }
            }
        }
    }
    cx.update(|_, cx| set_more_contrast(false, cx));
    failures.dedup();
    assert!(
        failures.is_empty(),
        "kit focus rings below {}:1\n{}",
        custom::GRAPHIC,
        failures.join("\n")
    );
}

#[gpui::test]
fn palette_application_hands_the_shared_button_its_fills_and_label(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        for choice in ThemeChoice::ALL {
            choice.apply(None, cx);
            let palette = choice.palette();
            let label: Hsla = rgb(palette.control_label()).into();
            let expected = ButtonCustomVariant::new(cx)
                .foreground(label)
                .hover(gpui_rgba(palette.control_fill(palette.hover)).into())
                .active(gpui_rgba(palette.control_fill(palette.selected)).into());
            assert_eq!(
                control_button_variant(false),
                ButtonVariant::Custom(expected),
                "{choice:?}"
            );
            // A selected helper reads the same label on the `selected`
            // surface, through the kit's secondary where the label is `text`,
            // and disabled rests on the secondary's `subtle`.
            match control_button_variant(true) {
                ButtonVariant::Secondary => {
                    let theme = Theme::global(cx);
                    assert_eq!(
                        theme.colors.button_secondary_foreground, label,
                        "{choice:?}"
                    );
                    assert_eq!(
                        theme.tokens.button_secondary_active.color,
                        rgb(palette.selected).into(),
                        "{choice:?}"
                    );
                    assert_eq!(
                        theme.colors.button_secondary,
                        rgb(palette.subtle).into(),
                        "{choice:?}"
                    );
                }
                ButtonVariant::Custom(variant) => {
                    assert!(
                        matches!(choice, ThemeChoice::KanagawaLotus | ThemeChoice::OneDark),
                        "{choice:?} leaves the kit's secondary"
                    );
                    let expected = ButtonCustomVariant::new(cx)
                        .foreground(label)
                        .active(rgb(palette.selected).into())
                        .disabled(rgb(palette.subtle).into());
                    assert_eq!(variant, expected, "{choice:?}");
                }
                variant => panic!("{choice:?} selects with {variant:?}"),
            }
            // Every focused Button draws 2 px of full `ring`, this `accent`,
            // 1 px outside its edge.
            let theme = Theme::global(cx);
            assert_eq!(
                theme.button_focus_ring,
                FocusRing {
                    width: px(2.),
                    gap: px(1.),
                    opacity: 1.,
                },
                "{choice:?}"
            );
            assert_eq!(theme.colors.ring, rgb(palette.accent).into());
            // A hovered selected helper tints its fill and leaves the
            // whole Button, ring included, at full opacity.
            let hovered = control_selected_hover(StyleRefinement::default());
            assert_eq!(
                hovered.background,
                Some(rgb(palette.row_hover(true)).into()),
                "{choice:?}"
            );
            assert_eq!(hovered.opacity, None, "{choice:?}");
        }
    });
}

/// A checked Switch's knob reads on its accent track in every palette:
/// the thumb takes the accent's label colour (`accent_foreground`, the
/// primary Button's) at 3:1 or more, where `text` drew it at 1.0:1 in
/// Omarchy Kanagawa, whose accent is its text colour. An unchecked thumb
/// stays `text` on the `border` track, and a disabled checked Switch fades
/// its accent label with the track. Built-ins and every embedded Omarchy
/// fixture.
#[gpui::test]
fn every_palette_paints_a_checked_switch_knob_that_reads_on_its_track(
    cx: &mut gpui::TestAppContext,
) {
    use gpui_kit::component::Disableable as _;
    use gpui_kit::component::switch::{self, Switch};
    use gpui_kit::{
        Bounds, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
        ScaledPixels, Styled as _, div, point,
    };

    const SWITCHES: [(&str, bool, bool); 3] = [
        ("switch-on", true, false),
        ("switch-off", false, false),
        ("switch-on-disabled", true, true),
    ];
    struct Switches;
    impl Render for Switches {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .flex()
                .gap_4()
                .p_4()
                .children(SWITCHES.map(|(id, checked, disabled)| {
                    div()
                        .debug_selector(move || id.into())
                        .child(Switch::new(id).checked(checked).disabled(disabled))
                }))
        }
    }
    // The fills inside the switch at `id`: its track, then its thumb.
    let painted = |cx: &mut gpui_kit::VisualTestContext, id: &'static str| {
        let switch = cx.debug_bounds(id).expect("the switch");
        cx.update(|window, _| {
            let scale = window.scale_factor();
            let logical = |value: ScaledPixels| px(value.as_f32() / scale);
            let fills = window
                .painted_quads()
                .into_iter()
                .filter(|quad| !quad.background.is_transparent())
                .filter(|quad| {
                    let drawn = Bounds::from_corners(
                        point(logical(quad.bounds.left()), logical(quad.bounds.top())),
                        point(logical(quad.bounds.right()), logical(quad.bounds.bottom())),
                    );
                    switch.dilate(px(1.)).contains(&drawn.origin)
                        && drawn.right() <= switch.right() + px(1.)
                })
                .map(|quad| quad.background)
                .collect::<Vec<_>>();
            let [track, thumb] = fills[..] else {
                panic!("{id} paints a track and a thumb: {fills:?}");
            };
            (track, thumb)
        })
    };
    let fill = |color: u32, faded: bool| {
        let fill = Background::from(Hsla::from(rgb(color)));
        if faded { fill.opacity(0.5) } else { fill }
    };

    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|_, _| Switches);
    let mut failures = Vec::new();
    for (name, palette) in test_palettes() {
        cx.update(|window, cx| palette.apply(palette.is_light(), Some(window), cx));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(
            cx.update(|_, cx| switch::thumb_color(true, cx)),
            Hsla::from(rgb(palette.accent_foreground)),
            "{name}"
        );
        for (id, checked, disabled) in SWITCHES {
            let track = if checked {
                palette.accent
            } else {
                palette.border
            };
            let thumb = if checked {
                palette.accent_foreground
            } else {
                palette.text
            };
            assert_eq!(
                painted(cx, id),
                (fill(track, disabled), fill(thumb, disabled)),
                "{name}: {id}"
            );
        }
        let knob = contrast(palette.accent_foreground, palette.accent);
        if knob < custom::GRAPHIC {
            failures.push(format!("{name} {knob:.2}:1"));
        }
    }
    assert!(
        failures.is_empty(),
        "checked knob below {}:1 on its track: {}",
        custom::GRAPHIC,
        failures.join(", ")
    );
}

/// Every pair of a small label and a surface it sits on that falls below
/// the text rule with its rasterization margin, as `name label on surface
/// ratio`.
fn small_label_failures(name: &str, what: &str, label: u32, surfaces: &[u32]) -> Option<String> {
    let low = surfaces
        .iter()
        .map(|&surface| (surface, contrast(label, surface)))
        .filter(|&(_, ratio)| ratio < LABEL_RULE + LABEL_MARGIN)
        .map(|(surface, ratio)| format!("{surface:06x} {ratio:.2}:1"))
        .collect::<Vec<_>>();
    (!low.is_empty()).then(|| format!("{name} {what} {label:06x} on {}", low.join(", ")))
}

/// A selected sidebar row (repository navigation and the project list)
/// labels itself in `text` at the text rule on the selected and hovered
/// selected rows, where `accent`, fitted only to 3:1, fell to 3.0:1 in
/// Omarchy Solitude; its icon keeps `accent` at 3:1 as a graphic. Unselected
/// rows read on the panel and its hover.
#[test]
fn every_palette_labels_a_selected_sidebar_row_in_readable_text() {
    let mut failures = Vec::new();
    let mut accent_below = false;
    for (name, palette) in test_palettes() {
        for (active, rows) in [
            (true, [palette.selected, palette.row_hover(true)]),
            (false, [palette.panel, palette.hover]),
        ] {
            let (label, icon) = palette.sidebar_row(active);
            for row in rows {
                let (text, graphic) = (contrast(label, row), contrast(icon, row));
                if text < LABEL_RULE || graphic < custom::GRAPHIC {
                    failures.push(format!(
                        "{name} active {active} on {row:06x}: label {text:.2}:1, icon {graphic:.2}:1"
                    ));
                }
                accent_below |= active && contrast(palette.accent, row) < LABEL_RULE;
            }
        }
    }
    assert!(
        accent_below,
        "accent alone would miss the text rule somewhere"
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The Unstaged badge (`modified` on `subtle`) and the Staged and "N
/// staged" badges (`added` on its diff tile) are 10 px labels whose tokens
/// keep only the text rule, and `modified` not even that: 4.1:1 in Omarchy
/// Rose Pine and 3.9:1 in Kanagawa Lotus. Every palette's badge labels
/// clear the rule with the margin, and a token that already does is kept.
#[test]
fn every_palette_fits_staged_and_unstaged_badge_labels() {
    let mut failures = Vec::new();
    let mut moved = 0;
    for (name, palette) in test_palettes() {
        let labels = Labels::fit(palette);
        for (what, token, label, surface) in [
            (
                "unstaged",
                palette.modified,
                labels.unstaged,
                palette.subtle,
            ),
            (
                "staged",
                palette.added,
                labels.added,
                palette.added_background,
            ),
        ] {
            match small_label_failures(&name, what, token, &[surface]) {
                Some(_) => moved += 1,
                None => assert_eq!(label, token, "{name} keeps its {what} color"),
            }
            failures.extend(small_label_failures(&name, what, label, &[surface]));
        }
    }
    assert!(moved > 0, "some palette needs a badge label fitted");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The surfaces a disabled control's label rests on, by name: the page's
/// surfaces and the raised menu surface.
fn disabled_label_surfaces(palette: Palette) -> [(&'static str, u32); 4] {
    [
        ("canvas", palette.canvas),
        ("panel", palette.panel),
        ("subtle", palette.subtle),
        ("menu", palette.raised()),
    ]
}

/// `kind-surface`, the debug selector a test gives a control.
fn disabled_selector(kind: &str, surface: &str) -> &'static str {
    Box::leak(format!("{kind}-{surface}").into_boxed_str())
}

/// Compare's gutter numbers on added and removed lines are code-size text
/// on the diff tiles, in `added` and `removed`, which the palettes fit to
/// the text rule with no room: 4.51:1 and 4.57:1 in Omarchy Flexoki Light,
/// read natively at 4.32:1 and 4.43:1. Every palette's numbers clear the
/// rule with the margin on their tile, keeping a token that already does.
#[test]
fn every_palette_fits_gutter_numbers_on_the_diff_tiles() {
    let mut failures = Vec::new();
    let mut moved = 0;
    for (name, palette) in test_palettes() {
        let labels = Labels::fit(palette);
        for (what, token, label, tile) in [
            (
                "added",
                palette.added,
                labels.added,
                palette.added_background,
            ),
            (
                "removed",
                palette.removed,
                labels.removed,
                palette.removed_background,
            ),
        ] {
            match small_label_failures(&name, what, token, &[tile]) {
                Some(_) => moved += 1,
                None => assert_eq!(label, token, "{name} keeps its {what} color"),
            }
            failures.extend(small_label_failures(&name, what, label, &[tile]));
        }
    }
    assert!(moved > 0, "some palette needs its gutter numbers fitted");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Count chips (the Changes count, the changed-file count and "0 staged")
/// draw their number in `text` on their `hover` fill, fitted with the
/// margin: they drew `muted`, which secondary text keeps at the text rule
/// alone, and 11 px digits read 4.32:1 natively in Omarchy Catppuccin
/// Latte. Every palette's count clears the rule with the margin.
#[test]
fn every_palette_fits_count_chip_numbers() {
    let mut failures = Vec::new();
    for (name, palette) in test_palettes() {
        let count = Labels::fit(palette).count;
        if small_label_failures(&name, "", palette.text, &[palette.hover]).is_none() {
            assert_eq!(count, palette.text, "{name} keeps its text color");
        }
        failures.extend(small_label_failures(
            &name,
            "count",
            count,
            &[palette.hover],
        ));
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Menus, popovers, selects and tooltips float on `Palette::raised`, the
/// lightest page surface, edged by `Palette::raised_edge`: the Linux Menu
/// used to share the panel's color, 1.00:1 against the header it drops
/// from, with a 10% text-colored hairline at 1.12:1 to 1.15:1 in Omarchy
/// Catppuccin Latte, Flexoki Light, Ethereal and Hackerman, and `border`
/// alone would read 1.17:1 on Omarchy Matte Black's raised surface. In
/// every palette the surface is at least as light as each page surface,
/// its edge reads 1.4:1 against the surface and against every page surface
/// beneath it, the canvas included, separators take that edge, text and
/// secondary text clear the text rule on it, and the menu's hover row keeps
/// the hover step off it. An edge fitted to the border rule's 1.3 alone
/// (1.31:1 in Braden, 1.33:1 in Omarchy Everforest) drew 1.21:1 to 1.26:1
/// once antialiased; one that has to move off `border` stops within 0.03
/// above 1.4 on its closest surface, rather than a coarse step past it.
#[gpui::test]
fn every_palette_raises_menus_above_the_page_with_a_border_edge(cx: &mut gpui::TestAppContext) {
    cx.update(gpui_kit::init);
    let mut failures = Vec::new();
    let mut moved = 0;
    for (name, palette) in test_palettes() {
        let (popover, ring, separator, hover) = cx.update(|cx| {
            palette.apply(palette.is_light(), None, cx);
            let theme = Theme::global(cx);
            (
                theme.popover,
                gpui_kit::component::popover_ring(cx),
                gpui_kit::component::menu_separator(cx),
                theme.tokens.accent.color,
            )
        });
        assert_eq!(popover, Hsla::from(rgb(palette.raised())), "{name}");
        assert_eq!(ring, Hsla::from(rgb(palette.raised_edge())), "{name} edge");
        // Separators lie on the menu, where `border` alone read 1.16:1 in
        // Omarchy Matte Black and 1.25:1 in Lumon.
        assert_eq!(separator, ring, "{name} separator");
        // The menu's hover row; the keyboard's cursor takes `list_active`.
        assert_eq!(hover, Hsla::from(rgb(palette.hover)), "{name} hover row");
        let (popover, hover) = (palette.raised(), palette.hover);
        let mut check = |what: &str, ratio: f64, minimum: f64| {
            if ratio < minimum {
                failures.push(format!("{name} {what} {ratio:.3}:1, needs {minimum}"));
            }
        };
        for (page, surface) in [
            ("subtle", palette.subtle),
            ("canvas", palette.canvas),
            ("panel", palette.panel),
        ] {
            // Never darker than a page surface: a ratio of 1 where it is not.
            let lift = if luminance(popover) < luminance(surface) {
                0.
            } else {
                1.
            };
            check(&format!("lift over {page}"), lift, 1.);
            let edge = palette.raised_edge();
            check(&format!("edge on {page}"), contrast(edge, surface), 1.4);
        }
        check(
            "edge on the menu",
            contrast(palette.raised_edge(), popover),
            1.4,
        );
        check(
            "text on the menu",
            contrast(palette.text, popover),
            LABEL_RULE,
        );
        check(
            "muted on the menu",
            contrast(palette.muted, popover),
            LABEL_RULE,
        );
        check("hover row on the menu", contrast(hover, popover), 1.08);
        let edge = palette.raised_edge();
        if edge != palette.border {
            moved += 1;
            let closest = [popover, palette.subtle, palette.canvas, palette.panel]
                .map(|surface| contrast(edge, surface))
                .into_iter()
                .fold(f64::MAX, f64::min);
            if closest > 1.43 {
                failures.push(format!(
                    "{name} edge {edge:06x} {closest:.3}:1 at its closest"
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert!(moved > 0, "some palette's edge moves off its border");
}

/// The surfaces dividers and the edges fitted from them rest on, by name.
fn more_contrast_edge_surfaces(palette: Palette) -> [(&'static str, u32); 4] {
    [
        ("canvas", palette.canvas),
        ("panel", palette.panel),
        ("subtle", palette.subtle),
        ("raised", palette.raised()),
    ]
}

/// More contrast on every palette, Omarchy's on Linux and a custom one
/// with faint tokens among them: secondary text and gutter numbers move
/// toward `text` by the least step of `mix` that reads 7:1 on the
/// resting surfaces and both line tints and 4.5:1 on hover and the
/// hovered selected row, or as `text` reads where that is lower, and
/// reads above `text` on none of them, so they stay apart from `text`
/// wherever `text` reads 7:1 on every resting surface, a hover falling
/// short included, and never pass it; dividers hold 3:1 on the
/// canvas, panel, subtle and raised surfaces, and so do the popup and
/// resting edges fitted from them. Secondary text and gutter numbers are
/// measured on the line tints as adjusted, where a line moved from a
/// changed word it is drawn under
/// (`more_contrast_moves_a_line_its_word_cannot_stand_apart_from`). No
/// other token moves, a token already past its floor keeps its value, so
/// raising the floors of an adjusted palette changes nothing, and where
/// no line tint moves, adjusting twice is adjusting once.
#[test]
fn more_contrast_raises_secondary_text_gutters_and_dividers_alone() {
    let mut failures = Vec::new();
    let mut moved = std::collections::BTreeMap::<&str, usize>::new();
    // Palettes whose `text` misses 7:1 only on a momentary surface.
    let mut hover_short = Vec::new();
    for (name, palette) in more_contrast_palettes() {
        let adjusted = palette.with_more_contrast();
        let surfaces = more_contrast_text_surfaces(adjusted);
        // A step reads where it reaches its floor and reads above `text`
        // on no surface.
        let reads = |color: u32| {
            surfaces.iter().all(|&(_, surface, momentary)| {
                let ratio = contrast(color, surface);
                ratio >= more_contrast_text_floor(palette, surface, momentary)
                    && ratio <= contrast(palette.text, surface)
            })
        };
        let text_short = |momentary: bool| {
            surfaces.iter().any(|&(_, surface, on_hover)| {
                on_hover == momentary && contrast(palette.text, surface) < MORE_CONTRAST_TEXT
            })
        };
        if text_short(true) && !text_short(false) {
            hover_short.push(name.clone());
        }
        for (token, before, after) in [
            ("muted", palette.muted, adjusted.muted),
            ("line_number", palette.line_number, adjusted.line_number),
        ] {
            // Where `text` reads 7:1 on every resting surface, the token
            // reads below it on one of them: it stays secondary.
            let apart = surfaces.iter().any(|&(_, surface, momentary)| {
                !momentary && contrast(after, surface) < contrast(palette.text, surface)
            });
            if !text_short(false) && !apart {
                failures.push(format!(
                    "{name} {token} #{after:06x} reads as text #{:06x} does",
                    palette.text
                ));
            }
            for (surface, color, momentary) in surfaces {
                let (ratio, floor) = (
                    contrast(after, color),
                    more_contrast_text_floor(palette, color, momentary),
                );
                if ratio < floor {
                    failures.push(format!(
                        "{name} {token} #{after:06x} on {surface} {ratio:.3}:1, needs {floor:.3}"
                    ));
                }
            }
            // The least step toward `text` that reads.
            match (0..=256).find(|&step| mix(before, palette.text, step) == after) {
                Some(step) if step == 0 || !reads(mix(before, palette.text, step - 1)) => {}
                step => failures.push(format!(
                    "{name} {token} #{before:06x} -> #{after:06x} is not the least reading \
                     step toward text: {step:?}"
                )),
            }
            if after != before {
                *moved.entry(token).or_default() += 1;
            }
        }
        for (surface, color) in more_contrast_edge_surfaces(palette) {
            for (edge, value) in [
                ("border", adjusted.border),
                ("popup edge", adjusted.raised_edge()),
                ("resting edge", adjusted.resting_edge()),
            ] {
                let ratio = contrast(value, color);
                if ratio < MORE_CONTRAST_EDGE {
                    failures.push(format!(
                        "{name} {edge} #{value:06x} on {surface} {ratio:.3}:1"
                    ));
                }
            }
        }
        let edge_holds = more_contrast_edge_surfaces(palette)
            .iter()
            .all(|&(_, surface)| contrast(palette.border, surface) >= MORE_CONTRAST_EDGE);
        if edge_holds && adjusted.border != palette.border {
            failures.push(format!("{name} border past its floor moved"));
        }
        if adjusted.border != palette.border {
            *moved.entry("border").or_default() += 1;
        }
        let untouched = Palette {
            muted: palette.muted,
            line_number: palette.line_number,
            border: palette.border,
            added_background: palette.added_background,
            removed_background: palette.removed_background,
            ..adjusted
        };
        if untouched != palette {
            failures.push(format!("{name} moved another token: {untouched:x?}"));
        }
        if adjusted.with_raised_floors() != adjusted {
            failures.push(format!(
                "{name} raises its floors again on the adjusted palette"
            ));
        }
        let lines = |palette: Palette| (palette.added_background, palette.removed_background);
        if lines(adjusted) == lines(palette) && adjusted.with_more_contrast() != adjusted {
            failures.push(format!("{name} moves again when adjusted twice"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert!(
        hover_short.iter().any(|name| name == "Tokyo Night"),
        "a palette whose text misses 7:1 only on a hover keeps its secondary text apart: \
         {hover_short:?}"
    );
    // Each adjustment does something somewhere, the faint palette's all three.
    let faint = faint_custom_palette();
    let adjusted = faint.with_more_contrast();
    assert_ne!(adjusted.muted, faint.muted);
    assert_ne!(adjusted.line_number, faint.line_number);
    assert_ne!(adjusted.border, faint.border);
    assert!(moved.values().all(|&count| count > 1), "{moved:?}");
    // Already past every floor, a palette is its own adjustment.
    let strong = Palette {
        muted: faint.text,
        line_number: faint.text,
        border: adjusted.border,
        ..faint
    };
    assert_eq!(strong.with_more_contrast(), strong);
}

/// With More contrast on, what `Palette::apply` installs meets the
/// raised floors in every palette. The `Palette` global is the adjusted
/// palette, and `as_applied` returns it; the kit draws secondary text and
/// gutter numbers from it. Every syntax color and the editor foreground
/// read 7:1, or as `text` reads where that is lower, on the editor
/// background, the active line and both line tints, or stand at `text`'s
/// lightness, where a role's fit stops short of that. The kit's disabled
/// label reads 4.5:1 on every surface a disabled label rests on and on
/// the default Button's disabled fill over each, fainter than the
/// adjusted secondary text there and on the selected row, and at most 75%
/// of its contrast wherever a layer reading 4.5:1 can be. The dividers,
/// the fields' outlines and the popup, dialog and bordered secondary
/// edges hold 3:1 on the surfaces each is fitted for, as the resting edge
/// does, while the disabled edge and the unchecked Switch track's fill
/// and hover keep the chosen palette's values.
#[gpui::test]
fn more_contrast_applies_its_raised_floors_in_every_palette(cx: &mut gpui::TestAppContext) {
    cx.update(gpui_kit::init);
    let mut failures = Vec::new();
    for (name, chosen) in more_contrast_palettes() {
        let (applied, as_applied, theme) = cx.update(|cx| {
            set_more_contrast(true, cx);
            chosen.apply(chosen.is_light(), None, cx);
            (
                palette(cx),
                chosen.as_applied(cx),
                Theme::global(cx).clone(),
            )
        });
        assert_eq!(applied, chosen.with_more_contrast(), "{name} applied");
        assert_eq!(as_applied, applied, "{name} as applied");
        let hsla = |color: u32| Hsla::from(rgb(color));
        assert_eq!(theme.colors.muted_foreground, hsla(applied.muted), "{name}");
        assert_eq!(theme.colors.border, hsla(applied.border), "{name}");
        assert_eq!(theme.colors.input, hsla(applied.border), "{name}");
        let style = &theme.highlight_theme.style;
        assert_eq!(
            style.editor_line_number,
            Some(hsla(applied.line_number)),
            "{name}"
        );
        let line = |color: Option<Hsla>| packed(color.expect("a configured line"));
        let lines = [
            ("editor background", line(style.editor_background)),
            ("active line", line(style.editor_active_line)),
            ("added lines", applied.added_background),
            ("removed lines", applied.removed_background),
        ];
        for (field, color) in editor_text_colors(&theme) {
            let Some(color) = color else { continue };
            for (surface, background) in lines {
                let floor = MORE_CONTRAST_TEXT.min(contrast(applied.text, background));
                let ratio = contrast(color, background);
                // A role short of its floor at `text`'s lightness stopped there
                // (`more_contrast_raises_syntax_in_lightness_keeping_its_hue`).
                if ratio < floor && !at_text_lightness(color, applied.text) {
                    failures.push(format!(
                        "{name} {field} #{color:06x} on {surface} {ratio:.3}:1, needs {floor:.3}"
                    ));
                }
            }
        }
        let dim = theme.disabled_foreground().to_rgb();
        let page = disabled_label_surfaces(applied);
        // The default Button's disabled fill is a fill, the chosen
        // palette's, as the kit derives it from `input_fill_base`.
        let fill = chosen.default_disabled_fill();
        let beneath = page
            .iter()
            .map(|&(surface, color)| (surface.to_owned(), color))
            .chain(page.iter().map(|&(surface, color)| {
                (
                    format!("disabled fill on {surface}"),
                    composite_color(fill, color),
                )
            }));
        for (surface, color) in beneath {
            let (disabled, secondary) = (
                contrast(composite(dim, color), color),
                contrast(applied.muted, color),
            );
            if disabled < MORE_CONTRAST_DISABLED || disabled >= secondary {
                failures.push(format!(
                    "{name} disabled label on {surface} {disabled:.3}:1, secondary text {secondary:.3}:1"
                ));
            }
        }
        let on_selected = contrast(composite(dim, applied.selected), applied.selected);
        if on_selected >= contrast(applied.muted, applied.selected) {
            failures.push(format!(
                "{name} disabled label on the selected row {on_selected:.3}:1"
            ));
        }
        // The 75% ceiling: wherever a layer of `muted` reads 4.5:1 with
        // the margin and keeps at most 75% of secondary text's contrast,
        // the label keeps it; where none does, no fainter layer reads
        // 4.5:1, so the label passes the ceiling no further than the
        // floor takes it.
        let rests: Vec<u32> = page
            .iter()
            .map(|&(_, color)| color)
            .chain(page.iter().map(|&(_, color)| composite_color(fill, color)))
            .collect();
        let layer = |a: f32| Rgba {
            a,
            ..rgb(applied.muted)
        };
        let reading = |label: Rgba, surface: u32| contrast(composite(label, surface), surface);
        let reads = |label: Rgba, floor: f64| {
            rests
                .iter()
                .all(|&surface| reading(label, surface) >= floor)
        };
        let under_ceiling = |label: Rgba| {
            rests.iter().chain([&applied.selected]).all(|&surface| {
                reading(label, surface)
                    <= contrast(applied.muted, surface) * MORE_CONTRAST_DISABLED_SHARE + 1e-9
            })
        };
        let layers = (0..=28u8).map(|step| layer(0.5 + f32::from(step) / 64.));
        let label = layer(dim.a);
        if layers.clone().any(|candidate| {
            reads(candidate, MORE_CONTRAST_DISABLED + DISABLED_LABEL_MARGIN)
                && under_ceiling(candidate)
        }) {
            if !under_ceiling(label) {
                failures.push(format!(
                    "{name} disabled label at {} passes 75% of secondary text",
                    dim.a
                ));
            }
        } else if let Some(fainter) = layers
            .clone()
            .find(|candidate| candidate.a < dim.a && reads(*candidate, MORE_CONTRAST_DISABLED))
        {
            failures.push(format!(
                "{name} disabled label at {} where {} reads 4.5:1 nearer the ceiling",
                dim.a, fainter.a
            ));
        }
        let backdrop = applied.dialog_backdrop();
        let dialog = [
            ("dialog", applied.canvas),
            ("dimmed canvas", backdrop_over(applied.canvas, backdrop)),
            ("dimmed panel", backdrop_over(applied.panel, backdrop)),
            ("dimmed subtle", backdrop_over(applied.subtle, backdrop)),
        ];
        let page = more_contrast_edge_surfaces(applied);
        let edges = [
            ("divider", Some(theme.colors.border), &page[..]),
            ("field outline", Some(theme.colors.input), &page[..]),
            ("popup edge", theme.popover_edge, &page[..]),
            ("dialog edge", theme.dialog_edge, &dialog[..]),
            (
                "bordered secondary edge",
                theme.secondary_edge,
                &dialog[..1],
            ),
            ("resting edge", theme.resting_edge, &page[..]),
        ];
        // The kit's resting edge is the adjusted palette's own, its
        // `border`.
        assert_eq!(
            theme.resting_edge,
            Some(hsla(applied.resting_edge())),
            "{name} resting edge"
        );
        assert_eq!(applied.resting_edge(), applied.border, "{name}");
        // A disabled control stays fainter, and a track is a fill.
        assert_eq!(
            (theme.disabled_edge, theme.colors.switch, theme.switch_hover),
            (
                Some(hsla(chosen.disabled_edge())),
                hsla(chosen.border),
                Some(hsla(chosen.switch_hover()))
            ),
            "{name} disabled edge and switch track"
        );
        for (edge, color, surfaces) in edges {
            let Some(color) = color.map(packed) else {
                failures.push(format!("{name} {edge} unset"));
                continue;
            };
            for &(surface, beneath) in surfaces {
                let ratio = contrast(color, beneath);
                if ratio < MORE_CONTRAST_EDGE {
                    failures.push(format!(
                        "{name} {edge} #{color:06x} on {surface} {ratio:.3}:1"
                    ));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The controls [`FieldControls`] draws on each surface, by kind: a text
/// field with a placeholder, enabled and disabled, and Settings' Save
/// (the kit's default Button) enabled and disabled.
const FIELD_CONTROLS: [&str; 4] = ["field", "disabled-field", "save", "disabled-save"];

/// Each of [`FIELD_CONTROLS`] in a row on each of
/// [`more_contrast_edge_surfaces`] of the applied palette, selected as
/// `kind-surface`.
struct FieldControls {
    /// Each surface's field and disabled field.
    fields: Vec<[gpui::Entity<gpui_kit::component::input::InputState>; 2]>,
}

impl FieldControls {
    fn new(window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        use gpui_kit::AppContext as _;
        use gpui_kit::component::input::InputState;

        let fields = more_contrast_edge_surfaces(palette(cx))
            .map(|_| [(); 2].map(|_| cx.new(|cx| InputState::new(window, cx).placeholder("Title"))))
            .into();
        Self { fields }
    }
}

impl gpui::Render for FieldControls {
    fn render(&mut self, _: &mut Window, cx: &mut gpui::Context<Self>) -> impl gpui::IntoElement {
        use gpui_kit::component::Disableable as _;
        use gpui_kit::component::button::Button;
        use gpui_kit::component::input::Input;
        use gpui_kit::{InteractiveElement as _, ParentElement as _, div};

        let surfaces = more_contrast_edge_surfaces(palette(cx));
        div()
            .flex()
            .flex_col()
            .children(surfaces.into_iter().zip(self.fields.clone()).map(
                |((surface, color), [field, disabled_field])| {
                    let id = move |kind: &'static str| resting_selector(kind, surface);
                    let selector = move |kind: &'static str| move || id(kind).into();
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .p_2()
                        .bg(rgb(color))
                        .child(
                            div()
                                .w(px(200.))
                                .debug_selector(selector("field"))
                                .child(Input::new(&field)),
                        )
                        .child(
                            div()
                                .w(px(200.))
                                .debug_selector(selector("disabled-field"))
                                .child(Input::new(&disabled_field).disabled(true)),
                        )
                        .child(
                            // Mirrors `settings.rs`'s Save chain: the kit's default Button.
                            Button::new(id("save"))
                                .label("Save")
                                .debug_selector(selector("save")),
                        )
                        .child(
                            Button::new(id("disabled-save"))
                                .label("Save")
                                .disabled(true)
                                .debug_selector(selector("disabled-save")),
                        )
                },
            ))
    }
}

/// A fill is not an edge. With More contrast on, in every palette, a text
/// field and Settings' Save, each enabled and disabled, paint on the
/// canvas, panel, subtle and raised surfaces the fills they paint with it
/// off, while the enabled field's outline is the adjusted `border` and
/// reads 3:1 or more against each surface, and the disabled field's is
/// the disabled edge, as a disabled Button's, and reads below it on each
/// surface; off, both outlines are `border`, as the kit draws them. A
/// disabled field once drew the enabled field's 3:1 outline beside a
/// disabled Button's 1.66:1 edge (Midnight #606976 against #313d4e),
/// marked only by its dim text. The kit derived a
/// dark field's fill from `input`, the outline, at 30%, so the fill
/// lifted with the outline (Midnight #1a2330 to #2a323d), the disabled
/// Save's fill, half of it, with it, and the placeholder on the field
/// read worse (Omarchy tokyo-night 5.99:1 to 5.32:1 on the subtle
/// surface); a disabled field's fill, `input` at 80% in either mode,
/// lifted in every palette. The placeholder, drawn in `muted_foreground`,
/// now reads on the field at least as it does off on every surface
/// (tokyo-night's 6.63:1 there).
#[gpui::test]
fn more_contrast_keeps_the_field_and_save_fills_in_every_palette(cx: &mut gpui::TestAppContext) {
    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(FieldControls::new);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(gpui::size(px(800.), px(400.)));
    let mut failures = Vec::new();
    let mut tokyo_night = Vec::new();
    for (name, chosen) in test_palettes() {
        // Each control on each surface: the surface, its fills and the
        // 1 px edges it paints, and the placeholder's color.
        let [off, on] = [false, true].map(|more| {
            cx.update(|window, cx| {
                set_more_contrast(more, cx);
                chosen.apply(chosen.is_light(), Some(window), cx);
            });
            cx.update(|window, cx| window.draw(cx).clear(cx));
            let placeholder = cx.update(|_, cx| packed(Theme::global(cx).muted_foreground));
            let mut drawn = Vec::new();
            for (surface, color) in more_contrast_edge_surfaces(chosen) {
                for kind in FIELD_CONTROLS {
                    let bounds = cx
                        .debug_bounds(resting_selector(kind, surface))
                        .expect(kind);
                    let fills = painted_button(cx, bounds).0;
                    let edges = painted_edges(cx, bounds);
                    drawn.push((kind, surface, color, fills, edges));
                }
            }
            (placeholder, drawn)
        });
        let ((off_placeholder, off), (placeholder, on)) = (off, on);
        let (outline, disabled_edge) = (chosen.with_more_contrast().border, chosen.disabled_edge());
        for (before, after) in off.iter().zip(&on) {
            let (kind, surface, color, fills, edges) = after;
            let at = format!("{name} {kind} on the {surface}");
            if *fills != before.3 {
                failures.push(format!("{at}: fills {fills:?}, off {:?}", before.3));
            }
            if !kind.ends_with("field") {
                continue;
            }
            let one_px = |edges: &[PaintedEdge]| -> Vec<u32> {
                edges
                    .iter()
                    .filter(|edge| edge.one_px)
                    .map(|edge| edge.color)
                    .collect()
            };
            if !one_px(&before.4).contains(&chosen.border) {
                failures.push(format!(
                    "{at}: off, outlines {:06x?}, none #{:06x}",
                    one_px(&before.4),
                    chosen.border
                ));
            }
            let drawn = if *kind == "field" {
                outline
            } else {
                disabled_edge
            };
            let outlines = one_px(edges);
            if !outlines.contains(&drawn) || (drawn != outline && outlines.contains(&outline)) {
                failures.push(format!("{at}: outlines {outlines:06x?}, not #{drawn:06x}"));
            }
            let (ratio, enabled) = (contrast(drawn, *color), contrast(outline, *color));
            if *kind != "field" {
                if ratio >= enabled {
                    failures.push(format!(
                        "{at}: outline #{drawn:06x} {ratio:.3}:1, the enabled field's \
                         #{outline:06x} {enabled:.3}:1"
                    ));
                }
                continue;
            }
            if ratio < MORE_CONTRAST_EDGE {
                failures.push(format!("{at}: outline #{drawn:06x} {ratio:.3}:1"));
            }
            let reading = |placeholder: u32, fills: &[Background]| {
                let fill = fills.last().and_then(|fill| fill.as_solid())?;
                let beneath = composite(fill.to_rgb(), *color);
                Some(contrast(placeholder, beneath))
            };
            match (
                reading(placeholder, fills),
                reading(off_placeholder, &before.3),
            ) {
                (Some(ratio), Some(off_ratio)) => {
                    if ratio < off_ratio {
                        failures.push(format!(
                            "{at}: placeholder {ratio:.3}:1, off {off_ratio:.3}:1"
                        ));
                    }
                    if name == "Omarchy tokyo-night" {
                        tokyo_night.push((*surface, ratio, off_ratio));
                    }
                }
                readings => failures.push(format!("{at}: field fills {readings:?}")),
            }
        }
    }
    cx.update(|window, cx| {
        set_more_contrast(false, cx);
        ThemeChoice::Midnight.apply(Some(window), cx);
    });
    // Omarchy tokyo-night (on Linux): its composer's field rests on the
    // subtle surface, where the placeholder read 5.99:1 off and 5.32:1 on
    // the lifted fill.
    if let Some(&(_, ratio, off_ratio)) = tokyo_night
        .iter()
        .find(|(surface, ..)| *surface == "subtle")
    {
        assert!(
            (off_ratio - 5.99).abs() < 0.005 && ratio >= off_ratio,
            "Omarchy tokyo-night placeholder {ratio:.3}:1, off {off_ratio:.3}:1"
        );
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// `kind-surface`, the debug selector and ID [`RestingControls`] gives a
/// control, made once.
fn resting_selector(kind: &'static str, surface: &'static str) -> &'static str {
    thread_local! {
        static SELECTORS: std::cell::RefCell<
            std::collections::HashMap<(&'static str, &'static str), &'static str>,
        > = Default::default();
    }
    SELECTORS.with(|selectors| {
        *selectors
            .borrow_mut()
            .entry((kind, surface))
            .or_insert_with(|| disabled_selector(kind, surface))
    })
}
/// The filled Buttons the kit gives no resting edge keep a boundary of
/// their own: with More contrast on, in every palette, the danger
/// Button's opaque `removed` fill (Delete theme, Discard and Force remove
/// worktree, the only tinted variant the app draws) and the primary
/// Button's opaque `accent` fill (Commit, Push and each dialog's default
/// action) read at least 3:1 on the canvas, panel, subtle and raised
/// surfaces, so each fill's own edge is its edge.
#[gpui::test]
fn more_contrast_leaves_the_danger_and_primary_fills_their_own_edge(cx: &mut gpui::TestAppContext) {
    cx.update(gpui_kit::init);
    let mut failures = Vec::new();
    for (name, chosen) in test_palettes() {
        cx.update(|cx| {
            set_more_contrast(true, cx);
            chosen.apply(chosen.is_light(), None, cx);
            let applied = palette(cx);
            let tokens = &Theme::global(cx).tokens;
            for (variant, fill) in [
                ("danger", tokens.button_danger.background.as_solid()),
                ("primary", tokens.button_primary.background.as_solid()),
            ] {
                let Some(fill) = fill.filter(|fill| fill.a >= 1.) else {
                    failures.push(format!("{name} {variant} fill {fill:?} is not opaque"));
                    continue;
                };
                for (surface, color) in more_contrast_edge_surfaces(applied) {
                    let ratio = contrast(packed(fill), color);
                    if ratio < MORE_CONTRAST_EDGE {
                        failures.push(format!(
                            "{name} {variant} #{:06x} on {surface} {ratio:.3}:1",
                            packed(fill)
                        ));
                    }
                }
            }
        });
    }
    cx.update(|cx| set_more_contrast(false, cx));
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
