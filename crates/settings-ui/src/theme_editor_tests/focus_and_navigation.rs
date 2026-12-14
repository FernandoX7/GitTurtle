use super::*;
use core::prelude::v1::test;

#[gpui::test]
fn keyboard_order_is_name_base_rows_then_footer(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    click(cx, "custom-themes-new");
    let form = form(cx, &app);
    next_frame(cx);
    let focused_in = |cx: &mut VisualTestContext, input: &Entity<InputState>| {
        cx.update(|window, cx| input.read(cx).focus_handle(cx).is_focused(window))
    };
    let name = cx.read(|cx| form.read(cx).name.clone());
    assert!(focused_in(cx, &name), "the editor opens with Name focused");
    cx.simulate_keystrokes("tab");
    settle(cx);
    assert!(!focused_in(cx, &name), "Base follows Name");
    let hexes = cx.read(|cx| {
        form.read(cx)
            .rows
            .iter()
            .map(|row| row.hex.clone())
            .collect::<Vec<_>>()
    });
    cx.simulate_keystrokes("tab");
    settle(cx);
    assert!(
        focused_in(cx, &hexes[0]),
        "the first token row follows Base"
    );
    for (index, hex) in hexes.iter().enumerate().skip(1) {
        // The row's color picker sits between one hex field and the next.
        cx.simulate_keystrokes("tab tab");
        settle(cx);
        assert!(
            focused_in(cx, hex),
            "{} follows the previous row",
            TokenKind::ALL[index].label()
        );
    }
    // The Readability list is a tab stop after the last row's picker.
    cx.simulate_keystrokes("tab tab");
    settle(cx);
    assert!(
        cx.update(|window, cx| form.read(cx).warnings_focus.is_focused(window)),
        "the Readability list follows the last row"
    );
    cx.update(|window, cx| name.read(cx).focus_handle(cx).focus(window, cx));
    cx.simulate_keystrokes("shift-tab");
    settle(cx);
    cx.update(|window, cx| {
        assert!(window.has_active_dialog(cx));
        let focused = window.focused(cx).expect("focus stays in the dialog");
        assert!(!name.read(cx).focus_handle(cx).is_focused(window));
        assert!(
            hexes
                .iter()
                .all(|hex| hex.read(cx).focus_handle(cx) != focused),
            "Shift-Tab from Name wraps to the footer, not a token row"
        );
    });
}

#[gpui::test]
fn tab_stays_in_the_editor_over_a_page_of_saved_themes(cx: &mut TestAppContext) {
    let (app, cx) = open_at_rest(cx);
    seed_themes(cx, &app, MAX_CUSTOM_THEMES as u32 - 1);
    click(cx, "custom-themes-new");
    let form = form(cx, &app);
    next_frame(cx);
    let name = cx.read(|cx| form.read(cx).name.read(cx).focus_handle(cx));
    let (cancel, save) = cx.read(|cx| {
        let form = form.read(cx);
        (form.cancel_focus.clone(), form.save_focus.clone())
    });
    assert!(
        cx.update(|window, _| name.is_focused(window)),
        "the editor opens with Name focused"
    );
    let behind = cx.update(|window, cx| {
        let editor = gpui_kit::base::active_focus_trap(window, cx).expect("the editor traps focus");
        let mut behind = 0;
        window.focus_prev(cx);
        while !editor.contains_focused(window, cx) && behind <= 1000 {
            behind += 1;
            window.focus_prev(cx);
        }
        window.focus(&name, cx);
        behind
    });
    settle(cx);
    assert!(
        (101..=1000).contains(&behind),
        "more than 100 stops lie behind the editor, not {behind}"
    );
    for (key, from, to, control) in [
        ("shift-tab", "Name", "Save", &save),
        ("shift-tab", "Save", "Cancel", &cancel),
        ("tab", "Cancel", "Save", &save),
        ("tab", "Save", "Name", &name),
    ] {
        cx.simulate_keystrokes(key);
        settle(cx);
        cx.update(|window, cx| {
            assert!(
                window.has_active_dialog(cx),
                "{key} from {from}: the editor stays open"
            );
            assert!(
                control.contains_focused(window, cx),
                "{key} from {from} focuses {to}, not {:?}",
                window.focused(cx)
            );
        });
    }
    assert!(cx.read(|cx| app.read(cx).theme_editor.form.is_some()));
}

#[gpui::test]
fn return_commits_a_hex_field_and_activates_the_focused_button(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    let before = applied(cx);
    click(cx, "custom-themes-new");
    let form = form(cx, &app);
    next_frame(cx);
    type_hex(cx, &form, TokenKind::Accent, "12AB34");
    next_frame(cx);
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert!(
        cx.read(|cx| app.read(cx).theme_editor.form.is_some()),
        "Return in a hex field keeps the editor open"
    );
    assert!(!cx.read(|cx| app.read(cx).theme_editor.save_pending()));
    assert_eq!(
        cx.read(|cx| form.read(cx).row(TokenKind::Accent).hex.read(cx).value()),
        "#12ab34",
        "Return rewrites the field as lowercase #rrggbb"
    );
    assert_eq!(cx.read(|cx| form.read(cx).draft.accent), 0x12ab34);
    drain_preference_writer(cx, &app);
    assert!(preferences::Preferences::load().custom_themes.is_empty());

    let name = cx.read(|cx| form.read(cx).name.clone());
    cx.update(|window, cx| name.read(cx).focus_handle(cx).focus(window, cx));
    cx.simulate_keystrokes("shift-tab shift-tab");
    settle(cx);
    assert!(
        cx.update(|window, cx| form.read(cx).cancel_focus.contains_focused(window, cx)),
        "Shift-Tab twice from Name reaches Cancel"
    );
    press(cx, "enter");
    assert!(
        cx.read(|cx| app.read(cx).theme_editor.form.is_none()),
        "Return on Cancel closes the editor"
    );
    assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
    wait_for(cx, &app, |cx| {
        cx.read(|cx| !app.read(cx).theme_editor.save_pending())
    });
    assert_eq!(applied(cx), before, "Cancel re-applied the saved selection");
    assert!(
        preferences::Preferences::load().custom_themes.is_empty(),
        "Return on Cancel saved the draft"
    );
}

