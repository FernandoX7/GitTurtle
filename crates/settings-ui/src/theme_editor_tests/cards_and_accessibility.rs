use super::*;
use core::prelude::v1::test;

#[gpui::test]
fn delete_confirmation_opens_on_cancel_in_the_native_frame_order(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    cx.update(|window, _| window.activate_window());
    let theme = with_active_harbor(cx, &app);
    let kept = |cx: &mut VisualTestContext| {
        !cx.update(|window, cx| window.has_active_dialog(cx))
            && cx.read(|cx| {
                let app = app.read(cx);
                app.custom_themes == vec![theme.clone()] && !app.theme_editor.save_pending()
            })
    };

    open_delete_alert(cx, &app);
    key_frame(cx, "escape", |_, _| ());
    assert!(kept(cx), "Escape closes the alert and keeps the theme");

    open_delete_alert(cx, &app);
    key_frame(cx, "enter", |_, _| ());
    assert!(
        kept(cx),
        "Return on the focused Cancel closes the alert and keeps the theme"
    );

    open_delete_alert(cx, &app);
    assert!(key_frame(cx, "tab", |window, cx| window.has_active_dialog(cx)));
    assert!(
        !key_frame(cx, "enter", |window, cx| window.has_active_dialog(cx)),
        "Return on Delete theme closes the alert"
    );
    wait_for(cx, &app, |cx| {
        cx.read(|cx| {
            let app = app.read(cx);
            app.custom_themes.is_empty() && !app.theme_editor.save_pending()
        })
    });
    assert_eq!(
        cx.read(|cx| app.read(cx).settings.theme),
        ThemeSelection::BuiltIn(ThemeChoice::Nord),
        "deleting the active theme selects its base"
    );
    assert_eq!(applied(cx), ThemeChoice::Nord.palette());
    assert!(!settings_widgets::page_shows(cx, "delete-custom-theme-7"));
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Confirm {
    Return,
    Space,
    Pointer,
}

fn delete_then_space_opens_new_theme(cx: &mut TestAppContext, late_reply: bool, confirm: Confirm) {
    let (app, cx) = open_app(cx);
    if confirm == Confirm::Pointer {
        cx.update(|_, cx| cx.set_reduce_motion(true));
    }
    cx.update(|window, _| window.activate_window());
    with_active_harbor(cx, &app);
    mouse_away(cx);
    let new_focus =
        cx.update(|_, cx| app.update(cx, |app, cx| app.page_focus("custom-themes-new", cx)));
    let release = late_reply.then(|| {
        let (release, hold) = std::sync::mpsc::channel::<()>();
        let _reply = cx.read(|cx| {
            app.read(cx).preferences_writer.submit(move || {
                let _ = hold.recv();
                anyhow::Ok(())
            })
        });
        release
    });
    open_delete_alert(cx, &app);
    let open = match confirm {
        Confirm::Return | Confirm::Space => {
            key_frame(cx, "tab", |_, _| ());
            let key = if confirm == Confirm::Return {
                "enter"
            } else {
                "space"
            };
            key_frame(cx, key, |window, cx| window.has_active_dialog(cx))
        }
        Confirm::Pointer => {
            let at = cx
                .debug_bounds("delete-theme-confirm")
                .expect("the alert draws Delete theme")
                .center();
            let open = cx.update(|window, cx| {
                window.dispatch_event(
                    PlatformInput::MouseDown(MouseDownEvent {
                        position: at,
                        modifiers: Modifiers::default(),
                        button: MouseButton::Left,
                        click_count: 1,
                        first_mouse: false,
                    }),
                    cx,
                );
                window.simulate_next_frame(cx);
                window.draw(cx).clear(cx);
                window.dispatch_event(
                    PlatformInput::MouseUp(MouseUpEvent {
                        position: at,
                        modifiers: Modifiers::default(),
                        button: MouseButton::Left,
                        click_count: 1,
                    }),
                    cx,
                );
                window.simulate_next_frame(cx);
                window.draw(cx).clear(cx);
                window.has_active_dialog(cx)
            });
            cx.run_until_parked();
            open
        }
    };
    assert!(!open, "{confirm:?} on Delete theme closes the alert");
    if let Some(release) = release {
        for _ in 0..3 {
            native_frame(cx);
        }
        assert!(
            cx.read(|cx| app.read(cx).theme_editor.save_pending()),
            "the reply is still held"
        );
        release.send(()).expect("the writer holds the job");
    }
    wait_without_drawing(cx, &app, |cx| {
        cx.read(|cx| {
            let app = app.read(cx);
            app.custom_themes.is_empty() && !app.theme_editor.save_pending()
        })
    });
    native_frame(cx);
    let ringed_around = cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
        rings_drawn(window, cx)
    });
    cx.run_until_parked();
    assert_eq!(
        focused_stop(cx),
        new_focus,
        "{confirm:?}: New theme… holds focus"
    );
    let new_theme = bounds(cx, "custom-themes-new".into());
    assert_eq!(
        ringed_around(new_theme),
        confirm != Confirm::Pointer,
        "{confirm:?}: New theme… draws its ring in that frame only after a key's confirm"
    );
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(400));
    cx.run_until_parked();
    native_frame(cx);
    key_frame(cx, "space", |_, _| ());
    assert!(
        cx.read(|cx| app.read(cx).theme_editor.form.is_some()),
        "Space on the focused New theme… opens the editor"
    );
}

#[gpui::test]
fn after_a_delete_answered_before_the_next_frame_focus_is_on_new_theme(cx: &mut TestAppContext) {
    delete_then_space_opens_new_theme(cx, false, Confirm::Return);
}

#[gpui::test]
fn after_a_delete_answered_after_the_modal_focus_repair_focus_is_on_new_theme(
    cx: &mut TestAppContext,
) {
    delete_then_space_opens_new_theme(cx, true, Confirm::Return);
}

#[gpui::test]
fn after_a_delete_confirmed_by_space_new_theme_is_ringed(cx: &mut TestAppContext) {
    delete_then_space_opens_new_theme(cx, false, Confirm::Space);
}

#[gpui::test]
fn after_a_pointer_delete_new_theme_is_focused_without_a_ring(cx: &mut TestAppContext) {
    delete_then_space_opens_new_theme(cx, false, Confirm::Pointer);
}

#[gpui::test]
fn after_a_pointer_delete_answered_late_new_theme_is_focused_without_a_ring(
    cx: &mut TestAppContext,
) {
    delete_then_space_opens_new_theme(cx, true, Confirm::Pointer);
}

