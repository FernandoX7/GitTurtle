use super::*;
use appearance::ThemeChoiceExt as _;
use core::prelude::v1::test;

#[gpui::test]
fn tab_and_shift_tab_cycle_inside_the_open_colour_picker(cx: &mut TestAppContext) {
    let (app, cx) = open_at_rest(cx);
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_theme_editor(None, window, cx)));
    settle(cx);
    let form = form(cx, &app);
    let picker = cx.read(|cx| form.read(cx).row(TokenKind::ALL[0]).picker.clone());
    let trigger = cx.read(|cx| picker.focus_handle(cx));
    let hex = cx.read(|cx| picker.read(cx).hex_input().read(cx).focus_handle(cx));
    for (text, viewport) in [
        (13, size(px(1480.), px(973.))),
        (18, size(px(461.), px(490.))),
    ] {
        let at = format!(
            "{text} pt in {} × {}",
            f32::from(viewport.width),
            f32::from(viewport.height)
        );
        cx.simulate_resize(viewport);
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        settle(cx);
        cx.update(|window, cx| trigger.focus(window, cx));
        settle(cx);
        press(cx, "enter");
        assert!(
            cx.read(|cx| picker.read(cx).is_open()),
            "{at}: Enter opens the picker"
        );
        let cycle = |key: &str, cx: &mut VisualTestContext| {
            let mut met = Vec::new();
            loop {
                press(cx, key);
                let (open, inside, focused) = cx.update(|window, cx| {
                    (
                        picker.read(cx).is_open(),
                        trigger.contains_focused(window, cx) && !trigger.is_focused(window),
                        window.focused(cx),
                    )
                });
                assert!(open, "{at}: {key} leaves the popover drawn");
                assert!(
                    inside,
                    "{at}: {key} after {} stops keeps focus inside the drawn popover",
                    met.len()
                );
                let focused = focused.expect("a stop holds focus");
                if met.first() == Some(&focused) {
                    return met;
                }
                assert!(
                    !met.contains(&focused),
                    "{at}: {key} meets each stop once a cycle"
                );
                met.push(focused);
            }
        };
        let stops = cx.update(|window, cx| popover_order(&trigger, window, cx));
        let forward = cycle("tab", cx);
        let backward = cycle("shift-tab", cx);
        assert!(forward.contains(&hex), "{at}: Tab reaches the hex field");
        assert_eq!(forward, stops, "{at}: Tab meets every stop, in order");
        assert_eq!(
            forward.len(),
            3,
            "{at}: the mode tabs, the swatches, and the hex field are the popover's three stops"
        );
        assert_eq!(
            backward,
            forward.iter().rev().cloned().collect::<Vec<_>>(),
            "{at}: Shift+Tab meets the same stops in the reverse order"
        );
        let to_hex = forward.iter().position(|stop| *stop == hex).unwrap();
        for _ in 0..=to_hex {
            press(cx, "tab");
        }
        assert!(
            cx.update(|window, _| hex.is_focused(window)),
            "{at}: Tab reaches the hex field again"
        );
        assert!(
            kit_ring_whole_in_popover(cx),
            "{at}: the hex field's ring lies whole inside the popover"
        );
        press(cx, "escape");
        assert!(
            !cx.read(|cx| picker.read(cx).is_open()),
            "{at}: Escape from the hex field closes the picker"
        );
        assert!(
            cx.update(|window, _| trigger.is_focused(window)),
            "{at}: Escape gives focus back to the trigger"
        );
        let ring = whole_trigger_ring(cx)
            .unwrap_or_else(|| panic!("{at}: the trigger draws its ring whole"));
        let track = bounds(cx, "theme-editor-scrollbar".into());
        assert!(
            ring.right() <= track.left(),
            "{at}: the ring {ring:?} stays clear of the scrollbar's track {track:?}"
        );
    }
}