#[gpui::test]
fn a_held_return_acts_on_nothing_focus_moved_to(cx: &mut TestAppContext) {
    fn enter(window: &mut Window, cx: &mut App, down: Option<bool>) {
        let keystroke = Keystroke::parse("enter").expect("a keystroke");
        let input = match down {
            Some(is_held) => PlatformInput::KeyDown(KeyDownEvent {
                keystroke,
                is_held,
                prefer_character_input: false,
            }),
            None => PlatformInput::KeyUp(KeyUpEvent { keystroke }),
        };
        window.dispatch_event(input, cx);
    }
    let (app, cx) = open_at_rest(cx);
    first_picker(cx, &app);
    let saved = cx.read(|cx| app.read(cx).custom_themes.len());
    for target in ["Reset to base", "Cancel", "Save"] {
        if cx.read(|cx| app.read(cx).theme_editor.form.is_none()) {
            cx.update(|window, cx| {
                app.update(cx, |app, cx| app.open_theme_editor(None, window, cx))
            });
            settle(cx);
        }
        let form = form(cx, &app);
        type_hex(cx, &form, TokenKind::Accent, "12AB34");
        cx.update(|window, cx| enter(window, cx, Some(false)));
        settle(cx);
        assert_eq!(
            cx.read(|cx| form.read(cx).row(TokenKind::Accent).hex.read(cx).value()),
            "#12ab34",
            "{target}: the press committed the field it began in"
        );
        let draft = cx.read(|cx| form.read(cx).draft);
        assert_ne!(draft, cx.read(|cx| form.read(cx).base.palette()));
        let button = cx.read(|cx| {
            let form = form.read(cx);
            match target {
                "Reset to base" => form.reset_focus.clone(),
                "Cancel" => form.cancel_focus.clone(),
                _ => form.save_focus.clone(),
            }
        });
        cx.update(|window, cx| button.focus(window, cx));
        settle(cx);
        let unchanged = |cx: &mut VisualTestContext, step: &str| {
            assert!(
                cx.update(|window, cx| window.has_active_dialog(cx))
                    && cx.read(|cx| app.read(cx).theme_editor.form.is_some()),
                "{target}, {step}: the editor stays open"
            );
            assert!(
                !cx.read(|cx| form.read(cx).pending),
                "{target}, {step}: no save began"
            );
            assert_eq!(
                cx.read(|cx| form.read(cx).draft),
                draft,
                "{target}, {step}: the draft is unchanged"
            );
            assert_eq!(
                cx.read(|cx| app.read(cx).custom_themes.len()),
                saved,
                "{target}, {step}: the store is unchanged"
            );
        };
        cx.update(|window, cx| enter(window, cx, None));
        cx.update(|window, cx| enter(window, cx, Some(false)));
        settle(cx);
        unchanged(cx, "a release and its press");
        for (repeat, is_held) in [true, true, false, false, false].into_iter().enumerate() {
            cx.update(|window, cx| enter(window, cx, Some(is_held)));
            settle(cx);
            unchanged(cx, &format!("repeat {repeat}, held {is_held}"));
        }
        cx.update(|window, cx| enter(window, cx, None));
        settle(cx);
        unchanged(cx, "the release");
        drain_preference_writer(cx, &app);
        unchanged(cx, "the writer drained");

        press(cx, "enter");
        match target {
            "Reset to base" => assert_eq!(
                cx.read(|cx| form.read(cx).draft),
                cx.read(|cx| form.read(cx).base.palette()),
                "a new press on Reset to base resets the draft"
            ),
            "Cancel" => assert!(
                cx.read(|cx| app.read(cx).theme_editor.form.is_none()),
                "a new press on Cancel closes the editor"
            ),
            _ => wait_for(cx, &app, |cx| {
                cx.read(|cx| app.read(cx).custom_themes.len()) == saved + 1
            }),
        }
    }
}

#[cfg(unix)]
fn hold_return_with_saves_refused(
    cx: &mut VisualTestContext,
    app: &Entity<TestApp>,
    form: &Entity<ThemeForm>,
    at: &str,
) {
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
    let stop = focused_stop(cx);
    let counts = Rc::new(std::cell::Cell::new((0_usize, 0_usize)));
    let _counting = cx.update(|_, cx| {
        let counts = counts.clone();
        let mut was = (false, false);
        cx.observe(form, move |form, cx| {
            let form = form.read(cx);
            let now = (form.pending, form.error.is_some());
            let (saves, errors) = counts.get();
            counts.set((
                saves + usize::from(now.0 && !was.0),
                errors + usize::from(now.1 && !was.1),
            ));
            was = now;
        })
    });
    let failed = |cx: &mut VisualTestContext| {
        cx.read(|cx| {
            let form = form.read(cx);
            !form.pending && form.error.is_some()
        })
    };
    let refused = ReadOnlyPreferences::new();
    enter(cx, Some(false));
    wait_for(cx, app, failed);
    assert_eq!(
        counts.get(),
        (1, 1),
        "{at}: the press began a save, which failed"
    );
    let repeats: [(&str, &[Option<bool>]); 5] = [
        ("an X11 repeat", &[Some(false)]),
        ("another X11 repeat", &[Some(false)]),
        ("a release and its press", &[None, Some(false)]),
        ("a held repeat", &[Some(true)]),
        ("an X11 repeat after a focus bounce", &[Some(false)]),
    ];
    for (repeat, events) in repeats {
        if repeat.ends_with("bounce") {
            cx.deactivate_window();
            cx.update(|window, _| window.activate_window());
            settle(cx);
        }
        for down in events {
            enter(cx, *down);
        }
        settle(cx);
        drain_preference_writer(cx, app);
        assert!(
            cx.update(|window, _| stop.is_focused(window)),
            "{at}, {repeat}: focus stays"
        );
        assert!(failed(cx), "{at}, {repeat}: the error stays");
        assert_eq!(counts.get(), (1, 1), "{at}, {repeat}: no other save began");
    }
    enter(cx, None);
    settle(cx);
    assert!(
        cx.update(|window, cx| window.has_active_dialog(cx)),
        "{at}: the editor stays open"
    );
    enter(cx, Some(false));
    wait_for(cx, app, failed);
    assert_eq!(
        counts.get(),
        (2, 2),
        "{at}: a new press begins another save"
    );
    drop(refused);
    enter(cx, None);
    settle(cx);
}