#[gpui::test]
fn every_your_themes_button_rings_for_keyboard_focus_only(cx: &mut TestAppContext) {
    let (app, cx) = open_at_rest(cx);
    cx.update(|window, _| window.activate_window());
    let harbor = CustomTheme::from_base(7, "Harbor", ThemeChoice::Nord);
    cx.update(|_, cx| app.update(cx, |app, cx| app.set_custom_themes(vec![harbor], cx)));
    settle(cx);
    mouse_away(cx);
    let card = cx.update(|_, cx| app.read(cx).theme_editor.card_focus(cx));
    let buttons = [
        "custom-themes-new",
        "custom-themes-import",
        "edit-custom-theme-7",
        "export-custom-theme-7",
        "delete-custom-theme-7",
    ];
    let assert_focus = |cx: &mut VisualTestContext, stop: usize, ringed: bool, at: &str| {
        let selector = buttons[stop];
        let handle = cx.update(|_, cx| {
            app.update(cx, |app, cx| match stop {
                0 | 1 => app.page_focus(selector, cx),
                n => app.theme_editor.action_focus(7, n - 2, cx),
            })
        });
        assert_eq!(focused_stop(cx), handle, "{at}: {selector} holds focus");
        let control = bounds(cx, selector.into());
        assert_eq!(
            button_ringed(cx, control),
            ringed,
            "{at}: {selector} draws its ring only after a key"
        );
    };
    let answer_chooser = |cx: &mut VisualTestContext, stop: usize| {
        if stop == 1 {
            cx.simulate_path_prompt_response(|_| None);
        } else {
            cx.simulate_new_path_selection(|_| None);
        }
        finish_transfer(cx, &app);
        assert!(!cx.read(|cx| app.read(cx).theme_transfer_busy()));
    };
    for (stop, selector) in buttons.into_iter().enumerate() {
        cx.update(|window, cx| card.focus(window, cx));
        settle(cx);
        for _ in 0..=stop {
            press(cx, "tab");
        }
        assert_focus(cx, stop, true, "Tab");
        press(cx, "space");
        match stop {
            0 | 2 => {
                assert!(
                    cx.read(|cx| app.read(cx).theme_editor.form.is_some()),
                    "Space on {selector} opens the editor"
                );
                click(cx, "theme-editor-cancel");
                assert!(cx.read(|cx| app.read(cx).theme_editor.form.is_none()));
            }
            4 => {
                assert!(
                    cx.update(|window, cx| window.has_active_dialog(cx)),
                    "Space on Delete… opens its alert"
                );
                click(cx, "delete-theme-cancel");
                assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
            }
            _ => {
                assert!(
                    cx.read(|cx| app.read(cx).theme_transfer_busy()),
                    "Space on {selector} opens the file chooser"
                );
                answer_chooser(cx, stop);
                assert_focus(cx, stop, true, "the chooser Space opened, cancelled");
                click(cx, selector);
                assert!(
                    cx.read(|cx| app.read(cx).theme_transfer_busy()),
                    "a press on {selector} opens the file chooser"
                );
                answer_chooser(cx, stop);
            }
        }
        mouse_away(cx);
        assert_focus(cx, stop, false, "after a pointer press");
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum CardPress {
    Space,
    Pointer,
}

#[gpui::test]
fn a_finished_export_or_import_gives_focus_back_to_its_button(cx: &mut TestAppContext) {
    let (app, cx) = open_at_rest(cx);
    cx.update(|window, _| window.activate_window());
    let harbor = CustomTheme::from_base(7, "Harbor", ThemeChoice::Nord);
    cx.update(|_, cx| app.update(cx, |app, cx| app.set_custom_themes(vec![harbor], cx)));
    settle(cx);
    mouse_away(cx);
    let card = cx.update(|_, cx| app.read(cx).theme_editor.card_focus(cx));
    let fixture = tempfile::tempdir().unwrap();
    let document = fixture.path().join("harbor.gitturtle-theme.json");
    let refused = fixture.path().join("broken.gitturtle-theme.json");
    std::fs::write(&refused, b"{").unwrap();
    for (selector, press_by, fails) in [
        ("export-custom-theme-7", CardPress::Space, false),
        ("export-custom-theme-7", CardPress::Pointer, false),
        ("custom-themes-import", CardPress::Space, false),
        ("custom-themes-import", CardPress::Pointer, false),
        ("custom-themes-import", CardPress::Space, true),
        ("custom-themes-import", CardPress::Pointer, true),
    ] {
        let at = format!("{selector}, {press_by:?}, failing {fails}");
        let export = selector.starts_with("export");
        cx.update(|window, cx| app.update(cx, |app, cx| app.show_settings(window, cx)));
        settle(cx);
        let button = cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                if export {
                    app.theme_editor.action_focus(7, 1, cx)
                } else {
                    app.page_focus(selector, cx)
                }
            })
        });
        assert_ne!(focused_stop(cx), button, "{at}: focus starts elsewhere");
        match press_by {
            CardPress::Space => {
                cx.update(|window, cx| card.focus(window, cx));
                settle(cx);
                for _ in 0..if export { 4 } else { 2 } {
                    press(cx, "tab");
                }
                assert_eq!(focused_stop(cx), button, "{at}: Tab reaches it");
                press(cx, "space");
            }
            CardPress::Pointer => click(cx, selector),
        }
        assert!(
            cx.read(|cx| app.read(cx).theme_transfer_busy()),
            "{at}: the press opens the file chooser"
        );
        let offset = cx.read(|cx| app.read(cx).theme_editor.page_scroll().offset());
        let chosen = if fails {
            refused.clone()
        } else {
            document.clone()
        };
        if export {
            cx.simulate_new_path_selection(move |_| Some(chosen));
        } else {
            cx.simulate_path_prompt_response(move |_| Some(vec![chosen]));
        }
        wait_for(cx, &app, |cx| {
            !cx.read(|cx| app.read(cx).theme_transfer_busy())
        });
        let (notice, error, _) = transfer_result(cx, &app);
        assert_eq!(error.is_some(), fails, "{at}: {error:?}");
        assert_eq!(
            notice.is_some(),
            !fails,
            "{at}: the card reports the finished transfer"
        );
        assert_eq!(focused_stop(cx), button, "{at}: the button holds focus");
        let control = bounds(cx, selector.into());
        assert_eq!(
            button_ringed(cx, control),
            press_by == CardPress::Space,
            "{at}: draws its ring only after a key"
        );
        assert_eq!(
            cx.read(|cx| app.read(cx).theme_editor.page_scroll().offset()),
            offset,
            "{at}: the page stays where the press found it"
        );
    }
}