#[gpui::test]
fn a_token_rows_name_reads_whole_in_a_tooltip(cx: &mut TestAppContext) {
    const SHOW_DELAY: std::time::Duration = std::time::Duration::from_millis(500);
    let (app, cx) = open_at_rest(cx);
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_theme_editor(None, window, cx)));
    settle(cx);
    cx.simulate_resize(size(px(461.), px(490.)));
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    settle(cx);
    assert_eq!(
        ThemeForm::row_tooltip(TokenKind::Canvas).as_ref(),
        format!(
            "{} · {}",
            TokenKind::Canvas.label(),
            TokenKind::Canvas.description()
        ),
        "the tooltip holds the name and the description"
    );
    let popover =
        cx.read(|cx| Background::from(gpui_kit::component::Theme::global(cx).tokens.popover));
    let shown = |cx: &mut VisualTestContext| {
        painted_quads(cx)
            .iter()
            .filter(|quad| quad.background == popover)
            .count()
    };
    let before = shown(cx);
    let name = bounds(cx, "theme-token-name-canvas".into());
    cx.simulate_mouse_move(name.center(), None, gpui::Modifiers::default());
    cx.executor().advance_clock(SHOW_DELAY);
    settle(cx);
    assert!(shown(cx) > before, "hovering the name shows the tooltip");
}

#[gpui::test]
fn the_colour_pickers_arrow_keys_walk_its_one_stop_of_swatches(cx: &mut TestAppContext) {
    let (app, cx) = open_at_rest(cx);
    let (_, picker, trigger, hex) = first_picker(cx, &app);
    let value = cx.read(|cx| picker.read(cx).value());
    press(cx, "enter");
    assert!(cx.read(|cx| picker.read(cx).is_open()), "Enter opens it");

    press(cx, "tab");
    let tabs = focused_stop(cx);
    assert!(in_popover(cx, &trigger), "first Tab enters the mode tabs");
    assert_ne!(tabs, hex, "the mode tabs come before the hex field");
    press(cx, "tab");
    let stop = focused_stop(cx);
    assert!(in_popover(cx, &trigger), "second Tab enters the swatches");
    assert_ne!(stop, tabs, "the swatches follow the mode tabs");
    assert_ne!(stop, hex, "the swatches come before the hex field");
    press(cx, "tab");
    assert_eq!(focused_stop(cx), hex, "the hex field is the next stop");
    press(cx, "tab");
    assert_eq!(focused_stop(cx), tabs, "Tab wraps back to the mode tabs");
    press(cx, "tab");
    assert_eq!(
        focused_stop(cx),
        stop,
        "and the swatches are the stop after"
    );

    for key in ["up", "left"] {
        for _ in 0..12 {
            press(cx, key);
        }
    }
    let mut met = vec![focused_stop(cx)];
    let mut lengths = Vec::new();
    let walked = ["right", "left"].into_iter().cycle();
    for key in walked.take(12) {
        let mut length = 1;
        loop {
            let from = focused_stop(cx);
            press(cx, key);
            let reached = focused_stop(cx);
            if reached == from {
                break;
            }
            assert!(in_popover(cx, &trigger), "{key} stays in the popover");
            assert!(
                !met.contains(&reached),
                "{key}: every swatch has its own focus handle"
            );
            met.push(reached);
            length += 1;
        }
        lengths.push(length);
        let from = focused_stop(cx);
        press(cx, "down");
        let reached = focused_stop(cx);
        if reached == from {
            break;
        }
        assert!(!met.contains(&reached), "Down reaches a new swatch");
        met.push(reached);
    }
    assert_eq!(
        lengths,
        [12, 11, 11, 11, 11, 11, 11, 11, 11, 11],
        "the featured row over nine rows of shades"
    );
    assert_eq!(met.len(), 111, "every swatch is reached by the arrows");
    let previewed = cx.read(|cx| picker.read(cx).preview());
    assert_ne!(previewed, value, "the swatch walked to is previewed");
    assert_eq!(
        cx.read(|cx| picker.read(cx).value()),
        value,
        "walking chooses nothing"
    );

    let walked_to = focused_stop(cx);
    press(cx, "tab");
    assert_eq!(
        focused_stop(cx),
        hex,
        "Tab leaves the swatches for the field"
    );
    press(cx, "shift-tab");
    assert_eq!(
        focused_stop(cx),
        walked_to,
        "Shift+Tab comes back to the swatch walked to"
    );

    press(cx, "escape");
    assert!(!cx.read(|cx| picker.read(cx).is_open()), "Escape closes it");
    assert_eq!(focused_stop(cx), trigger, "with focus back on the trigger");
    assert_eq!(cx.read(|cx| picker.read(cx).value()), value);
    assert_eq!(
        cx.read(|cx| picker.read(cx).preview()),
        value,
        "and the preview back on the committed colour"
    );
}