#[cfg(unix)]
#[gpui::test]
fn a_held_return_in_name_begins_one_save(cx: &mut TestAppContext) {
    let (app, cx) = open_at_rest(cx);
    click(cx, "custom-themes-new");
    let form = form(cx, &app);
    next_frame(cx);
    let name = cx.read(|cx| form.read(cx).name.read(cx).focus_handle(cx));
    assert!(
        cx.update(|window, _| name.is_focused(window)),
        "the editor opens in Name"
    );
    hold_return_with_saves_refused(cx, &app, &form, "Name");
}

#[cfg(unix)]
#[gpui::test]
fn a_held_return_on_a_tabbed_to_save_begins_one_save(cx: &mut TestAppContext) {
    let (app, cx) = open_at_rest(cx);
    let (form, ..) = first_picker(cx, &app);
    let (cancel, save) = cx.read(|cx| {
        let form = form.read(cx);
        (form.cancel_focus.clone(), form.save_focus.clone())
    });
    cx.update(|window, cx| cancel.focus(window, cx));
    settle(cx);
    for _ in 0..4 {
        if cx.update(|window, cx| save.contains_focused(window, cx)) {
            break;
        }
        press(cx, "tab");
    }
    assert!(
        cx.update(|window, cx| save.contains_focused(window, cx)),
        "Tab from Cancel reaches Save"
    );
    assert!(
        focused_stop(cx) != save,
        "focus is on the kit Button inside Save's wrapper"
    );
    hold_return_with_saves_refused(cx, &app, &form, "Save");
}

#[gpui::test]
fn answering_the_base_question_returns_focus_to_base(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    click(cx, "custom-themes-new");
    let form = form(cx, &app);
    next_frame(cx);
    type_hex(cx, &form, TokenKind::Accent, "#12ab34");
    next_frame(cx);
    let current = cx.read(|cx| form.read(cx).base);
    let other = ThemeChoice::ALL
        .into_iter()
        .find(|choice| *choice != current)
        .expect("another base exists");
    cx.update(|window, cx| form.update(cx, |form, cx| form.choose_base(other, window, cx)));
    settle(cx);
    assert_eq!(cx.read(|cx| form.read(cx).pending_base), Some(other));

    let name = cx.read(|cx| form.read(cx).name.clone());
    cx.update(|window, cx| name.read(cx).focus_handle(cx).focus(window, cx));
    cx.simulate_keystrokes("tab tab");
    settle(cx);
    assert!(
        cx.update(|window, cx| form.read(cx).keep_focus.contains_focused(window, cx)),
        "Keep colors follows Base while the question is shown"
    );
    press(cx, "space");
    cx.read(|cx| {
        let form = form.read(cx);
        assert_eq!(form.pending_base, None);
        assert_eq!(form.base, other);
        assert_eq!(form.draft.accent, 0x12ab34, "Keep colors kept the draft");
    });
    assert!(
        cx.update(|window, cx| window.focused(cx).is_some()),
        "focus is lost after answering the question"
    );
    let first_hex = cx.read(|cx| form.read(cx).rows[0].hex.clone());
    cx.simulate_keystrokes("tab");
    settle(cx);
    assert!(
        cx.update(|window, cx| first_hex.read(cx).focus_handle(cx).is_focused(window)),
        "focus returned to Base, so Tab reaches the first row"
    );
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(
        cx.read(|cx| app.read(cx).theme_editor.form.is_none()),
        "Escape cancels after the base question"
    );
}

#[gpui::test]
fn tab_brings_each_row_and_the_readability_list_into_view_in_one_frame(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    cx.update(|window, _| window.activate_window());
    settle(cx);
    cx.simulate_resize(size(px(1000.), px(680.)));
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_theme_editor(None, window, cx)));
    settle(cx);
    let form = form(cx, &app);
    next_frame(cx);
    assert!(!cx.read(|cx| form.read(cx).wide));
    let last = TokenKind::ALL[TokenKind::ALL.len() - 1];
    let last_entry = ThemeForm::row_entry(last);
    assert_eq!(last_entry, ThemeForm::TOKEN_ENTRIES - 1);
    let scroll = cx.read(|cx| form.read(cx).column.scroll().clone());
    let side_scroll = cx.read(|cx| form.read(cx).side.scroll().clone());
    assert!(
        !entry_visible(&scroll, last_entry),
        "the last row starts below the fold at 1,000 × 680"
    );

    key_frame(cx, "tab", |_, _| ());
    for kind in TokenKind::ALL {
        for control in ["hex field", "picker"] {
            let (visible, _) = key_frames(
                cx,
                "tab",
                |_, _| entry_visible(&scroll, ThemeForm::row_entry(kind)),
                |_, _| (),
            );
            assert!(
                visible,
                "{} {control} is in view in the frame after Tab",
                kind.label()
            );
        }
    }
    let warnings = cx.read(|cx| form.read(cx).warnings_focus.clone());
    let list = ThemeForm::TOKEN_ENTRIES + 1;
    assert!(
        !entry_visible(&scroll, list),
        "the Readability list is below the fold after the last row"
    );
    let (visible, _) = key_frames(
        cx,
        "tab",
        |window, _| warnings.is_focused(window) && entry_visible(&scroll, list),
        |_, _| (),
    );
    assert!(
        visible,
        "the focused Readability list is in view in the frame after Tab"
    );

    cx.update(|window, cx| {
        let input = form.read(cx).row(TokenKind::ALL[0]).hex.clone();
        input.read(cx).focus_handle(cx).focus(window, cx);
    });
    native_frame(cx);
    assert!(entry_visible(
        &scroll,
        ThemeForm::row_entry(TokenKind::ALL[0])
    ));
    cx.simulate_resize(size(px(1440.), px(900.)));
    settle(cx);
    assert!(cx.read(|cx| form.read(cx).wide));
    cx.update(|window, cx| {
        let picker = form.read(cx).row(last).picker.clone();
        picker.focus_handle(cx).focus(window, cx);
    });
    native_frame(cx);
    assert!(
        entry_visible(&scroll, last_entry),
        "the focused row is in view in the wide layout"
    );
    let (visible, _) = key_frames(
        cx,
        "tab",
        |window, _| warnings.is_focused(window) && entry_visible(&side_scroll, 1),
        |_, _| (),
    );
    assert!(
        visible,
        "the focused Readability list is in view in the side column"
    );
}