#[gpui::test]
fn an_import_that_fills_the_last_place_gives_focus_to_the_imported_theme(cx: &mut TestAppContext) {
    let (app, cx) = open_at_rest(cx);
    cx.update(|window, _| window.activate_window());
    let fixture = tempfile::tempdir().unwrap();
    let document = fixture.path().join("harbor.gitturtle-theme.json");
    let harbor = CustomTheme::from_base(7, "Harbor", ThemeChoice::Nord);
    std::fs::write(&document, harbor.to_document()).unwrap();
    let card = cx.update(|_, cx| app.read(cx).theme_editor.card_focus(cx));
    let ring = cx.update(|_, cx| appearance::button_ring_room(cx));
    for press_by in [CardPress::Space, CardPress::Pointer] {
        let at = format!("{press_by:?}");
        seed_themes(cx, &app, MAX_CUSTOM_THEMES as u32 - 1);
        cx.simulate_resize(size(px(1440.), px(600.)));
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.theme_editor
                    .rows_scroll()
                    .scroll_to_item(0, ScrollStrategy::Top);
                app.show_settings(window, cx)
            })
        });
        settle(cx);
        mouse_away(cx);
        let import =
            cx.update(|_, cx| app.update(cx, |app, cx| app.page_focus("custom-themes-import", cx)));
        if press_by == CardPress::Space {
            cx.update(|window, cx| card.focus(window, cx));
            settle(cx);
            press(cx, "tab");
            press(cx, "tab");
            assert_eq!(focused_stop(cx), import, "{at}: Tab reaches Import…");
        }
        let page = bounds(cx, "settings-scroll".into());
        let button = bounds(cx, "custom-themes-import".into());
        cx.update(|window, cx| {
            let scroll = app.read(cx).theme_editor.page_scroll();
            let offset = scroll.offset();
            let delta = page.bottom() - ring - button.bottom();
            scroll.set_offset(point(offset.x, offset.y + delta));
            window.refresh();
        });
        settle(cx);
        let button = bounds(cx, "custom-themes-import".into());
        assert!(
            button.top() - ring >= page.top() - px(0.01)
                && button.bottom() + ring <= page.bottom() + px(0.01),
            "{at}: Import… {button:?} is in view in {page:?} to be pressed"
        );
        let rows = bounds(cx, "custom-themes-rows".into());
        assert!(
            rows.bottom() - ring > page.bottom(),
            "{at}: the list's foot {rows:?} lies past the page's {page:?}"
        );
        match press_by {
            CardPress::Space => press(cx, "space"),
            CardPress::Pointer => click(cx, "custom-themes-import"),
        }
        assert!(
            cx.read(|cx| app.read(cx).theme_transfer_busy()),
            "{at}: the press opens the file chooser"
        );
        let chosen = document.clone();
        cx.simulate_path_prompt_response(move |_| Some(vec![chosen]));
        wait_for(cx, &app, |cx| {
            !cx.read(|cx| app.read(cx).theme_transfer_busy())
        });
        mouse_away(cx);
        let (count, imported, error) = cx.read(|cx| {
            let app = app.read(cx);
            (
                app.custom_themes.len(),
                app.theme_editor.imported,
                app.theme_editor.error.clone(),
            )
        });
        assert_eq!(error, None, "{at}");
        assert_eq!(
            count, MAX_CUSTOM_THEMES,
            "{at}: the import fills the last place"
        );
        let id = imported.unwrap_or_else(|| panic!("{at}: the imported row is highlighted"));
        let edit = cx.read(|cx| app.read(cx).theme_editor.action_focus(id, 0, cx));
        assert_eq!(
            focused_stop(cx),
            edit,
            "{at}: the imported theme's Edit… holds focus, not the disabled Import…"
        );
        let selector = format!("edit-custom-theme-{id}");
        let control = bounds(cx, selector.clone());
        for view in [
            bounds(cx, "settings-scroll".into()),
            bounds(cx, "custom-themes-rows".into()),
        ] {
            assert!(
                control.top() - ring >= view.top() - px(0.01)
                    && control.bottom() + ring <= view.bottom() + px(0.01),
                "{at}: {selector} {control:?} lies whole with its ring's room in {view:?}"
            );
        }
        assert_eq!(
            button_ringed(cx, control),
            press_by == CardPress::Space,
            "{at}: {selector} draws its ring only after a key"
        );
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum AlertClose {
    Escape,
    ReturnOnCancel,
    SpaceOnCancel,
    CancelPress,
    RefusedReturn,
    RefusedPress,
}

#[cfg(unix)]
#[gpui::test]
fn delete_gets_focus_back_after_its_alert_and_a_refused_delete(cx: &mut TestAppContext) {
    let (app, cx) = open_at_rest(cx);
    cx.update(|window, _| window.activate_window());
    let harbor = CustomTheme::from_base(7, "Harbor", ThemeChoice::Nord);
    cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.set_custom_themes(vec![harbor.clone()], cx)
        })
    });
    settle(cx);
    mouse_away(cx);
    let delete = cx.read(|cx| app.read(cx).theme_editor.action_focus(7, 2, cx));
    for (press_by, close) in [
        (CardPress::Pointer, AlertClose::Escape),
        (CardPress::Pointer, AlertClose::ReturnOnCancel),
        (CardPress::Pointer, AlertClose::SpaceOnCancel),
        (CardPress::Pointer, AlertClose::CancelPress),
        (CardPress::Space, AlertClose::RefusedReturn),
        (CardPress::Pointer, AlertClose::RefusedPress),
    ] {
        let at = format!("{press_by:?}, {close:?}");
        cx.update(|window, cx| app.update(cx, |app, cx| app.show_settings(window, cx)));
        settle(cx);
        match press_by {
            CardPress::Space => open_delete_alert(cx, &app),
            CardPress::Pointer => {
                assert_ne!(focused_stop(cx), delete, "{at}: focus starts elsewhere");
                click(cx, "delete-custom-theme-7");
                native_frame(cx);
                mouse_away(cx);
            }
        }
        assert!(
            cx.update(|window, cx| window.has_active_dialog(cx)),
            "{at}: the alert is open"
        );
        let refused = matches!(close, AlertClose::RefusedReturn | AlertClose::RefusedPress)
            .then(ReadOnlyPreferences::new);
        match close {
            AlertClose::Escape => press(cx, "escape"),
            AlertClose::ReturnOnCancel => press(cx, "enter"),
            AlertClose::SpaceOnCancel => press(cx, "space"),
            AlertClose::CancelPress => click(cx, "delete-theme-cancel"),
            AlertClose::RefusedReturn => {
                press(cx, "tab");
                press(cx, "enter");
            }
            AlertClose::RefusedPress => click(cx, "delete-theme-confirm"),
        }
        assert!(
            !cx.update(|window, cx| window.has_active_dialog(cx)),
            "{at}: the alert closed"
        );
        wait_for(cx, &app, |cx| {
            !cx.read(|cx| app.read(cx).theme_editor.save_pending())
        });
        drop(refused);
        mouse_away(cx);
        let error = cx.read(|cx| app.read(cx).theme_editor.error.clone());
        if matches!(close, AlertClose::RefusedReturn | AlertClose::RefusedPress) {
            let error = error.unwrap_or_else(|| panic!("{at}: the card reports the failure"));
            assert!(
                error.starts_with("Could not delete the theme: "),
                "{at}: {error}"
            );
        } else {
            assert_eq!(error, None, "{at}");
        }
        assert_eq!(
            cx.read(|cx| app.read(cx).custom_themes.clone()),
            vec![harbor.clone()],
            "{at}: the theme is kept"
        );
        assert_eq!(focused_stop(cx), delete, "{at}: Delete… holds focus");
        let control = bounds(cx, "delete-custom-theme-7".into());
        assert_eq!(
            button_ringed(cx, control),
            matches!(
                close,
                AlertClose::Escape
                    | AlertClose::ReturnOnCancel
                    | AlertClose::SpaceOnCancel
                    | AlertClose::RefusedReturn
            ),
            "{at}: Delete… draws its ring only after a key's close"
        );
    }
}