#[gpui::test]
fn enter_and_space_choose_the_focused_swatch_once(cx: &mut TestAppContext) {
    let (app, cx) = open_at_rest(cx);
    let (_, picker, trigger, _) = first_picker(cx, &app);
    for key in ["enter", "space"] {
        cx.update(|window, cx| trigger.focus(window, cx));
        settle(cx);
        press(cx, "enter");
        assert!(cx.read(|cx| picker.read(cx).is_open()), "Enter opens it");
        press(cx, "tab");
        press(cx, "tab");
        press(cx, "right");
        let chosen = cx.read(|cx| picker.read(cx).preview());
        let before = cx.read(|cx| picker.read(cx).value());
        assert_ne!(chosen, before, "{key}: the arrow reached another colour");

        let keystroke =
            Keystroke::parse_with_os(key, crate::shortcuts::host_os()).expect("a keystroke");
        for is_held in [false, true, true] {
            cx.simulate_event(KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held,
                prefer_character_input: false,
            });
            settle(cx);
        }
        assert!(
            cx.read(|cx| picker.read(cx).is_open()),
            "{key}: nothing is chosen while the key is down"
        );
        assert_eq!(cx.read(|cx| picker.read(cx).value()), before);

        cx.simulate_event(KeyUpEvent { keystroke });
        settle(cx);
        assert_eq!(
            cx.read(|cx| picker.read(cx).value()),
            chosen,
            "{key}: the focused swatch is chosen as the key comes up"
        );
        assert!(
            !cx.read(|cx| picker.read(cx).is_open()),
            "{key}: choosing closes the picker"
        );
        assert_eq!(
            focused_stop(cx),
            trigger,
            "{key}: focus returns to the trigger"
        );
        cx.update(|window, cx| {
            assert!(
                window.has_active_dialog(cx),
                "{key}: the editor stays open beneath"
            );
        });
    }
}

#[gpui::test]
fn choosing_a_swatch_by_key_rings_the_trigger_in_the_next_frame(cx: &mut TestAppContext) {
    let (app, cx) = open_at_rest(cx);
    let (_, picker, trigger, hex) = first_picker(cx, &app);
    for key in ["enter", "space", "hex enter"] {
        cx.update(|window, cx| trigger.focus(window, cx));
        settle(cx);
        press(cx, "enter");
        press(cx, "tab");
        press(cx, "tab");
        let keystroke = Keystroke::parse_with_os(
            if key == "space" { "space" } else { "enter" },
            crate::shortcuts::host_os(),
        )
        .expect("a keystroke");
        let down = KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        };
        let draws = if key == "hex enter" {
            press(cx, "tab");
            assert_eq!(focused_stop(cx), hex, "{key}: the hex field holds focus");
            let input = cx.read(|cx| picker.read(cx).hex_input().clone());
            cx.update(|window, cx| {
                input.update(cx, |input, cx| input.set_value("#3b82f6", window, cx))
            });
            settle(cx);
            let draws = draw_count(cx, &app);
            cx.simulate_event(down);
            draws
        } else {
            press(cx, "right");
            assert!(in_popover(cx, &trigger), "{key}: a swatch holds focus");
            cx.simulate_event(down);
            settle(cx);
            draw_count(cx, &app)
        };
        cx.simulate_event(KeyUpEvent { keystroke });
        assert!(
            !cx.read(|cx| picker.read(cx).is_open()),
            "{key}: the choice closed the picker"
        );
        assert_eq!(focused_stop(cx), trigger, "{key}: focus is on the trigger");
        assert_eq!(
            draw_count(cx, &app),
            draws + 1,
            "{key}: the close drew one frame"
        );
        assert!(
            whole_trigger_ring(cx).is_some(),
            "{key}: that frame draws the trigger's ring"
        );
    }
}