#[gpui::test]
fn a_resize_keeps_the_focused_rows_control_in_view(cx: &mut TestAppContext) {
    let (app, cx) = open_at_rest(cx);
    let ring = cx.update(|_, cx| appearance::button_ring_room(cx));
    let kind = TokenKind::ALL[TokenKind::ALL.len() - 2];
    let selector = |control: &str| {
        if control == "trigger" {
            format!("theme-token-picker-{}", kind.key())
        } else {
            format!("theme-token-{}", kind.key())
        }
    };
    let close = |cx: &mut VisualTestContext, at: &str| {
        click(cx, "theme-editor-cancel");
        assert!(
            cx.read(|cx| app.read(cx).theme_editor.form.is_none()),
            "{at}: Cancel closes the editor"
        );
    };
    for (text_size, (width, height), under) in [
        (13, (1440., 900.), Under::Resize(1440., 760.)),
        (13, (1000., 680.), Under::Resize(1000., 560.)),
        (18, (461., 490.), Under::Resize(461., 420.)),
        (13, (1440., 900.), Under::Resize(1000., 680.)),
        (13, (1000., 680.), Under::TextSize(18)),
    ] {
        for control in ["hex field", "trigger"] {
            let at = format!("{text_size} pt {width} × {height}, {under:?}, {control}");
            let form = open_editor_at(cx, &app, text_size, width, height);
            assert_eq!(cx.read(|cx| form.read(cx).wide), width > 1060., "{at}");
            let whole = |cx: &mut VisualTestContext| {
                let column = bounds(cx, "theme-editor-body".into());
                let control = bounds(cx, selector(control));
                control.top() - ring >= column.top() - px(0.01)
                    && control.bottom() + ring <= column.bottom() + px(0.01)
            };
            assert!(!whole(cx), "{at}: the row starts below the fold");
            cx.update(|window, cx| {
                let row = form.read(cx).row(kind);
                let focus = if control == "trigger" {
                    row.picker.focus_handle(cx)
                } else {
                    row.hex.read(cx).focus_handle(cx)
                };
                focus.focus(window, cx);
            });
            settle(cx);
            assert!(whole(cx), "{at}: focus shows the control whole");
            let column = cx.read(|cx| form.read(cx).column.clone());
            let frames = frames_through(cx, &column, |cx| match under {
                Under::Resize(width, height) => cx.simulate_resize(size(px(width), px(height))),
                Under::TextSize(text_size) => set_text_size(cx, &app, text_size),
            });
            let [cut, next, ..] = frames.as_slice() else {
                panic!("{at}: the change draws a frame and asks for the next: {frames:?}");
            };
            assert!(
                !painted_whole(cut, ring),
                "{at}: the first frame after the change cuts the control: {cut:?}"
            );
            assert!(
                painted_whole(next, ring),
                "{at}: the next frame shows it whole with its ring's room: {next:?}"
            );
            close(cx, &at);
        }
    }
    set_text_size(cx, &app, 13);
}

#[gpui::test]
fn a_resize_keeps_the_focused_readability_list_in_view(cx: &mut TestAppContext) {
    let (app, cx) = open_at_rest(cx);
    let ring = cx.update(|_, cx| appearance::button_ring_room(cx));
    for ((width, height), (to_width, to_height), scrolled_out) in [
        ((1440., 900.), (1000., 680.), false),
        ((1000., 680.), (1000., 560.), false),
        ((1440., 900.), (1440., 420.), false),
        ((1000., 420.), (1100., 420.), false),
        ((1000., 420.), (1100., 420.), true),
    ] {
        let at = format!(
            "{width} × {height} to {to_width} × {to_height}{}",
            if scrolled_out { ", scrolled out" } else { "" }
        );
        let form = open_editor_at(cx, &app, 13, width, height);
        cx.update(|window, cx| {
            form.update(cx, |form, cx| {
                form.choose_base(ThemeChoice::Nord, window, cx)
            })
        });
        next_frame(cx);
        let container = |wide: bool| {
            if wide {
                "theme-editor-side"
            } else {
                "theme-editor-body"
            }
        };
        let warnings = cx.read(|cx| form.read(cx).warnings_focus.clone());
        cx.update(|window, cx| warnings.focus(window, cx));
        settle(cx);
        let (list, view) = (
            bounds(cx, "theme-editor-warnings".into()),
            bounds(cx, container(width > 1060.).into()),
        );
        assert!(
            list.top() - ring >= view.top() - px(0.01)
                && list.bottom() + ring <= view.bottom() + px(0.01),
            "{at}: focus shows the list {list:?} whole in {view:?}"
        );
        if scrolled_out {
            let column = cx.read(|cx| form.read(cx).column.clone());
            cx.update(|window, _| {
                column.scroll().set_offset(Point::default());
                window.refresh();
            });
            settle(cx);
            let (list, view) = (
                bounds(cx, "theme-editor-warnings".into()),
                bounds(cx, container(false).into()),
            );
            assert!(
                list.top() >= view.bottom(),
                "{at}: the person scrolls the list {list:?} out of {view:?}"
            );
        }
        let wide = to_width > 1060.;
        let reveal = cx.read(|cx| {
            let form = form.read(cx);
            if wide {
                form.side.clone()
            } else {
                form.column.clone()
            }
        });
        let still = reveal.scroll().offset().y;
        let frames = frames_through(cx, &reveal, |cx| {
            cx.simulate_resize(size(px(to_width), px(to_height)))
        });
        assert_eq!(cx.read(|cx| form.read(cx).wide), wide, "{at}");
        if scrolled_out {
            assert!(
                frames
                    .first()
                    .is_some_and(|cut| !painted_whole(cut, Pixels::ZERO)),
                "{at}: the resize draws a frame that cuts the list: {frames:?}"
            );
            for (index, frame) in frames.iter().enumerate() {
                assert!(
                    (frame.offset - still).abs() < px(0.01),
                    "{at}: frame {index} of {} leaves {} at {still:?}: {frame:?}",
                    frames.len(),
                    container(wide)
                );
            }
        } else {
            let [cut, next, ..] = frames.as_slice() else {
                panic!("{at}: the resize draws a frame and asks for the next: {frames:?}");
            };
            assert!(
                !painted_whole(cut, Pixels::ZERO),
                "{at}: the first frame at the new size cuts the list: {cut:?}"
            );
            assert!(
                painted_whole(next, ring)
                    && next.control.is_some_and(|list| {
                        (list.bottom() + ring - next.viewport.bottom()).abs() < px(0.01)
                    }),
                "{at}: the next frame shows the list whole in {} by the least scroll, \
                 its ring's room below it: {next:?}",
                container(wide)
            );
        }
        click(cx, "theme-editor-cancel");
        assert!(
            cx.read(|cx| app.read(cx).theme_editor.form.is_none()),
            "{at}: Cancel closes the editor"
        );
    }
}