#[gpui::test]
fn hovering_export_opens_its_tooltip_without_moving_the_row(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    with_active_harbor(cx, &app);
    let mut export = Bounds::default();
    for width in [px(1000.), px(1440.)] {
        cx.simulate_resize(size(width, px(2400.)));
        settle(cx);
        let edit = bounds(cx, "edit-custom-theme-7".into());
        export = bounds(cx, "export-custom-theme-7".into());
        let delete = bounds(cx, "delete-custom-theme-7".into());
        assert_eq!(
            export.size.height, edit.size.height,
            "{width:?}: {export:?} {edit:?}"
        );
        assert_eq!(
            delete.origin.x - export.right(),
            export.origin.x - edit.right(),
            "{width:?}: {edit:?} {export:?} {delete:?}"
        );
    }

    assert!(cx.debug_bounds("export-custom-theme-tooltip").is_none());
    cx.simulate_mouse_move(export.center(), None, Modifiers::default());
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    settle(cx);
    let tooltip = cx
        .debug_bounds("export-custom-theme-tooltip")
        .expect("the export tooltip opens over the row");
    assert!(tooltip.size.width > px(0.), "{tooltip:?}");
    assert_eq!(bounds(cx, "export-custom-theme-7".into()), export);
}

#[gpui::test]
fn tab_walks_every_row_action_and_keeps_the_focused_row_in_view(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    cx.update(|window, _| window.activate_window());
    seed_themes(cx, &app, 32);
    let list = bounds(cx, "custom-themes-rows".into());
    let row = bounds(cx, "custom-theme-1".into());
    assert_eq!(
        list.size.height,
        row.size.height * 8. + px(6.),
        "eight rows tall, plus the focus ring's room above and below"
    );
    assert!(settings_widgets::page_shows(cx, "custom-theme-8"));
    assert!(
        !settings_widgets::page_shows(cx, "custom-theme-9"),
        "the ninth row is not drawn"
    );
    assert!(settings_widgets::page_shows(cx, "custom-themes-scrollbar"));

    let card = cx.update(|_, cx| app.read(cx).theme_editor.card_focus(cx));
    cx.update(|window, cx| {
        card.focus(window, cx);
        window.focus_next(cx);
    });
    settle(cx);
    assert_eq!(
        cx.update(|window, cx| focused_row(&app, window, cx)),
        Some((0, 0)),
        "the first row's Edit… follows the card"
    );
    let actions = (0..16)
        .flat_map(|row| (0..3).map(move |action| (row, action)))
        .chain(std::iter::once((16, 0)));
    for (row, action) in actions.skip(1) {
        let (focused, in_view) = key_frames(
            cx,
            "tab",
            |_, _| (),
            |window, cx| (focused_row(&app, window, cx), row_in_view(&app, row, cx)),
        )
        .1;
        assert_eq!(
            focused,
            Some((row, action)),
            "Tab reaches row {row} action {action}"
        );
        assert!(
            in_view,
            "row {row} is in view in the frame after Tab onto action {action}"
        );
    }
}

#[gpui::test]
fn a_focused_row_actions_ring_lies_inside_the_list_in_every_slot(cx: &mut TestAppContext) {
    const RING: Pixels = px(3.);
    let (app, cx) = open_app(cx);
    cx.update(|window, _| window.activate_window());
    fn assert_ring_inside(
        cx: &mut VisualTestContext,
        app: &Entity<TestApp>,
        id: u32,
        action: usize,
    ) {
        let handle = cx.update(|_, cx| app.read(cx).theme_editor.row_focus(id, cx));
        cx.update(|window, cx| {
            State::focus_row_action(&handle, RowFocus::Action(action), window, cx)
        });
        native_frame(cx);
        let name = ["edit", "export", "delete"][action];
        let button = bounds(cx, format!("{name}-custom-theme-{id}"));
        let list = bounds(cx, "custom-themes-rows".into());
        let row = bounds(cx, format!("custom-theme-{id}"));
        assert!(
            button.top() - RING >= list.top()
                && button.bottom() + RING <= list.bottom()
                && button.left() - RING >= list.left()
                && button.right() + RING <= list.right(),
            "{name} of theme {id}: ring {:?} inside the list {:?}",
            Bounds::from_corners(
                button.origin - gpui::point(RING, RING),
                button.bottom_right() + gpui::point(RING, RING),
            ),
            list
        );
        assert!(
            button.top() > row.top() && button.bottom() < row.bottom(),
            "the button sits inside its row"
        );
    }
    seed_themes(cx, &app, 1);
    let list = bounds(cx, "custom-themes-rows".into());
    let row = bounds(cx, "custom-theme-1".into());
    assert_eq!(
        row.top(),
        list.top() + RING,
        "the first row follows the ring's room"
    );
    assert_eq!(list.size.height, row.size.height + RING * 2.);
    assert_eq!(row.size.height, appearance::ui_size(30.));
    for action in 0..3 {
        assert_ring_inside(cx, &app, 1, action);
    }

    seed_themes(cx, &app, 32);
    let list = bounds(cx, "custom-themes-rows".into());
    let first = bounds(cx, "custom-theme-1".into());
    let second = bounds(cx, "custom-theme-2".into());
    assert_eq!(first.top(), list.top() + RING);
    assert_eq!(
        second.top() - first.top(),
        appearance::ui_size(30.),
        "row pitch"
    );
    let track = bounds(cx, "custom-themes-scrollbar".into());
    assert_eq!(
        track.top(),
        first.top(),
        "the track starts on the first row"
    );
    assert_eq!(
        track.size.height,
        appearance::ui_size(30.) * 8.,
        "and spans the eight rows"
    );
    assert_ring_inside(cx, &app, 1, 0);
    assert_ring_inside(cx, &app, 8, 2);
    cx.update(|_, cx| {
        app.read(cx)
            .theme_editor
            .rows_scroll()
            .scroll_to_item(31, ScrollStrategy::Top)
    });
    native_frame(cx);
    let list = bounds(cx, "custom-themes-rows".into());
    let last = bounds(cx, "custom-theme-32".into());
    assert_eq!(
        last.bottom(),
        list.bottom() - RING,
        "the last row ends at the ring's room"
    );
    assert_ring_inside(cx, &app, 25, 0);
    assert_ring_inside(cx, &app, 32, 2);
}