#[gpui::test]
fn a_picker_opened_by_the_pointer_gives_focus_back_to_its_trigger(cx: &mut TestAppContext) {
    let (app, cx) = open_at_rest(cx);
    let (form, _, first, _) = first_picker(cx, &app);
    let kind = TokenKind::ALL[1];
    let picker = cx.read(|cx| form.read(cx).row(kind).picker.clone());
    let trigger = cx.read(|cx| picker.focus_handle(cx));
    let selector: &'static str = format!("theme-token-picker-{}", kind.key()).leak();
    for close in [
        "escape",
        "a swatch clicked",
        "the trigger pressed again",
        "tab, right, enter",
    ] {
        cx.update(|window, cx| first.focus(window, cx));
        settle(cx);
        click(cx, selector);
        assert!(
            cx.read(|cx| picker.read(cx).is_open()),
            "{close}: the click opened the second row's picker"
        );
        if close == "escape" {
            press(cx, "escape");
        } else if close == "the trigger pressed again" {
            click(cx, selector);
        } else if close == "tab, right, enter" {
            press(cx, "tab");
            press(cx, "tab");
            press(cx, "right");
            assert!(in_popover(cx, &trigger), "{close}: a swatch holds focus");
            press(cx, "enter");
        } else {
            let red = cx.read(|cx| Background::from(gpui_kit::component::Theme::global(cx).red));
            let swatch = painted_quads(cx)
                .into_iter()
                .find(|quad| {
                    quad.background == red
                        && (px(8.)..=px(30.)).contains(&quad.bounds.size.width)
                        && (px(8.)..=px(30.)).contains(&quad.bounds.size.height)
                })
                .expect("the featured red swatch")
                .bounds;
            cx.simulate_click(swatch.center(), Modifiers::default());
            settle(cx);
        }
        assert!(
            !cx.read(|cx| picker.read(cx).is_open()),
            "{close}: the picker closed"
        );
        assert_eq!(
            focused_stop(cx),
            trigger,
            "{close}: focus is back on the trigger the picker was opened from"
        );
        let ring = whole_trigger_ring(cx);
        if matches!(close, "escape" | "tab, right, enter") {
            let at = settings_widgets::shown(cx, selector).expect("the clicked trigger is drawn");
            let ring = ring.unwrap_or_else(|| panic!("{close}: the trigger draws its ring whole"));
            assert!(
                ring.contains(&at.center()) && at.dilate(px(1.)).contains(&ring.origin),
                "{close}: the ring {ring:?} lies on the clicked trigger {at:?}"
            );
        } else {
            assert_eq!(ring, None, "{close}: a pointer close draws no ring");
        }
    }
}

#[gpui::test]
fn the_open_pickers_controls_are_named_by_what_they_set(cx: &mut TestAppContext) {
    let (app, cx) = open_at_rest(cx);
    let (_, picker, _, hex) = first_picker(cx, &app);
    let label = TokenKind::ALL[0].label();
    press(cx, "enter");
    assert!(cx.read(|cx| picker.read(cx).is_open()), "Enter opens it");
    let popover: &'static str = format!("popover: {label} color · Dialog").leak();
    assert!(
        settings_widgets::shown(cx, popover).is_some(),
        "the popover is named {label} color"
    );

    press(cx, "tab");
    press(cx, "tab");
    press(cx, "tab");
    assert_eq!(focused_stop(cx), hex, "the hex field holds focus");
    let input = cx.read(|cx| picker.read(cx).hex_input().clone());
    let node = input_node(cx, &input);
    assert_eq!(node.role(), Role::TextInput);
    assert_eq!(node.label(), Some("Hex value"));

    cx.update(|_, cx| picker.update(cx, |state, cx| state.set_active_tab(1, cx)));
    settle(cx);
    let color = cx
        .read(|cx| picker.read(cx).displayed_color())
        .expect("the picker has a color");
    for (name, share, most) in [
        ("Hue", color.h, 360.),
        ("Saturation", color.s, 100.),
        ("Lightness", color.l, 100.),
        ("Alpha", color.a, 100.),
    ] {
        let drawn = format!("{:.0}", share * most);
        let slider: &'static str = format!("slider: {name} · {drawn} of 0 to {most}").leak();
        assert!(
            settings_widgets::shown(cx, slider).is_some(),
            "the {name} slider reads {drawn}, the digits drawn after it"
        );
    }
}