#[gpui::test]
fn a_press_on_a_cut_trigger_opens_its_picker_beside_it_whole(cx: &mut TestAppContext) {
    let (app, cx) = open_at_rest(cx);
    let ring = cx.update(|_, cx| appearance::button_ring_room(cx));
    let kind = TokenKind::ALL[TokenKind::ALL.len() - 2];
    let (row, trigger) = (
        format!("theme-token-{}", kind.key()),
        format!("theme-token-picker-{}", kind.key()),
    );
    for (text_size, (width, height)) in [(13, (1000., 680.)), (18, (461., 490.))] {
        let at = format!("{text_size} pt {width} × {height}");
        let form = open_editor_at(cx, &app, text_size, width, height);
        let column = cx.read(|cx| form.read(cx).column.clone());
        let picker = cx.read(|cx| form.read(cx).row(kind).picker.clone());
        let view = bounds(cx, "theme-editor-body".into());
        let cut = bounds(cx, trigger.clone());
        cx.update(|window, _| {
            let offset = column.scroll().offset().y + view.bottom() - px(4.) - cut.top();
            column.scroll().set_offset(point(px(0.), offset));
            window.refresh();
        });
        settle(cx);
        let cut = bounds(cx, trigger.clone());
        assert!(
            (view.bottom() - cut.top() - px(4.)).abs() < px(0.01),
            "{at}: 4 px of the trigger show at the column's foot: {cut:?} in {view:?}"
        );
        let visible = point(cut.center().x, view.bottom() - px(2.));
        column.take_painted();
        let (before, popovers) = cx.update(|window, cx| {
            let before = drawn_popover_fills(window, cx);
            let mut popovers = Vec::new();
            let mut frame = |window: &mut Window, cx: &mut App| {
                window.simulate_next_frame(cx);
                window.draw(cx).clear(cx);
                popovers.push(new_popover(window, cx, &before));
            };
            window.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    position: visible,
                    modifiers: Modifiers::default(),
                    button: MouseButton::Left,
                    click_count: 1,
                    first_mouse: false,
                }),
                cx,
            );
            frame(window, cx);
            window.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    position: visible,
                    modifiers: Modifiers::default(),
                    button: MouseButton::Left,
                    click_count: 1,
                }),
                cx,
            );
            for _ in 0..3 {
                frame(window, cx);
            }
            (before, popovers)
        });
        cx.run_until_parked();
        let frames = column.take_painted();
        assert!(
            cx.read(|cx| picker.read(cx).is_open()),
            "{at}: the press opens the picker"
        );
        let shown = bounds(cx, row.clone());
        assert!(
            shown.top() - ring >= view.top() - px(0.01)
                && (shown.bottom() + ring - view.bottom()).abs() < px(0.01),
            "{at}: the press shows the row {shown:?} whole, its ring's room above the \
             foot of {view:?}"
        );
        let offset = column.scroll().offset().y;
        assert!(!frames.is_empty(), "{at}: the press draws the column");
        for (index, frame) in frames.iter().enumerate() {
            assert!(
                (frame.offset - offset).abs() < px(0.01),
                "{at}: frame {index} of {} after the press, the popover's first the \
                 first of them, draws the column at {offset:?}, which shows the row \
                 whole: {frame:?}",
                frames.len()
            );
        }
        let first = popovers
            .iter()
            .position(Option::is_some)
            .unwrap_or_else(|| panic!("{at}: the press draws the popover: {popovers:?}"));
        settle(cx);
        let rest = cx
            .update(|window, cx| new_popover(window, cx, &before))
            .expect("the open popover is drawn");
        for (index, popover) in popovers.iter().enumerate().skip(first) {
            assert_eq!(
                *popover,
                Some(rest),
                "{at}: frame {index} of the press, the popover's first being {first}, \
                 draws it where it rests: {popovers:?}"
            );
        }
        let frames = frames_through(cx, &column, |cx| {
            cx.simulate_resize(size(px(width), px(height - 40.)))
        });
        assert!(
            cx.read(|cx| picker.read(cx).is_open()),
            "{at}: the picker stays open through the resize"
        );
        let [cut, next, ..] = frames.as_slice() else {
            panic!("{at}: the resize draws a frame and asks for the next: {frames:?}");
        };
        assert!(
            !painted_whole(cut, ring),
            "{at}: the first frame after the shrink cuts the row: {cut:?}"
        );
        assert!(
            painted_whole(next, ring),
            "{at}: the next frame shows the row of the open picker whole: {next:?}"
        );
        press(cx, "escape");
        assert!(
            !cx.read(|cx| picker.read(cx).is_open()),
            "{at}: Escape closes the picker"
        );
        click(cx, "theme-editor-cancel");
        assert!(
            cx.read(|cx| app.read(cx).theme_editor.form.is_none()),
            "{at}: Cancel closes the editor"
        );
    }
    set_text_size(cx, &app, 13);
}