#[gpui::test]
fn tab_walks_the_last_rows_and_leaves_and_reenters_the_rows(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    cx.update(|window, _| window.activate_window());
    seed_themes(cx, &app, 32);
    let card = cx.update(|_, cx| app.read(cx).theme_editor.card_focus(cx));
    cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.theme_editor
                .rows_scroll()
                .scroll_to_item(16, ScrollStrategy::Nearest);
            app.theme_editor.request_row_focus(16, RowFocus::Action(0));
            cx.notify();
        })
    });
    native_frame(cx);
    native_frame(cx);
    assert_eq!(
        cx.update(|window, cx| focused_row(&app, window, cx)),
        Some((16, 0)),
        "the seventeenth row's Edit… is focused once drawn"
    );
    let actions = (16..32).flat_map(|row| (0..3).map(move |action| (row, action)));
    for (row, action) in actions.skip(1) {
        let (focused, in_view) = key_frames(
            cx,
            "tab",
            |_, _| (),
            |window, cx| (focused_row(&app, window, cx), row_in_view(&app, row, cx)),
        )
        .1;
        assert_eq!(
            focused,
            Some((row, action)),
            "Tab reaches row {row} action {action}"
        );
        assert!(
            in_view,
            "row {row} is in view in the frame after Tab onto action {action}"
        );
    }
    assert_eq!(
        key_frame(cx, "tab", |window, cx| focused_row(&app, window, cx)),
        None,
        "Tab from the last Delete… leaves the rows"
    );
    assert!(
        cx.update(|window, cx| window.focused(cx)).is_some(),
        "and lands on the control after the list"
    );
    cx.update(|_, cx| {
        app.read(cx)
            .theme_editor
            .rows_scroll()
            .scroll_to_item(0, ScrollStrategy::Top)
    });
    native_frame(cx);
    assert!(!settings_widgets::page_shows(cx, "custom-theme-32"));
    for expected in [(31, 2), (31, 1), (31, 0), (30, 2)] {
        let (focused, in_view) = key_frames(
            cx,
            "shift-tab",
            |_, _| (),
            |window, cx| {
                (
                    focused_row(&app, window, cx),
                    row_in_view(&app, expected.0, cx),
                )
            },
        )
        .1;
        assert_eq!(
            focused,
            Some(expected),
            "Shift-Tab walks back to {expected:?}"
        );
        assert!(in_view, "row {} is in view after Shift-Tab", expected.0);
    }
    cx.update(|window, cx| card.focus(window, cx));
    settle(cx);
    assert!(
        !settings_widgets::page_shows(cx, "custom-theme-1"),
        "the list still shows its end"
    );
    let (focused, in_view) = key_frames(
        cx,
        "tab",
        |_, _| (),
        |window, cx| (focused_row(&app, window, cx), row_in_view(&app, 0, cx)),
    )
    .1;
    assert_eq!(
        focused,
        Some((0, 0)),
        "Tab from the card reaches the first row's Edit…"
    );
    assert!(in_view, "and the first row is in view");
}

#[gpui::test]
fn tab_after_a_wheel_step_scrolls_the_focused_row_back(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    cx.update(|window, _| window.activate_window());
    seed_themes(cx, &app, 32);
    fn offset(app: &Entity<TestApp>, cx: &App) -> Pixels {
        app.read(cx)
            .theme_editor
            .rows_scroll()
            .0
            .borrow()
            .base_handle
            .offset()
            .y
    }
    let end = -appearance::ui_size(30.) * 24.;
    for (row, stand, step, key, from, to) in [
        (31, end, px(10.), "tab", 1, 2),
        (31, end, px(10.), "shift-tab", 2, 1),
        (0, Pixels::ZERO, px(-10.), "tab", 0, 1),
        (31, end, px(63.), "tab", 1, 2),
        (31, end, px(63.), "shift-tab", 2, 1),
    ] {
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.theme_editor
                    .rows_scroll()
                    .scroll_to_item(row, ScrollStrategy::Nearest);
                app.notify_settings_page(cx);
            })
        });
        native_frame(cx);
        let id = row as u32 + 1;
        let handle = cx.update(|_, cx| app.read(cx).theme_editor.row_focus(id, cx));
        cx.update(|window, cx| {
            State::focus_row_action(&handle, RowFocus::Action(from), window, cx)
        });
        settle(cx);
        assert_eq!(
            cx.update(|window, cx| focused_row(&app, window, cx)),
            Some((row, from))
        );
        assert_eq!(cx.read(|cx| offset(&app, cx)), stand);

        let list = bounds(cx, "custom-themes-rows".into());
        cx.update(|window, cx| {
            window.dispatch_event(
                PlatformInput::Scroll(gpui::ScrollEvent {
                    position: list.center(),
                    delta: gpui::ScrollDelta::Pixels(gpui::point(Pixels::ZERO, step)),
                    modifiers: Modifiers::default(),
                    touch_phase: gpui::TouchPhase::Moved,
                    source: Default::default(),
                }),
                cx,
            );
        });
        settle(cx);
        assert_eq!(
            cx.read(|cx| offset(&app, cx)),
            stand + step,
            "the render leaves the step away from row {row}"
        );
        assert!(!cx.read(|cx| row_in_view(&app, row, cx)));
        assert_eq!(
            settings_widgets::page_shows(cx, format!("custom-theme-{id}").leak()),
            step.abs() < appearance::ui_size(30.),
            "the {step:?} step leaves the row drawn or takes it out"
        );
        assert_eq!(
            cx.update(|window, cx| focused_row(&app, window, cx)),
            Some((row, from)),
            "and focus where it was"
        );

        let (focused, in_view) = key_frames(
            cx,
            key,
            |_, _| (),
            |window, cx| (focused_row(&app, window, cx), row_in_view(&app, row, cx)),
        )
        .1;
        assert_eq!(focused, Some((row, to)), "{key} reaches action {to}");
        assert!(in_view, "and scrolls row {row} back into view");
        assert_eq!(cx.read(|cx| offset(&app, cx)), stand);
    }
}

#[gpui::test]
fn a_wheel_step_over_the_rows_scrolls_the_list_before_the_page(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    cx.update(|window, _| window.activate_window());
    seed_themes(cx, &app, 32);
    cx.simulate_resize(size(px(1440.), px(900.)));
    settle(cx);
    fn wheel(cx: &mut VisualTestContext, position: Point<Pixels>, step: Pixels) {
        cx.update(|window, cx| {
            window.dispatch_event(
                PlatformInput::Scroll(gpui::ScrollEvent {
                    position,
                    delta: gpui::ScrollDelta::Pixels(gpui::point(Pixels::ZERO, step)),
                    modifiers: Modifiers::default(),
                    touch_phase: gpui::TouchPhase::Moved,
                    source: Default::default(),
                }),
                cx,
            );
        });
        settle(cx);
    }
    fn list_offset(cx: &mut VisualTestContext, app: &Entity<TestApp>) -> Pixels {
        cx.read(|cx| {
            app.read(cx)
                .theme_editor
                .rows_scroll()
                .0
                .borrow()
                .base_handle
                .offset()
                .y
        })
    }
    let viewport = cx.update(|window, _| window.viewport_size());
    let mut rows = bounds(cx, "custom-themes-rows".into());
    for _ in 0..60 {
        if rows.top() >= Pixels::ZERO && rows.bottom() <= viewport.height {
            break;
        }
        wheel(cx, gpui::point(px(1100.), px(300.)), px(-200.));
        rows = bounds(cx, "custom-themes-rows".into());
    }
    assert!(
        rows.top() >= Pixels::ZERO && rows.bottom() <= viewport.height,
        "the list is in view: {rows:?} in {viewport:?}"
    );
    assert_eq!(
        list_offset(cx, &app),
        Pixels::ZERO,
        "the list starts at its top"
    );
    let page_before = rows.top();
    let over_list = rows.center();
    let reach = appearance::ui_size(30.) * 24.;

    wheel(cx, over_list, px(-30.));
    assert_eq!(list_offset(cx, &app), px(-30.), "the step moves the list");
    assert_eq!(
        bounds(cx, "custom-themes-rows".into()).top(),
        page_before,
        "and not the page"
    );

    wheel(cx, over_list, px(-10_000.));
    assert_eq!(
        list_offset(cx, &app),
        -reach,
        "a long step reaches the list's end"
    );
    assert_eq!(
        bounds(cx, "custom-themes-rows".into()).top(),
        page_before,
        "and still not the page"
    );

    wheel(cx, over_list, px(-30.));
    let page_after = bounds(cx, "custom-themes-rows".into()).top();
    assert_eq!(list_offset(cx, &app), -reach, "the list stays at its end");
    assert_eq!(
        page_after,
        page_before - px(30.),
        "so the step scrolls the page"
    );

    wheel(cx, gpui::point(over_list.x, over_list.y - px(30.)), px(30.));
    assert_eq!(
        list_offset(cx, &app),
        px(30.) - reach,
        "a step back is the list's"
    );
    assert_eq!(
        bounds(cx, "custom-themes-rows".into()).top(),
        page_after,
        "and the page stays"
    );
}