#[gpui::test]
fn a_held_enter_never_reopens_the_picker_it_closed(cx: &mut TestAppContext) {
    fn enter(cx: &mut VisualTestContext, down: Option<bool>) {
        let keystroke = Keystroke::parse("enter").expect("a keystroke");
        let input = match down {
            Some(is_held) => PlatformInput::KeyDown(KeyDownEvent {
                keystroke,
                is_held,
                prefer_character_input: false,
            }),
            None => PlatformInput::KeyUp(KeyUpEvent { keystroke }),
        };
        cx.update(|window, cx| window.dispatch_event(input, cx));
    }
    let (app, cx) = open_at_rest(cx);
    let (_, picker, trigger, hex) = first_picker(cx, &app);
    let closed_on_trigger = |cx: &mut VisualTestContext, step: &str| {
        assert!(
            !cx.read(|cx| picker.read(cx).is_open()),
            "{step}: the picker stays closed"
        );
        assert_eq!(focused_stop(cx), trigger, "{step}: focus is on the trigger");
    };
    for route in ["the hex field", "a swatch"] {
        press(cx, "enter");
        press(cx, "tab");
        press(cx, "tab");
        if route == "the hex field" {
            press(cx, "tab");
            assert_eq!(focused_stop(cx), hex, "Tab reached the hex field");
            let input = cx.read(|cx| picker.read(cx).hex_input().clone());
            cx.update(|window, cx| {
                input.update(cx, |input, cx| input.set_value("#3b82f6", window, cx))
            });
            settle(cx);
            enter(cx, Some(false));
            settle(cx);
            closed_on_trigger(cx, "Enter in the hex field");
        } else {
            press(cx, "right");
            assert!(in_popover(cx, &trigger), "a swatch holds focus");
            enter(cx, Some(false));
            settle(cx);
            enter(cx, None);
            enter(cx, Some(false));
            settle(cx);
            closed_on_trigger(cx, "a release and its press");
        }
        for (repeat, is_held) in [true, true, false, false, false].into_iter().enumerate() {
            enter(cx, Some(is_held));
            settle(cx);
            closed_on_trigger(cx, &format!("{route}: repeat {repeat}, held {is_held}"));
        }
        enter(cx, None);
        settle(cx);
        closed_on_trigger(cx, &format!("{route}: the release"));
        press(cx, "enter");
        assert!(
            cx.read(|cx| picker.read(cx).is_open()),
            "{route}: a new press opens the picker"
        );
        press(cx, "escape");
        closed_on_trigger(cx, &format!("{route}: Escape"));
    }
}

#[gpui::test]
fn a_held_enter_that_opened_the_picker_does_nothing_more(cx: &mut TestAppContext) {
    fn enter(cx: &mut VisualTestContext, down: Option<bool>) {
        let keystroke = Keystroke::parse("enter").expect("a keystroke");
        let input = match down {
            Some(is_held) => PlatformInput::KeyDown(KeyDownEvent {
                keystroke,
                is_held,
                prefer_character_input: false,
            }),
            None => PlatformInput::KeyUp(KeyUpEvent { keystroke }),
        };
        cx.update(|window, cx| window.dispatch_event(input, cx));
    }
    let (app, cx) = open_at_rest(cx);
    let (form, picker, trigger, _) = first_picker(cx, &app);
    let draft = cx.read(|cx| form.read(cx).draft);
    let open_inside = |cx: &mut VisualTestContext, step: &str| {
        assert!(
            cx.read(|cx| picker.read(cx).is_open()),
            "{step}: the picker stays open"
        );
        assert!(in_popover(cx, &trigger), "{step}: focus stays inside it");
        assert_eq!(
            cx.read(|cx| form.read(cx).draft),
            draft,
            "{step}: nothing is chosen"
        );
    };
    enter(cx, Some(false));
    settle(cx);
    open_inside(cx, "the press");
    for (repeat, is_held) in [true, true, false, false, false].into_iter().enumerate() {
        enter(cx, Some(is_held));
        settle(cx);
        open_inside(cx, &format!("repeat {repeat}, held {is_held}"));
    }
    enter(cx, None);
    enter(cx, Some(false));
    settle(cx);
    open_inside(cx, "a release and its press");
    enter(cx, None);
    settle(cx);
    open_inside(cx, "the release");
    press(cx, "enter");
    open_inside(cx, "a fresh Enter on the popover surface");
    press(cx, "escape");
    assert!(
        !cx.read(|cx| picker.read(cx).is_open()),
        "Escape inside the popover closes it"
    );
    assert_eq!(
        focused_stop(cx),
        trigger,
        "the close gives focus to the trigger"
    );
    assert_eq!(cx.read(|cx| form.read(cx).draft), draft, "nothing chosen");
}