#[gpui::test]
fn a_press_low_on_a_tall_readability_list_leaves_the_body_still(cx: &mut TestAppContext) {
    let (app, cx) = open_at_rest(cx);
    let ring = cx.update(|_, cx| appearance::button_ring_room(cx));
    let form = open_editor_at(cx, &app, 13, 1000., 560.);
    assert!(!cx.read(|cx| form.read(cx).wide));
    cx.update(|window, cx| {
        form.update(cx, |form, cx| {
            let mut gray = form.draft;
            for kind in TokenKind::ALL {
                gray.set(kind, 0x808080);
            }
            form.warnings = gray.readability_issues();
            cx.notify();
        });
        window.refresh();
    });
    settle(cx);
    let column = cx.read(|cx| form.read(cx).column.clone());
    cx.update(|window, _| {
        let foot = column.scroll().max_offset().y;
        column.scroll().set_offset(point(px(0.), -foot));
        window.refresh();
    });
    settle(cx);
    let view = bounds(cx, "theme-editor-body".into());
    let list = bounds(cx, "theme-editor-warnings".into());
    assert!(
        list.size.height > view.size.height && list.top() < view.top(),
        "the list {list:?} is taller than the body {view:?}, its top above the view"
    );
    let still = column.scroll().offset();
    let frames = frames_through(cx, &column, |cx| {
        cx.simulate_click(
            point(list.center().x, view.bottom() - px(24.)),
            Modifiers::default(),
        );
    });
    let warnings = cx.read(|cx| form.read(cx).warnings_focus.clone());
    assert!(
        cx.update(|window, _| warnings.is_focused(window)),
        "the press focuses the list"
    );
    assert!(!frames.is_empty(), "the press draws the body");
    for (index, frame) in frames.iter().enumerate() {
        assert!(
            (frame.offset - still.y).abs() < px(0.01),
            "frame {index} of {} after the press leaves the body at {still:?}: {frame:?}",
            frames.len()
        );
    }
    press(cx, "shift-tab");
    assert!(!cx.update(|window, _| warnings.is_focused(window)));
    press(cx, "tab");
    assert!(cx.update(|window, _| warnings.is_focused(window)));
    let (list, view) = (
        bounds(cx, "theme-editor-warnings".into()),
        bounds(cx, "theme-editor-body".into()),
    );
    assert!(
        (list.top() - ring - view.top()).abs() < px(0.01),
        "Tab shows the list's top {list:?} its ring's room below the top of {view:?}"
    );
    click(cx, "theme-editor-cancel");
    assert!(
        cx.read(|cx| app.read(cx).theme_editor.form.is_none()),
        "Cancel closes the editor"
    );
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Close {
    CancelPress,
    SavePress,
    Escape,
    SpaceOnCancel,
    ReturnInName,
    ReturnOnSave,
    SpaceOnSave,
}

impl Close {
    fn by_key(self) -> bool {
        !matches!(self, Close::CancelPress | Close::SavePress)
    }

    fn saves(self) -> bool {
        matches!(
            self,
            Close::SavePress | Close::ReturnInName | Close::ReturnOnSave | Close::SpaceOnSave
        )
    }
}

fn close_editor<R>(
    cx: &mut VisualTestContext,
    app: &Entity<TestApp>,
    close: Close,
    observe: impl FnOnce(&mut VisualTestContext) -> R,
) -> R {
    let form = form(cx, app);
    let key = |key: &str| {
        Keystroke::parse_with_os(key, crate::shortcuts::host_os()).expect("a keystroke")
    };
    let down = |key: Keystroke| KeyDownEvent {
        keystroke: key,
        is_held: false,
        prefer_character_input: false,
    };
    let name = cx.read(|cx| form.read(cx).name.read(cx).focus_handle(cx));
    if close.by_key() {
        mouse_away(cx);
    }
    if matches!(
        close,
        Close::ReturnInName | Close::SpaceOnCancel | Close::ReturnOnSave | Close::SpaceOnSave
    ) {
        cx.update(|window, cx| name.focus(window, cx));
        settle(cx);
    }
    if matches!(close, Close::ReturnOnSave | Close::SpaceOnSave) {
        let save = cx.read(|cx| form.read(cx).save_focus.clone());
        for _ in 0..100 {
            if cx.update(|window, cx| save.contains_focused(window, cx)) {
                break;
            }
            press(cx, "tab");
        }
        assert!(
            cx.update(|window, cx| save.contains_focused(window, cx)),
            "Tab from Name reaches Save"
        );
        assert_whole_before_press(cx, "theme-editor-save", close);
    }
    let held = close
        .saves()
        .then(|| cx.read(|cx| app.read(cx).preferences_writer.hold_reached()));
    let mut draws = match close {
        Close::CancelPress | Close::SavePress => {
            let selector = if close == Close::CancelPress {
                "theme-editor-cancel"
            } else {
                "theme-editor-save"
            };
            assert_whole_before_press(cx, selector, close);
            let at = bounds(cx, selector.into()).center();
            cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
            let draws = draw_count(cx, app);
            cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
            draws
        }
        Close::Escape => escape_reaching_the_editor(cx, app),
        Close::SpaceOnCancel => {
            cx.simulate_keystrokes("shift-tab shift-tab");
            settle(cx);
            assert!(
                cx.update(|window, cx| form.read(cx).cancel_focus.contains_focused(window, cx)),
                "Shift-Tab twice from Name reaches Cancel"
            );
            assert_whole_before_press(cx, "theme-editor-cancel", close);
            cx.simulate_event(down(key("space")));
            let draws = draw_count(cx, app);
            cx.simulate_event(KeyUpEvent {
                keystroke: key("space"),
            });
            draws
        }
        Close::ReturnInName | Close::ReturnOnSave | Close::SpaceOnSave => {
            let key = key(if close == Close::SpaceOnSave {
                "space"
            } else {
                "enter"
            });
            cx.simulate_event(down(key.clone()));
            cx.simulate_event(KeyUpEvent { keystroke: key });
            draw_count(cx, app)
        }
    };
    let mut store = None;
    if let Some(held) = held {
        settle(cx);
        assert!(
            cx.read(|cx| app.read(cx).theme_editor.save_pending()),
            "{close:?}: the save waits for the store"
        );
        let (reached, answered) = std::sync::mpsc::channel::<()>();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let reply = cx.read(|cx| {
            app.read(cx).preferences_writer.submit(move || {
                let _ = reached.send(());
                let _ = released.recv();
                anyhow::Ok(())
            })
        });
        drop(held);
        answered
            .recv_timeout(std::time::Duration::from_secs(60))
            .expect("the store answered the save");
        draws = draw_count(cx, app);
        cx.run_until_parked();
        store = Some((release, reply));
    }
    assert!(
        cx.read(|cx| app.read(cx).theme_editor.form.is_none()),
        "{close:?} closed the editor"
    );
    assert_eq!(
        draw_count(cx, app),
        draws + 1,
        "{close:?}: the close drew one frame"
    );
    let observed = observe(cx);
    if close == Close::Escape {
        cx.simulate_event(KeyUpEvent {
            keystroke: key("escape"),
        });
    }
    drop(store);
    wait_for(cx, app, |cx| {
        cx.read(|cx| !app.read(cx).theme_editor.save_pending())
    });
    observed
}

fn escape_reaching_the_editor(cx: &mut VisualTestContext, app: &Entity<TestApp>) -> usize {
    let reached: Rc<std::cell::Cell<Option<(usize, bool)>>> = Rc::default();
    let before = draw_count(cx, app);
    let _intercept = cx.update(|_, cx| {
        let (reached, app) = (reached.clone(), app.clone());
        cx.intercept_keystrokes(move |event, _, cx| {
            if event.keystroke.key == "escape" && reached.get().is_none() {
                let app = app.read(cx);
                reached.set(Some((app.draws.len(), app.theme_editor.form.is_some())));
            }
        })
    });
    cx.simulate_event(KeyDownEvent {
        keystroke: Keystroke::parse("escape").expect("a keystroke"),
        is_held: false,
        prefer_character_input: false,
    });
    let (draws, open) = reached.get().expect("Escape reached the window's bindings");
    assert!(open, "the editor is open as Escape reaches it");
    assert_eq!(
        draws,
        before + 1,
        "GPUI drew the input's turn to keys once before Escape reached the editor"
    );
    draws
}

fn assert_whole_before_press(cx: &mut VisualTestContext, selector: &'static str, close: Close) {
    let (ring, footprint) = installed_ring(cx);
    let button = bounds(cx, selector.into());
    let window = cx.update(|window, _| Bounds::new(point(px(0.), px(0.)), window.viewport_size()));
    for (view, clip) in [("window", window), ("body", body_clip(cx))] {
        assert!(
            holds(clip, button.dilate(footprint)),
            "{close:?}: {selector} with its ring's room {:?} lies inside the {view} {clip:?}",
            button.dilate(footprint)
        );
    }
    if close.by_key() {
        let drawn = PaintedRing::around(&painted_quads(cx), button, footprint);
        for (side, band) in drawn.edges(ring.width) {
            assert!(
                drawn.shows(band),
                "{close:?}: {selector}'s ring's {side} edge {band:?} is drawn before the key"
            );
        }
    }
}

fn assert_focused_in_view(
    cx: &mut VisualTestContext,
    expected: &FocusHandle,
    selector: String,
    close: Close,
    at: &str,
) {
    assert_eq!(
        &focused_stop(cx),
        expected,
        "{at}, {close:?}: focus is on {selector}"
    );
    let ring = cx.update(|_, cx| appearance::button_ring_room(cx));
    let control = cx
        .debug_bounds(selector.clone().leak())
        .unwrap_or_else(|| panic!("{at}, {close:?}: the observed frame draws {selector}"));
    let mut views = vec![bounds(cx, "settings-scroll".into())];
    if selector.starts_with("edit-custom-theme") {
        views.push(bounds(cx, "custom-themes-rows".into()));
    }
    for view in views {
        assert!(
            control.top() - ring >= view.top() - px(0.01)
                && control.bottom() + ring <= view.bottom() + px(0.01)
                && control.left() - ring >= view.left() - px(0.01)
                && control.right() + ring <= view.right() + px(0.01),
            "{at}, {close:?}: {control:?} lies whole with its ring's room in {view:?}"
        );
    }
    assert_eq!(
        button_ringed(cx, control),
        close.by_key(),
        "{at}, {close:?}: {selector} draws its ring only after a key's close"
    );
}

#[gpui::test]
fn closing_the_editor_gives_focus_back_to_its_opener_in_view(cx: &mut TestAppContext) {
    let (app, cx) = open_at_rest(cx);
    let harbor = CustomTheme::from_base(7, "Harbor", ThemeChoice::Nord);
    cx.update(|_, cx| app.update(cx, |app, cx| app.set_custom_themes(vec![harbor], cx)));
    settle(cx);
    for (opener, close) in [
        ("custom-themes-new", Close::CancelPress),
        ("custom-themes-new", Close::SpaceOnCancel),
        ("edit-custom-theme-7", Close::CancelPress),
        ("edit-custom-theme-7", Close::Escape),
        ("edit-custom-theme-7", Close::SavePress),
        ("edit-custom-theme-7", Close::ReturnInName),
    ] {
        cx.simulate_resize(size(px(1440.), px(2400.)));
        settle(cx);
        cx.update(|window, cx| {
            app.update(cx, |app, cx| app.show_settings(window, cx));
        });
        settle(cx);
        let expected = cx.update(|_, cx| {
            app.update(cx, |app, cx| match opener {
                "custom-themes-new" => app.page_focus("custom-themes-new", cx),
                _ => app.theme_editor.action_focus(7, 0, cx),
            })
        });
        assert_ne!(
            focused_stop(cx),
            expected,
            "{opener}: focus starts elsewhere"
        );
        click(cx, opener);
        assert!(
            cx.read(|cx| app.read(cx).theme_editor.form.is_some()),
            "{opener}: the press opens the editor"
        );
        cx.simulate_resize(size(px(1000.), px(680.)));
        settle(cx);
        close_editor(cx, &app, close, |cx| {
            assert_focused_in_view(cx, &expected, opener.into(), close, opener)
        });
    }
}

#[gpui::test]
fn a_new_themes_save_gives_focus_to_its_edit(cx: &mut TestAppContext) {
    let (app, cx) = open_at_rest(cx);
    let cases = [
        (13, size(px(1000.), px(680.))),
        (18, size(px(461.), px(490.))),
    ]
    .into_iter()
    .flat_map(|(text, viewport)| {
        [
            Close::ReturnInName,
            Close::ReturnOnSave,
            Close::SpaceOnSave,
            Close::SavePress,
        ]
        .map(|close| (text, viewport, close))
    });
    for (text, viewport, close) in cases {
        let at = format!(
            "{text} pt in {} × {}",
            f32::from(viewport.width),
            f32::from(viewport.height)
        );
        let seeded = (1..MAX_CUSTOM_THEMES as u32)
            .map(|n| CustomTheme::from_base(n, format!("Seed {n:02}"), ThemeChoice::Nord))
            .collect();
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.settings.interface_text_size = text;
                app.set_custom_themes(seeded, cx)
            });
            appearance::apply_text_sizes(text, 12, window, cx);
        });
        cx.simulate_resize(size(px(1440.), px(2400.)));
        settle(cx);
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.theme_editor
                    .rows_scroll()
                    .scroll_to_item(0, ScrollStrategy::Top);
                app.show_settings(window, cx)
            })
        });
        settle(cx);
        let page = bounds(cx, "settings-scroll".into());
        let below = bounds(cx, "custom-themes-new".into()).bottom() - page.bottom();
        if below > px(0.) {
            cx.update(|_, cx| {
                app.update(cx, |app, cx| {
                    let scroll = app.theme_editor.page_scroll();
                    let y = scroll.offset().y - below - px(16.);
                    scroll.set_offset(gpui::point(Pixels::ZERO, y));
                    app.notify_settings_page(cx);
                })
            });
            settle(cx);
        }
        let new = bounds(cx, "custom-themes-new".into());
        assert!(
            new.top() >= page.top() && new.bottom() <= page.bottom(),
            "{at}: New theme… {new:?} is in view in {page:?} to be pressed"
        );
        click(cx, "custom-themes-new");
        let form = form(cx, &app);
        let name = cx.read(|cx| form.read(cx).name.read(cx).value().to_string());
        cx.simulate_resize(viewport);
        settle(cx);
        close_editor(cx, &app, close, |cx| {
            let (id, saved, full, pending) = cx.read(|cx| {
                let app = app.read(cx);
                let saved = app.custom_themes.last().expect("a saved theme");
                (
                    saved.id,
                    saved.name.clone(),
                    app.custom_themes.len() >= MAX_CUSTOM_THEMES,
                    app.theme_editor.save_pending() || app.theme_editor.transfer_pending(),
                )
            });
            assert_eq!(saved, name, "{at}, {close:?}: the new theme is saved last");
            assert!(full, "{at}, {close:?}: New theme… is disabled at the bound");
            assert!(!pending, "{at}, {close:?}: Edit… is enabled in that frame");
            let edit = cx.read(|cx| app.read(cx).theme_editor.action_focus(id, 0, cx));
            let selector = format!("edit-custom-theme-{id}");
            assert_focused_in_view(cx, &edit, selector.clone(), close, &at);
            let spoken = cx.read(|cx| {
                app.read(cx)
                    .theme_editor
                    .action_names
                    .borrow()
                    .iter()
                    .find(|(drawn, _)| *drawn == selector)
                    .map(|(_, name)| name.clone())
            });
            assert_eq!(
                spoken,
                Some(format!("Edit {name} theme")),
                "{at}, {close:?}: the focused Edit… is named for the saved theme"
            );
        });
    }
}