#[gpui::test]
fn strips_cover_the_ring_room_while_the_rows_stand_off_a_boundary(cx: &mut TestAppContext) {
    const RING: Pixels = px(3.);
    let (app, cx) = open_app(cx);
    cx.update(|window, _| window.activate_window());
    seed_themes(cx, &app, 32);
    fn list_offset(cx: &mut VisualTestContext, app: &Entity<TestApp>) -> Pixels {
        cx.read(|cx| {
            app.read(cx)
                .theme_editor
                .rows_scroll()
                .0
                .borrow()
                .base_handle
                .offset()
                .y
        })
    }
    fn scroll_rows(cx: &mut VisualTestContext, app: &Entity<TestApp>, y: Pixels) {
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.theme_editor
                    .rows_scroll()
                    .0
                    .borrow()
                    .base_handle
                    .set_offset(gpui::point(Pixels::ZERO, y));
                app.notify_settings_page(cx);
            })
        });
        native_frame(cx);
    }
    fn strips(cx: &mut VisualTestContext) -> Option<(Bounds<Pixels>, Bounds<Pixels>)> {
        let top = cx.debug_bounds("custom-themes-ring-room-top");
        let bottom = cx.debug_bounds("custom-themes-ring-room-bottom");
        assert_eq!(top.is_some(), bottom.is_some(), "the strips come as a pair");
        top.zip(bottom)
    }
    fn built_strips(cx: &mut VisualTestContext) -> Option<(Bounds<Pixels>, Bounds<Pixels>)> {
        assert!(settings_widgets::page_shows(cx, "custom-themes-rows"));
        strips(cx)
    }
    fn focus_action(cx: &mut VisualTestContext, app: &Entity<TestApp>, id: u32, action: usize) {
        let handle = cx.update(|_, cx| app.read(cx).theme_editor.row_focus(id, cx));
        let draws = cx.read(|cx| app.read(cx).draws.len());
        let page = page_renders(cx, app);
        cx.update(|window, cx| {
            State::focus_row_action(&handle, RowFocus::Action(action), window, cx)
        });
        if cx.read(|cx| app.read(cx).draws.len()) == draws {
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
        assert_eq!(
            cx.read(|cx| app.read(cx).draws.len()),
            draws + 1,
            "the frame inspected is the one the focus change drew"
        );
        assert!(
            page_renders(cx, app) > page,
            "and it built the page, so its selectors are recorded"
        );
    }

    let list = bounds(cx, "custom-themes-rows".into());
    let rows_box = bounds(cx, "custom-themes-rows-box".into());
    assert_eq!(list_offset(cx, &app), Pixels::ZERO);
    assert!(
        built_strips(cx).is_none(),
        "on a boundary the room is the ring's"
    );

    scroll_rows(cx, &app, px(-10.));
    let first = bounds(cx, "custom-theme-1".into());
    let ninth = bounds(cx, "custom-theme-9".into());
    assert!(
        first.top() < rows_box.top() && first.bottom() > rows_box.top(),
        "the first row straddles the viewport's top: {first:?} in {rows_box:?}"
    );
    assert!(
        ninth.top() < rows_box.bottom() && ninth.bottom() > rows_box.bottom(),
        "the ninth row straddles the viewport's bottom: {ninth:?} in {rows_box:?}"
    );
    let (top, bottom) = built_strips(cx).expect("off a boundary the strips cover the room");
    assert_eq!(
        top,
        Bounds::new(list.origin, size(list.size.width, RING)),
        "the top strip is the room above the rows"
    );
    assert_eq!(
        bottom,
        Bounds::new(
            gpui::point(list.left(), rows_box.bottom()),
            size(list.size.width, RING)
        ),
        "the bottom strip is the room below them"
    );
    assert_eq!(
        top.bottom(),
        rows_box.top(),
        "and neither covers a row's box"
    );
    assert_eq!(bottom.bottom(), list.bottom());

    focus_action(cx, &app, 1, 0);
    assert_eq!(
        list_offset(cx, &app),
        Pixels::ZERO,
        "the reveal lands on a boundary"
    );
    assert!(
        strips(cx).is_none(),
        "and the revealing frame draws no strip"
    );
    let edit = bounds(cx, "edit-custom-theme-1".into());
    assert!(
        edit.top() - RING >= list.top() && edit.top() - RING < rows_box.top(),
        "the ring reaches into the room above: {edit:?} in {list:?}"
    );
    settle(cx);

    scroll_rows(cx, &app, px(-10.));
    assert_eq!(
        list_offset(cx, &app),
        px(-10.),
        "the reveal is not repeated"
    );
    assert!(
        built_strips(cx).is_some(),
        "off a boundary again, the strips return"
    );
    assert_eq!(
        cx.update(|window, cx| focused_row(&app, window, cx)),
        Some((0, 0)),
        "with focus where it was"
    );

    focus_action(cx, &app, 9, 2);
    assert_eq!(
        list_offset(cx, &app),
        -appearance::ui_size(30.),
        "the reveal lands the ninth row's bottom on the viewport's"
    );
    assert!(strips(cx).is_none(), "which is a boundary: no strip");
    let list = bounds(cx, "custom-themes-rows".into());
    let rows_box = bounds(cx, "custom-themes-rows-box".into());
    let delete = bounds(cx, "delete-custom-theme-9".into());
    assert!(
        delete.bottom() + RING <= list.bottom() && delete.bottom() + RING > rows_box.bottom(),
        "the ring reaches into the room below: {delete:?} in {list:?}"
    );
    settle(cx);
    assert!(
        built_strips(cx).is_none(),
        "and none once the frame has settled"
    );
}