#[gpui::test]
fn the_pickers_field_shows_and_keeps_what_choosing_saves(cx: &mut TestAppContext) {
    let (app, cx) = open_at_rest(cx);
    let (form, picker, trigger, hex) = first_picker(cx, &app);
    let kind = TokenKind::ALL[0];
    let field = |cx: &mut VisualTestContext| {
        cx.read(|cx| picker.read(cx).hex_input().read(cx).value().to_string())
    };
    let token = |cx: &mut VisualTestContext| cx.read(|cx| form.read(cx).draft.get(kind));
    for (name, row, digits, saved) in [
        ("Red 500", 2, "#EF4444", 0xEF4444_u32),
        ("Blue 500", 7, "#3B82F6", 0x3B82F6_u32),
    ] {
        cx.update(|window, cx| trigger.focus(window, cx));
        settle(cx);
        press(cx, "enter");
        press(cx, "tab");
        press(cx, "tab");
        for key in ["up", "left"] {
            for _ in 0..12 {
                press(cx, key);
            }
        }
        for _ in 0..row {
            press(cx, "down");
        }
        for _ in 0..5 {
            press(cx, "right");
        }
        assert_eq!(field(cx), digits, "{name}: the field shows its value");

        press(cx, "enter");
        assert_eq!(token(cx), saved, "{name}: choosing saves its value");

        cx.update(|window, cx| trigger.focus(window, cx));
        settle(cx);
        press(cx, "enter");
        press(cx, "tab");
        press(cx, "tab");
        press(cx, "tab");
        assert_eq!(focused_stop(cx), hex, "{name}: Tab reaches the field");
        assert_eq!(field(cx), digits, "{name}: the field shows what was saved");
        press(cx, "enter");
        assert!(
            !cx.read(|cx| picker.read(cx).is_open()),
            "{name}: Enter in the field closes the picker"
        );
        assert_eq!(
            token(cx),
            saved,
            "{name}: Enter in the field with no edit keeps the value"
        );
    }
}

fn popover_surface(cx: &mut VisualTestContext, inside: Bounds<Pixels>) -> Bounds<Pixels> {
    let surface = cx.read(|cx| Background::from(gpui_kit::component::Theme::global(cx).popover));
    let area =
        |bounds: &Bounds<Pixels>| f32::from(bounds.size.width) * f32::from(bounds.size.height);
    painted_quads(cx)
        .iter()
        .filter(|quad| {
            quad.background == surface
                && quad.bounds.left() <= inside.left()
                && quad.bounds.top() <= inside.top()
                && inside.right() <= quad.bounds.right()
                && inside.bottom() <= quad.bounds.bottom()
        })
        .map(|quad| quad.bounds)
        .min_by(|a, b| area(a).total_cmp(&area(b)))
        .expect("the popover's surface")
}

fn assert_swatch_ringed(cx: &mut VisualTestContext, at: &str) -> Bounds<Pixels> {
    assert!(kit_ring_whole_in_popover(cx), "{at}: is ringed whole");
    let (colour, width) = cx.read(|cx| {
        let theme = gpui_kit::component::Theme::global(cx);
        let ring = theme.button_focus_ring;
        (theme.ring.alpha(ring.opacity), ring.width)
    });
    let ring = painted_outlines(cx, colour)
        .into_iter()
        .find(|outline| outline.width == width)
        .unwrap_or_else(|| panic!("{at}: draws its ring"));
    assert_eq!(
        painted_over(cx, &ring),
        Vec::new(),
        "{at}: no neighbour paints over the ring"
    );
    ring.bounds
}