#[cfg(unix)]
#[gpui::test]
fn a_failed_save_then_cancel_gives_focus_back_to_the_opener(cx: &mut TestAppContext) {
    let (app, cx) = open_at_rest(cx);
    let expected =
        cx.update(|_, cx| app.update(cx, |app, cx| app.page_focus("custom-themes-new", cx)));
    click(cx, "custom-themes-new");
    let form = form(cx, &app);
    refuse_a_save(cx, &app, &form);
    assert!(cx.read(|cx| app.read(cx).custom_themes.is_empty()));
    close_editor(cx, &app, Close::CancelPress, |cx| {
        assert_focused_in_view(
            cx,
            &expected,
            "custom-themes-new".into(),
            Close::CancelPress,
            "a failed save",
        )
    });
}

#[cfg(unix)]
#[gpui::test]
fn a_focused_footer_buttons_ring_lies_inside_the_body_in_every_state(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    cx.update(|window, _| window.activate_window());
    settle(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1000.), px(680.)));
    let (ring, footprint) = installed_ring(cx);
    for text_size in [13, 18] {
        cx.update(|window, cx| {
            app.update(cx, |app, _| app.settings.interface_text_size = text_size);
            appearance::apply_text_sizes(text_size, 12, window, cx);
            app.update(cx, |app, cx| app.open_theme_editor(None, window, cx));
        });
        settle(cx);
        let form = form(cx, &app);
        next_frame(cx);
        let save = bounds(cx, "theme-editor-save".into());
        assert_eq!(
            panel_bounds(cx).bottom() - px(1.) - save.bottom(),
            px(16.),
            "the panel's padding under the buttons at {text_size} pt"
        );

        for wrapped in [false, true] {
            if wrapped {
                refuse_a_save(cx, &app, &form);
                let shown = bounds(cx, "theme-editor-error".into());
                assert!(
                    shown.size.height >= appearance::ui_text(12.) * 1.25 * 2.,
                    "the error wraps to two lines at {text_size} pt: {shown:?}"
                );
            }
            let state = if wrapped { "a wrapped error" } else { "rest" };
            let clip = body_clip(cx);
            for selector in ["theme-editor-name", "theme-editor-base"] {
                let control = bounds(cx, selector.into());
                assert!(
                    holds(clip, control.dilate(footprint)),
                    "{selector} at {text_size} pt at {state}: the ring's room {:?} inside the body's clip {clip:?}",
                    control.dilate(footprint)
                );
            }
            let footer = [
                (
                    "theme-editor-save",
                    cx.read(|cx| form.read(cx).save_focus.clone()),
                ),
                (
                    "theme-editor-cancel",
                    cx.read(|cx| form.read(cx).cancel_focus.clone()),
                ),
                (
                    "theme-editor-reset",
                    cx.read(|cx| form.read(cx).reset_focus.clone()),
                ),
            ];
            for (presses, (selector, focus)) in footer.into_iter().enumerate() {
                let name = cx.read(|cx| form.read(cx).name.clone());
                cx.update(|window, cx| name.read(cx).focus_handle(cx).focus(window, cx));
                native_frame(cx);
                for _ in 0..=presses {
                    cx.simulate_keystrokes("shift-tab");
                }
                native_frame(cx);
                let context = format!("{selector} at {text_size} pt at {state}");
                assert!(
                    cx.update(|window, cx| focus.contains_focused(window, cx)),
                    "{context}: Shift-Tab {} times from Name focuses it",
                    presses + 1
                );
                let button = bounds(cx, selector.into());
                let clip = body_clip(cx);
                assert!(
                    holds(clip, button.dilate(footprint)),
                    "{context}: the ring {:?} inside the body's clip {clip:?}",
                    button.dilate(footprint)
                );
                let quads = painted_quads(cx);
                let drawn = PaintedRing::around(&quads, button, footprint);
                for (side, band) in drawn.edges(ring.width) {
                    assert!(
                        drawn.shows(band),
                        "{context}: the ring's {side} edge {band:?} is clipped: {:?}",
                        drawn.parts
                    );
                }
            }
        }

        cx.simulate_keystrokes("escape");
        settle(cx);
        assert!(cx.read(|cx| app.read(cx).theme_editor.form.is_none()));
    }
}