#[gpui::test]
fn a_focused_row_actions_ring_is_whole_beside_the_import_highlight(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    cx.update(|window, _| window.activate_window());
    seed_themes(cx, &app, 4);
    cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.theme_editor.imported = Some(3);
            app.notify_settings_page(cx);
            cx.notify();
        })
    });
    settle(cx);
    let (ring, footprint) = installed_ring(cx);
    let p = cx.read(palette);
    let rows = [1, 2, 3, 4].map(|id| bounds(cx, format!("custom-theme-{id}")));
    let rows_box = bounds(cx, "custom-themes-rows-box".into());
    let list = bounds(cx, "custom-themes-rows".into());
    let header = bounds(cx, "custom-themes-header".into());
    for pair in rows.windows(2) {
        assert_eq!(pair[1].top(), pair[0].bottom(), "the rows keep their pitch");
    }
    for name in ["edit", "export", "delete"] {
        let plain = bounds(cx, format!("{name}-custom-theme-2"));
        let highlighted = bounds(cx, format!("{name}-custom-theme-3"));
        assert_eq!(
            (plain.left(), plain.size),
            (highlighted.left(), highlighted.size),
            "{name} sits on the highlighted row where it sits on a plain one"
        );
    }
    let pointer = |id: Option<u32>| match id {
        Some(id) => {
            let row = rows[id as usize - 1];
            gpui::point(row.left() + row.size.width / 2., row.center().y)
        }
        None => gpui::point(header.left() + px(20.), header.center().y),
    };
    let expected = |hovered: Option<u32>| {
        [1, 2, 3, 4]
            .into_iter()
            .filter_map(|id| {
                let color = match (id == 3, hovered == Some(id)) {
                    (imported, true) => p.row_hover(imported),
                    (true, false) => p.selected,
                    (false, false) => return None,
                };
                Some((
                    rows[id as usize - 1],
                    Background::from(rgb(color)),
                    px(6.),
                    list,
                ))
            })
            .collect::<Vec<_>>()
    };
    let fills = |quads: &[PaintedQuad]| {
        quads
            .iter()
            .filter(|quad| {
                !quad.background.is_transparent()
                    && quad.bounds.intersects(&rows_box)
                    && rows.contains(&quad.bounds)
            })
            .map(|quad| (quad.bounds, quad.background, quad.radius, quad.mask))
            .collect::<Vec<_>>()
    };

    for hovered in [None, Some(3), Some(4), Some(2)] {
        cx.simulate_mouse_move(pointer(hovered), None, Modifiers::default());
        settle(cx);
        for id in [1, 2, 3] {
            for action in 0..3 {
                let handle = cx.update(|_, cx| app.read(cx).theme_editor.row_focus(id, cx));
                cx.update(|window, cx| {
                    State::focus_row_action(&handle, RowFocus::Action(action), window, cx)
                });
                native_frame(cx);
                let name = ["edit", "export", "delete"][action];
                let context = format!("{name} of theme {id}, pointer over {hovered:?}");
                let button = bounds(cx, format!("{name}-custom-theme-{id}"));
                assert_eq!(
                    [1, 2, 3, 4].map(|id| bounds(cx, format!("custom-theme-{id}"))),
                    rows,
                    "{context}: no row moves"
                );
                let quads = painted_quads(cx);
                assert_eq!(
                    fills(&quads),
                    expected(hovered),
                    "{context}: the rows' fills"
                );
                let drawn = PaintedRing::around(&quads, button, footprint);
                for (side, band) in drawn.edges(ring.width) {
                    assert!(
                        drawn.shows(band),
                        "{context}: the ring's {side} edge {band:?} is clipped: {:?}",
                        drawn.parts
                    );
                    let order = drawn.order(band);
                    for later in quads
                        .iter()
                        .filter(|quad| quad.order > order && !quad.background.is_transparent())
                    {
                        let covered = later.bounds.intersect(&later.mask).intersect(&band);
                        assert!(
                            covered.size.width <= px(0.01) || covered.size.height <= px(0.01),
                            "{context}: a fill drawn after the ring covers its {side} edge: {later:?}"
                        );
                    }
                }
            }
        }
    }

    let handle = cx.update(|_, cx| app.read(cx).theme_editor.row_focus(1, cx));
    cx.update(|window, cx| State::focus_row_action(&handle, RowFocus::Action(0), window, cx));
    cx.simulate_mouse_move(pointer(None), None, Modifiers::default());
    settle(cx);
    let focus = cx.update(|window, cx| window.focused(cx));
    for hovered in [Some(3), None, Some(4), None] {
        cx.simulate_mouse_move(pointer(hovered), None, Modifiers::default());
        settle(cx);
        assert_eq!(
            fills(&painted_quads(cx)),
            expected(hovered),
            "the pointer alone, now over {hovered:?}, changes the rows' fills"
        );
        assert_eq!(
            cx.update(|window, cx| window.focused(cx)),
            focus,
            "with no focus change"
        );
    }
}

#[gpui::test]
fn a_touch_takes_a_rows_hover_fill_away_until_the_mouse_moves(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    cx.update(|window, _| window.activate_window());
    seed_themes(cx, &app, 3);
    cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.theme_editor.imported = Some(2);
            app.notify_settings_page(cx);
            cx.notify();
        })
    });
    settle(cx);
    let p = cx.read(palette);
    let rows = [1, 2, 3].map(|id| bounds(cx, format!("custom-theme-{id}")));
    let pointer = |id: u32, nudge: Pixels| {
        let row = rows[id as usize - 1];
        gpui::point(row.left() + row.size.width / 2. + nudge, row.center().y)
    };
    let expected = |hovered: Option<u32>| {
        [1, 2, 3]
            .into_iter()
            .filter_map(|id| {
                let color = match (id == 2, hovered == Some(id)) {
                    (imported, true) => p.row_hover(imported),
                    (true, false) => p.selected,
                    (false, false) => return None,
                };
                Some((rows[id as usize - 1], Background::from(rgb(color))))
            })
            .collect::<Vec<_>>()
    };
    let fills = |cx: &mut VisualTestContext| {
        painted_quads(cx)
            .into_iter()
            .filter(|quad| !quad.background.is_transparent() && rows.contains(&quad.bounds))
            .map(|quad| (quad.bounds, quad.background))
            .collect::<Vec<_>>()
    };

    for (touch, id) in [(1, 1), (2, 2)] {
        cx.simulate_mouse_move(pointer(id, px(0.)), None, Modifiers::default());
        settle(cx);
        assert_eq!(
            fills(cx),
            expected(Some(id)),
            "the mouse over theme {id}'s row"
        );
        let position = pointer(id, px(0.));
        for phase in [TouchPhase::Started, TouchPhase::Cancelled] {
            cx.simulate_event(gpui::TouchEvent {
                id: gpui::TouchId(touch),
                phase,
                position,
                ..Default::default()
            });
        }
        cx.run_until_parked();
        assert_eq!(
            fills(cx),
            expected(None),
            "after a touch over theme {id}'s row, its resting fill"
        );
        cx.simulate_mouse_move(pointer(id, px(4.)), None, Modifiers::default());
        cx.run_until_parked();
        assert_eq!(
            fills(cx),
            expected(Some(id)),
            "the next mouse move over theme {id}'s row brings its hover fill back"
        );
    }
}