#[gpui::test]
fn a_focused_swatch_draws_the_kit_ring_whole(cx: &mut TestAppContext) {
    let (app, cx) = open_at_rest(cx);
    cx.update(|_, cx| ThemeChoice::Midnight.apply(None, cx));
    let (_, picker, trigger, _) = first_picker(cx, &app);
    for (text, viewport) in [
        (11, size(px(1480.), px(973.))),
        (13, size(px(1480.), px(973.))),
        (18, size(px(1480.), px(973.))),
        (18, size(px(461.), px(490.))),
    ] {
        let at = format!(
            "{text} pt in {} × {}",
            f32::from(viewport.width),
            f32::from(viewport.height)
        );
        cx.simulate_resize(viewport);
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        settle(cx);
        cx.update(|window, cx| trigger.focus(window, cx));
        settle(cx);
        press(cx, "enter");
        press(cx, "tab");
        press(cx, "tab");
        assert!(in_popover(cx, &trigger), "{at}: Tab enters the swatches");
        let ring = assert_swatch_ringed(cx, &format!("{at}: the swatch Tab reaches"));
        let surface = popover_surface(cx, ring);
        assert!(
            surface.top() >= gpui_kit::component::POPUP_WINDOW_MARGIN,
            "{at}: {surface:?} starts inside the window's margin"
        );
        assert!(
            surface.bottom() <= status_bar_top(cx),
            "{at}: {surface:?} ends above the status bar"
        );
        press(cx, "down");
        for column in 0..11 {
            assert_swatch_ringed(cx, &format!("{at}: column {column}"));
            press(cx, "right");
        }
        press(cx, "up");
        assert_swatch_ringed(cx, &format!("{at}: the featured row's last column"));
        for _ in 0..9 {
            press(cx, "down");
        }
        for column in (0..11).rev() {
            assert_swatch_ringed(cx, &format!("{at}: bottom row, column {column}"));
            press(cx, "left");
        }
        press(cx, "escape");
        assert!(
            !cx.read(|cx| picker.read(cx).is_open()),
            "{at}: Escape closes the picker"
        );
    }
}

#[gpui::test]
fn the_base_menu_keeps_its_rows_and_scrolls(cx: &mut TestAppContext) {
    let (app, cx) = open_at_rest(cx);
    let mut labels = vec!["Light palettes"];
    labels.extend(
        ThemeChoice::ALL
            .iter()
            .filter(|it| it.is_light())
            .map(|it| it.label()),
    );
    labels.push("Dark palettes");
    labels.extend(
        ThemeChoice::ALL
            .iter()
            .filter(|it| !it.is_light())
            .map(|it| it.label()),
    );
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_theme_editor(None, window, cx)));
    settle(cx);
    form(cx, &app);
    let open = |cx: &mut VisualTestContext, viewport: Size<Pixels>| {
        cx.simulate_resize(viewport);
        next_frame(cx);
        assert_at_rest(cx, "theme-editor-base");
        click(cx, "theme-editor-base");
        draw(cx);
        menu_rows(cx, &labels)
    };
    let close = |cx: &mut VisualTestContext| {
        cx.simulate_keystrokes("escape");
        draw(cx);
        assert!(menu_rows(cx, &labels).is_empty(), "Escape closed the menu");
    };
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        let at = format!("{text} pt in 1440 × 1400");
        let uncapped = open(cx, size(px(1440.), px(1400.)));
        assert_eq!(uncapped.len(), labels.len(), "{at}: {uncapped:?}");
        let (_, folded) = assert_menu_keeps_its_rows(cx, &at, &uncapped, &uncapped);
        assert!(!folded, "{at}: every row fits");
        close(cx);

        let at = format!("{text} pt in 461 × 490");
        let rows = open(cx, size(px(461.), px(490.)));
        assert_eq!(rows.len(), labels.len(), "{at}: {rows:?}");
        let (surface, folded) = assert_menu_keeps_its_rows(cx, &at, &rows, &uncapped);
        assert!(folded, "{at}: rows lie past the menu's fold at {surface:?}");
        close(cx);
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}