#[gpui::test]
fn a_revealed_row_keeps_its_ring_inside_the_settings_page(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(1000.), px(680.)));
    settle(cx);
    let (ring, _) = installed_ring(cx);
    let row_height = appearance::ui_size(30.);
    fn page_offset(cx: &mut VisualTestContext, app: &Entity<TestApp>) -> Pixels {
        cx.read(|cx| app.read(cx).theme_editor.page_scroll().offset().y)
    }
    fn list_offset(cx: &mut VisualTestContext, app: &Entity<TestApp>) -> Pixels {
        cx.read(|cx| {
            app.read(cx)
                .theme_editor
                .rows_scroll()
                .0
                .borrow()
                .base_handle
                .offset()
                .y
        })
    }
    fn scroll_page(cx: &mut VisualTestContext, app: &Entity<TestApp>, y: Pixels) {
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.theme_editor
                    .page_scroll()
                    .set_offset(gpui::point(Pixels::ZERO, y));
                app.notify_settings_page(cx);
            })
        });
        native_frame(cx);
    }
    fn flush(cx: &mut VisualTestContext, app: &Entity<TestApp>, selector: &str, bottom: bool) {
        let viewport = bounds(cx, "settings-scroll".into());
        let target = bounds(cx, selector.into());
        let delta = if bottom {
            viewport.bottom() - target.bottom()
        } else {
            viewport.top() - target.top()
        };
        let offset = page_offset(cx, app);
        scroll_page(cx, app, offset + delta);
        let target = bounds(cx, selector.into());
        let edge = if bottom {
            target.bottom()
        } else {
            target.top()
        };
        let wanted = if bottom {
            viewport.bottom()
        } else {
            viewport.top()
        };
        assert_eq!(edge, wanted, "{selector} is flush against the page's edge");
    }
    fn focus(cx: &mut VisualTestContext, app: &Entity<TestApp>, id: u32, action: usize) {
        let drawn = settings_widgets::page_shows(cx, format!("custom-theme-{id}").leak());
        cx.update(|window, cx| {
            let editor = &app.read(cx).theme_editor;
            if drawn {
                let handle = editor.row_focus(id, cx);
                State::focus_row_action(&handle, RowFocus::Action(action), window, cx)
            } else {
                editor.action_focus(id, action, cx).focus(window, cx)
            }
        });
        native_frame(cx);
    }
    fn assert_revealed(
        cx: &mut VisualTestContext,
        selector: String,
        row: String,
        ring: gpui_kit::component::FocusRing,
        edge: Option<bool>,
    ) {
        let (footprint, ring_width) = (ring.gap + ring.width, ring.width);
        let viewport = bounds(cx, "settings-scroll".into());
        let button = bounds(cx, selector.clone());
        let row = bounds(cx, row);
        let ring = button.dilate(footprint);
        assert!(
            holds(viewport, ring),
            "{selector}: the ring {ring:?} lies inside the page's viewport {viewport:?}"
        );
        let quads = painted_quads(cx);
        let drawn = PaintedRing::around(&quads, button, footprint);
        for (side, band) in drawn.edges(ring_width) {
            assert!(
                drawn.shows(band),
                "{selector}: the ring's {side} edge {band:?} is painted whole: {:?}",
                drawn.parts
            );
        }
        match edge {
            Some(true) => assert_eq!(
                row.bottom() + footprint,
                viewport.bottom(),
                "{selector}: bottom room"
            ),
            Some(false) => assert_eq!(
                row.top() - footprint,
                viewport.top(),
                "{selector}: top room"
            ),
            None => {}
        }
    }

    seed_themes(cx, &app, 4);
    let card = bounds(cx, "custom-themes-card".into());
    flush(cx, &app, "custom-theme-4", true);
    let stand = page_offset(cx, &app);
    focus(cx, &app, 3, 2);
    assert_eq!(
        page_offset(cx, &app),
        stand,
        "a row that fits moves nothing"
    );
    let (_, focused) = key_frames(
        cx,
        "tab",
        |_, _| (),
        |window, cx| focused_row(&app, window, cx),
    );
    assert_eq!(focused, Some((3, 0)));
    assert_revealed(
        cx,
        "edit-custom-theme-4".into(),
        "custom-theme-4".into(),
        ring,
        Some(true),
    );
    let away = page_offset(cx, &app) - px(10.);
    scroll_page(cx, &app, away);
    settle(cx);
    assert_eq!(page_offset(cx, &app), away, "the reveal is not repeated");
    flush(cx, &app, "custom-theme-1", false);
    focus(cx, &app, 2, 0);
    let (_, focused) = key_frames(
        cx,
        "shift-tab",
        |_, _| (),
        |window, cx| focused_row(&app, window, cx),
    );
    assert_eq!(focused, Some((0, 2)));
    assert_revealed(
        cx,
        "delete-custom-theme-1".into(),
        "custom-theme-1".into(),
        ring,
        Some(false),
    );

    seed_themes(cx, &app, 32);
    cx.update(|_, cx| {
        app.read(cx)
            .theme_editor
            .rows_scroll()
            .scroll_to_item(0, ScrollStrategy::Top)
    });
    native_frame(cx);
    flush(cx, &app, "custom-themes-rows-box", true);
    assert!(!settings_widgets::page_shows(cx, "custom-theme-32"));
    focus(cx, &app, 32, 2);
    assert_eq!(
        list_offset(cx, &app),
        -row_height * 24.,
        "the list lands on its last boundary, as `rows_off_boundary` judged"
    );
    assert!(
        cx.debug_bounds("custom-themes-ring-room-bottom").is_none(),
        "so the revealing frame draws no strip"
    );
    assert_revealed(
        cx,
        "delete-custom-theme-32".into(),
        "custom-theme-32".into(),
        ring,
        Some(true),
    );
    flush(cx, &app, "custom-themes-rows-box", false);
    assert!(!settings_widgets::page_shows(cx, "custom-theme-1"));
    focus(cx, &app, 1, 0);
    assert_eq!(
        list_offset(cx, &app),
        Pixels::ZERO,
        "the list lands on its first boundary"
    );
    assert!(
        cx.debug_bounds("custom-themes-ring-room-top").is_none(),
        "with no strip"
    );
    assert_revealed(
        cx,
        "edit-custom-theme-1".into(),
        "custom-theme-1".into(),
        ring,
        Some(false),
    );

    seed_themes(cx, &app, 4);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.show_projects(window, cx);
            app.show_settings(window, cx);
        })
    });
    settle(cx);
    assert_eq!(page_offset(cx, &app), Pixels::ZERO);
    assert_eq!(bounds(cx, "custom-themes-card".into()).origin, card.origin);
}

#[gpui::test]
fn your_themes_actions_carry_their_accessible_names(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    let harbor = CustomTheme::from_base(7, "Harbor", ThemeChoice::Nord);
    cx.update(|_, cx| app.update(cx, |app, cx| app.set_custom_themes(vec![harbor], cx)));
    settle(cx);
    let expected = [
        ("custom-themes-new", "New theme…"),
        ("custom-themes-import", "Import a theme file"),
        ("edit-custom-theme-7", "Edit Harbor theme"),
        ("export-custom-theme-7", "Export Harbor theme"),
        ("delete-custom-theme-7", "Delete Harbor theme"),
    ];
    for (selector, _) in expected {
        assert!(
            settings_widgets::page_shows(cx, selector),
            "{selector} is drawn"
        );
    }
    let names: std::collections::HashSet<(String, String)> = cx
        .read(|cx| app.read(cx).theme_editor.action_names.borrow().clone())
        .into_iter()
        .collect();
    assert_eq!(
        names,
        expected
            .map(|(selector, name)| (selector.to_owned(), name.to_owned()))
            .into()
    );
}
