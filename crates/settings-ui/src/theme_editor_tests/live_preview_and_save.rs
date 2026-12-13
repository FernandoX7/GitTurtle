use super::*;
use appearance::custom::{ReadabilityBackground, ReadabilityForeground, ReadabilityMeasure};
use core::prelude::v1::test;

#[gpui::test]
fn new_edit_save_cancel_and_delete_follow_the_saved_selection(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let initial = applied(cx);
    click(cx, "custom-themes-new");
    let form = form(cx, &app);
    cx.update(|window, cx| {
        form.update(cx, |form, cx| {
            form.choose_base(ThemeChoice::Nord, window, cx)
        })
    });
    next_frame(cx);
    assert_eq!(cx.read(|cx| form.read(cx).base), ThemeChoice::Nord);
    assert_eq!(
        applied(cx),
        ThemeChoice::Nord.palette(),
        "an unedited draft follows its base"
    );

    type_hex(cx, &form, TokenKind::Accent, "#12AB34");
    next_frame(cx);
    let draft = cx.read(|cx| form.read(cx).draft);
    assert_eq!(draft.accent, 0x12ab34);
    assert_eq!(applied(cx), draft, "the window shows the draft");

    cx.update(|window, cx| {
        form.read(cx)
            .name
            .clone()
            .update(cx, |input, cx| input.replace_all("Harbor", window, cx))
    });
    settle(cx);
    click(cx, "theme-editor-save");
    wait_for(cx, &app, |cx| {
        cx.read(|cx| app.read(cx).theme_editor.form.is_none())
    });
    let saved = preferences::Preferences::load();
    let theme = saved
        .custom_themes
        .iter()
        .find(|theme| theme.name == "Harbor")
        .expect("the saved theme is in the loaded preferences")
        .clone();
    assert_eq!(theme.base, ThemeChoice::Nord);
    assert_eq!(theme.palette, draft);
    wait_for(cx, &app, |cx| {
        cx.read(|cx| {
            app.read(cx).settings.theme == ThemeSelection::Custom(theme.id)
                && !app.read(cx).theme_editor.save_pending()
        })
    });
    assert_eq!(applied(cx), draft, "the saved theme stays applied");
    assert_ne!(applied(cx), initial);

    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_theme_editor(Some(theme.id), window, cx)
        })
    });
    settle(cx);
    let form = self::form(cx, &app);
    type_hex(cx, &form, TokenKind::Canvas, "000000");
    next_frame(cx);
    assert_eq!(applied(cx).canvas, 0x000000);
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(cx.read(|cx| app.read(cx).theme_editor.form.is_none()));
    assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
    assert_eq!(applied(cx), draft, "Escape re-applied the saved selection");
    drain_preference_writer(cx, &app);
    assert_eq!(
        preferences::Preferences::load().custom_themes,
        vec![theme.clone()],
        "nothing unsaved reached the store"
    );

    cx.update(|window, cx| {
        app.update(cx, |app, cx| app.confirm_delete_theme(theme.id, window, cx))
    });
    settle(cx);
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
    cx.update(|window, cx| {
        window.close_dialog(cx);
        app.update(cx, |app, cx| {
            app.delete_custom_theme(theme.id, None, window, cx)
        })
    });
    wait_for(cx, &app, |cx| {
        cx.read(|cx| app.read(cx).custom_themes.is_empty())
    });
    assert_eq!(
        cx.read(|cx| app.read(cx).settings.theme),
        ThemeSelection::BuiltIn(ThemeChoice::Nord)
    );
    assert_eq!(applied(cx), ThemeChoice::Nord.palette());
    assert!(preferences::Preferences::load().custom_themes.is_empty());
}

#[gpui::test]
fn invalid_values_names_and_readability_warnings(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    click(cx, "custom-themes-new");
    let form = form(cx, &app);
    cx.update(|window, cx| {
        form.update(cx, |form, cx| {
            form.choose_base(ThemeChoice::Daylight, window, cx)
        })
    });
    next_frame(cx);
    assert!(cx.read(|cx| form.read(cx).can_save()));

    let before = cx.read(|cx| form.read(cx).draft);
    type_hex(cx, &form, TokenKind::Panel, "#12zz");
    next_frame(cx);
    cx.read(|cx| {
        let form = form.read(cx);
        assert!(form.row(TokenKind::Panel).invalid);
        assert_eq!(form.draft, before);
        assert!(!form.can_save());
    });
    assert_eq!(applied(cx), before);
    assert!(
        settings_widgets::page_shows(cx, "theme-token-invalid-panel"),
        "the invalid row shows its glyph"
    );
    let glyph = bounds(cx, "theme-token-invalid-panel".into());
    let row = bounds(cx, "theme-token-panel".into());
    let slot = appearance::ui_size(14.);
    assert_eq!(glyph.size, size(slot, slot));
    assert_eq!(glyph.center().y, row.center().y);
    assert_eq!(bounds(cx, "theme-token-invalid-cross".into()), glyph);
    type_hex(
        cx,
        &form,
        TokenKind::Panel,
        &custom::format_hex(before.panel),
    );
    assert!(cx.read(|cx| form.read(cx).can_save()));
    assert!(
        !settings_widgets::page_shows(cx, "theme-token-invalid-panel"),
        "a valid value clears the glyph"
    );

    let name = cx.read(|cx| form.read(cx).name.clone());
    cx.update(|window, cx| name.update(cx, |input, cx| input.replace_all("nord", window, cx)));
    settle(cx);
    let expected = custom::validate_theme_name("nord", &[], None).unwrap_err();
    cx.read(|cx| {
        assert_eq!(form.read(cx).name_error.as_deref(), Some(expected.as_str()));
        assert!(!form.read(cx).can_save());
    });
    assert!(cx.debug_bounds("theme-editor-name-error").is_some());

    let taken = CustomTheme::from_base(4, "Sunrise", ThemeChoice::Daylight);
    cx.update(|_, cx| form.update(cx, |form, _| form.customs = vec![taken.clone()]));
    cx.update(|window, cx| name.update(cx, |input, cx| input.replace_all("SUNRISE", window, cx)));
    settle(cx);
    let expected = custom::validate_theme_name("SUNRISE", &[taken], None).unwrap_err();
    assert_eq!(
        cx.read(|cx| form.read(cx).name_error.clone()),
        Some(expected)
    );
    cx.update(|window, cx| name.update(cx, |input, cx| input.replace_all("Paper", window, cx)));
    settle(cx);

    let selected = cx.read(|cx| form.read(cx).draft.selected);
    type_hex(cx, &form, TokenKind::Muted, &custom::format_hex(selected));
    next_frame(cx);
    let (warnings, can_save) = cx.read(|cx| {
        let form = form.read(cx);
        (form.warnings.clone(), form.can_save())
    });
    assert!(can_save, "warnings never block Save");
    assert_eq!(
        warnings,
        cx.read(|cx| form.read(cx).draft.readability_issues())
    );
    let issue = warnings
        .iter()
        .find(|issue| {
            issue.foreground == ReadabilityForeground::Token(TokenKind::Muted)
                && issue.background == ReadabilityBackground::Token(TokenKind::Selected)
        })
        .expect("muted on selected is reported");
    let text = issue.to_string();
    assert!(text.starts_with("Muted text on Selected 1.0:1"), "{text}");
    assert!(text.ends_with("needs 4.5:1"), "{text}");
    for index in 0..warnings.len() {
        let selector: &'static str = format!("theme-warning-{index}").leak();
        assert!(
            cx.debug_bounds(selector).is_some(),
            "warning {index} is listed"
        );
    }
    assert!(cx.debug_bounds("theme-editor-save").is_some());
}

#[gpui::test]
fn a_burst_of_edits_applies_once_per_frame_without_a_worker_job(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    click(cx, "custom-themes-new");
    let form = form(cx, &app);
    next_frame(cx);
    let idle = submissions(cx, &app);
    let before = cx.read(|cx| app.read(cx).theme_editor.preview_applications);
    let inputs = cx.read(|cx| {
        [
            TokenKind::Canvas,
            TokenKind::Panel,
            TokenKind::Accent,
            TokenKind::Added,
            TokenKind::Hunk,
        ]
        .map(|kind| form.read(cx).row(kind).hex.clone())
    });
    cx.update(|window, cx| {
        for (index, input) in inputs.iter().enumerate() {
            let text = format!("#10{index:02}20");
            input.update(cx, |input, cx| input.replace_all(text, window, cx));
        }
    });
    cx.run_until_parked();
    assert_eq!(
        cx.read(|cx| app.read(cx).theme_editor.preview_applications),
        before + 1,
        "the first edit of a burst applies in its handler"
    );
    assert_eq!(
        applied(cx).canvas,
        0x100020,
        "the keystroke's own render already shows the first edit"
    );
    next_frame(cx);
    let draft = cx.read(|cx| form.read(cx).draft);
    assert_eq!(draft.hunk, 0x100420);
    assert_eq!(
        cx.read(|cx| app.read(cx).theme_editor.preview_applications),
        before + 2,
        "the other four edits apply once, at the frame"
    );
    assert_eq!(applied(cx), draft);
    next_frame(cx);
    assert_eq!(
        cx.read(|cx| app.read(cx).theme_editor.preview_applications),
        before + 2,
        "an idle frame applies nothing"
    );
    cx.update(|window, cx| {
        inputs[0].update(cx, |input, cx| input.replace_all("#101020", window, cx))
    });
    cx.run_until_parked();
    assert_eq!(applied(cx).canvas, 0x101020);
    next_frame(cx);
    assert_eq!(
        cx.read(|cx| app.read(cx).theme_editor.preview_applications),
        before + 3,
        "one edit is one application"
    );
    assert_eq!(
        submissions(cx, &app),
        idle,
        "the preview submitted a worker job"
    );
}

#[gpui::test]
fn rows_keep_their_geometry_and_the_dialog_fills_the_window(cx: &mut TestAppContext) {
    let (app, cx) = open_at_rest(cx);
    for (viewport, wide) in [
        (size(px(1000.), px(680.)), false),
        (size(px(1440.), px(900.)), true),
    ] {
        cx.simulate_resize(viewport);
        cx.update(|window, cx| app.update(cx, |app, cx| app.open_theme_editor(None, window, cx)));
        settle(cx);
        let form = form(cx, &app);
        next_frame(cx);
        assert_eq!(cx.read(|cx| form.read(cx).wide), wide);
        assert_at_rest(cx, "theme-editor-save");
        let row = appearance::ui_size(30.);
        for (index, group) in TokenGroup::ALL.into_iter().enumerate() {
            let label = bounds(cx, format!("theme-group-{index}"));
            assert_eq!(
                label.size.height,
                appearance::ui_size(22.),
                "{} label at {viewport:?}",
                group.label()
            );
            let mut previous: Option<Bounds<Pixels>> = None;
            for kind in TokenKind::ALL.iter().filter(|kind| kind.group() == group) {
                let bounds = bounds(cx, format!("theme-token-{}", kind.key()));
                assert_eq!(
                    bounds.size.height,
                    row,
                    "{} row at {viewport:?}",
                    kind.label()
                );
                let above = previous.map_or(label.bottom(), |previous| previous.bottom());
                assert_eq!(
                    bounds.top(),
                    above,
                    "{} follows its predecessor directly at {viewport:?}",
                    kind.label()
                );
                previous = Some(bounds);
            }
        }
        let name = bounds(cx, "theme-editor-name".into());
        let base = bounds(cx, "theme-editor-base".into());
        assert_eq!(base.size.height, appearance::ui_size(28.));
        assert_eq!(
            name.size.height, base.size.height,
            "Name is as tall as Base"
        );
        let inset = px(2. * 8.) + px(2. * 1.);
        let hex = cx.read(|cx| {
            form.read(cx)
                .row(TokenKind::ALL[0])
                .hex
                .read(cx)
                .input_bounds()
        });
        assert_eq!(hex.size.width, ThemeForm::hex_width() - inset);
        let fit = cx.update(|window, _| ThemeForm::hex_fit_width(window));
        assert!(
            hex.size.width + inset >= fit,
            "seven characters and the caret fit the hex field: {:?} < {fit:?}",
            hex.size.width + inset
        );

        let scroll = cx.read(|cx| form.read(cx).column.scroll().clone());
        assert!(
            scroll.max_offset().y > px(0.),
            "the token column scrolls at {viewport:?}"
        );
        let body = bounds(cx, "theme-editor-body".into());
        let track = bounds(cx, "theme-editor-scrollbar".into());
        assert_eq!(track.size.width, Scrollbar::width());
        assert_eq!(
            track.right(),
            body.right(),
            "the track is at the column's edge"
        );
        assert_eq!(track.top(), body.top());
        assert_eq!(track.size.height, body.size.height);
        let last = bounds(cx, format!("theme-token-{}", TokenKind::ALL[0].key()));
        assert!(
            last.right() <= track.left(),
            "rows end before the track: {:?} > {:?}",
            last.right(),
            track.left()
        );

        let editor = bounds(cx, "theme-editor".into());
        assert_eq!(
            editor.size.height,
            cx.update(|window, cx| ThemeForm::max_height(window, cx)),
            "the form is capped at {viewport:?}"
        );

        cx.simulate_keystrokes("escape");
        settle(cx);
        assert!(cx.read(|cx| app.read(cx).theme_editor.form.is_none()));
    }
}

#[gpui::test]
fn the_panel_ends_16_px_above_the_status_bar_at_every_text_size(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    for viewport in [size(px(1000.), px(680.)), size(px(1440.), px(900.))] {
        cx.simulate_resize(viewport);
        for text_size in [11, 13, 14, 15, 18] {
            cx.update(|window, cx| {
                app.update(cx, |app, _| app.settings.interface_text_size = text_size);
                appearance::apply_text_sizes(text_size, 12, window, cx);
                app.update(cx, |app, cx| app.open_theme_editor(None, window, cx));
            });
            settle(cx);
            let form = form(cx, &app);
            next_frame(cx);
            let scroll = cx.read(|cx| form.read(cx).column.scroll().clone());
            assert!(
                scroll.max_offset().y > px(0.),
                "the rows overflow at {text_size} pt in {viewport:?}"
            );
            let panel = panel_bounds(cx);
            let save = bounds(cx, "theme-editor-save".into());
            assert_eq!(
                panel.bottom(),
                save.bottom() + px(16. + 1.),
                "the panel ends under Save by its padding and border"
            );
            let status = status_bar_top(cx);
            let clearance = status - panel.bottom();
            assert_eq!(
                clearance,
                px(16.),
                "at {text_size} pt in {viewport:?} the panel ends {clearance:?} above the status bar"
            );

            cx.simulate_keystrokes("escape");
            settle(cx);
            assert!(cx.read(|cx| app.read(cx).theme_editor.form.is_none()));
        }
    }
}

fn modeled_panel(
    viewport: Pixels,
    frame: WindowFrame,
    size: u8,
    scale: f32,
) -> (Pixels, Pixels, Pixels) {
    let snap = |length: Pixels| px(((f32::from(length) * scale).abs() - 0.5).ceil() / scale);
    let ui = |base: f32| px(base * (f32::from(size) / 13.));
    let (rem, status_bar) = (ui(13.), ui(STATUS_BAR_HEIGHT));
    let room = appearance::BUTTON_FOCUS_RING.gap + appearance::BUTTON_FOCUS_RING.width;
    let form = snap(ThemeForm::max_height_for(
        viewport, frame, rem, status_bar, room, snap,
    ));
    let top = frame.padding_top + snap((viewport - frame.padding_top - frame.padding_bottom) / 10.);
    let bottom = top
        + px(1. + 16.)
        + snap(rem)
        + snap(rem * 0.5)
        + form
        + snap(super::DIALOG_FOOTER_GAP - room)
        + px(1.);
    let status = viewport - frame.padding_bottom - frame.border_bottom - snap(status_bar);
    (top, bottom, status)
}

#[test]
fn the_cap_leaves_16_px_under_the_panel_at_scale_1_and_2() {
    let frames = [
        WindowFrame::new(Edges::default(), Decorations::Server),
        WindowFrame::new(
            Edges::all(px(20.)),
            Decorations::Client {
                tiling: Tiling::default(),
            },
        ),
    ];
    for frame in frames {
        for scale in [1., 2.] {
            for viewport in [px(675.), px(680.), px(900.)] {
                for size in [11_u8, 13, 14, 15, 18] {
                    let (_, bottom, status) = modeled_panel(viewport, frame, size, scale);
                    assert_eq!(
                        status - bottom,
                        px(16.),
                        "at {size} pt and scale {scale} in a window {viewport:?} tall in {frame:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn the_cap_keeps_the_panel_inside_client_decorations() {
    let paddings = Edges::all(px(20.));
    let untiled = WindowFrame::new(
        paddings,
        Decorations::Client {
            tiling: Tiling::default(),
        },
    );
    assert_eq!(
        untiled,
        WindowFrame {
            padding_top: px(20.),
            padding_bottom: px(20.),
            border_bottom: px(1.),
        }
    );
    for viewport in [px(680.), px(900.)] {
        for scale in [1., 2.] {
            for size in [13_u8, 18] {
                let (top, bottom, status) = modeled_panel(viewport, untiled, size, scale);
                let context =
                    format!("at {size} pt and scale {scale} in a window {viewport:?} tall");
                assert!(
                    top >= paddings.top,
                    "the panel opens inside the frame {context}"
                );
                assert!(
                    bottom <= viewport - paddings.bottom - px(1.),
                    "the panel ends inside the frame {context}"
                );
                assert!(
                    status - bottom >= px(16.),
                    "the panel ends {:?} above the status bar {context}",
                    status - bottom
                );
            }
        }
    }
    let tiled = WindowFrame::new(
        Edges {
            bottom: px(0.),
            ..paddings
        },
        Decorations::Client {
            tiling: Tiling {
                bottom: true,
                ..Tiling::default()
            },
        },
    );
    assert_eq!(
        (tiled.padding_bottom, tiled.border_bottom),
        (px(0.), px(0.))
    );
    assert_eq!(
        WindowFrame::new(Edges::default(), Decorations::Server),
        WindowFrame {
            padding_top: px(0.),
            padding_bottom: px(0.),
            border_bottom: px(0.),
        }
    );
}

#[cfg(unix)]
#[gpui::test]
fn a_wrapped_save_error_takes_its_room_from_the_body(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1000.), px(680.)));
    for text_size in [13, 18] {
        cx.update(|window, cx| {
            app.update(cx, |app, _| app.settings.interface_text_size = text_size);
            appearance::apply_text_sizes(text_size, 12, window, cx);
            app.update(cx, |app, cx| app.open_theme_editor(None, window, cx));
        });
        settle(cx);
        let form = form(cx, &app);
        next_frame(cx);
        let panel = panel_bounds(cx);
        let body = bounds(cx, "theme-editor-body".into());
        let footer = bounds(cx, "theme-editor-footer".into());
        let save = bounds(cx, "theme-editor-save".into());
        let room = cx.read(appearance::button_ring_room);
        assert_eq!(
            footer.size.height,
            save.size.height + room,
            "one row of buttons and the ring's room under them"
        );
        assert!(settings_widgets::shown(cx, "theme-editor-error").is_none());

        refuse_a_save(cx, &app, &form);

        let shown = bounds(cx, "theme-editor-error".into());
        let grown = bounds(cx, "theme-editor-footer".into());
        let line = appearance::ui_text(12.) * 1.25;
        assert!(
            shown.size.height >= line * 2. && grown.size.height > footer.size.height,
            "the error wraps to two lines and grows the footer at {text_size} pt: {shown:?} in {grown:?}"
        );
        assert_eq!(
            panel_bounds(cx),
            panel,
            "the panel keeps its outer bounds at {text_size} pt"
        );
        assert_eq!(grown.bottom(), footer.bottom(), "the footer keeps its foot");
        let shrunk = bounds(cx, "theme-editor-body".into());
        assert_eq!(shrunk.top(), body.top());
        assert_eq!(
            body.size.height - shrunk.size.height,
            grown.size.height - footer.size.height,
            "the body gives up the footer's room at {text_size} pt"
        );
        assert!(status_bar_top(cx) - panel.bottom() >= px(16.));

        cx.simulate_keystrokes("escape");
        settle(cx);
        assert!(cx.read(|cx| app.read(cx).theme_editor.form.is_none()));
    }
}

#[gpui::test]
fn the_empty_list_names_every_rule_and_a_step_warning_marks_its_rows(cx: &mut TestAppContext) {
    assert_eq!(NO_READABILITY_WARNINGS, "Every readability rule is met.");
    let (app, cx) = open_app(cx);
    click(cx, "custom-themes-new");
    let form = form(cx, &app);
    next_frame(cx);
    let warnings = cx.read(|cx| form.read(cx).warnings.clone());
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(settings_widgets::page_shows(cx, "theme-editor-no-warnings"));

    let selected = cx.read(|cx| form.read(cx).draft.selected);
    type_hex(cx, &form, TokenKind::Hover, &custom::format_hex(selected));
    next_frame(cx);
    let warnings = cx.read(|cx| form.read(cx).warnings.clone());
    assert!(
        matches!(
            warnings.as_slice(),
            [issue] if issue.measure == ReadabilityMeasure::Step
        ),
        "{warnings:?}"
    );
    assert!(!settings_widgets::page_shows(
        cx,
        "theme-editor-no-warnings"
    ));
    for kind in TokenKind::ALL {
        let selector: &'static str = format!("theme-token-warning-{}", kind.key()).leak();
        assert_eq!(
            settings_widgets::page_shows(cx, selector),
            matches!(
                kind,
                TokenKind::Canvas
                    | TokenKind::Panel
                    | TokenKind::Subtle
                    | TokenKind::Hover
                    | TokenKind::Selected
                    | TokenKind::Accent
            ),
            "the {} row's glyph",
            kind.label()
        );
    }
}

#[gpui::test]
fn the_side_column_shows_a_scrollbar_only_while_it_overflows(cx: &mut TestAppContext) {
    let (app, cx) = open_at_rest(cx);
    cx.simulate_resize(size(px(1440.), px(900.)));
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_theme_editor(None, window, cx)));
    settle(cx);
    let form = form(cx, &app);
    next_frame(cx);
    assert!(cx.read(|cx| form.read(cx).wide));
    let side_scroll = cx.read(|cx| form.read(cx).side.scroll().clone());
    let fits = |cx: &mut VisualTestContext| {
        let side = bounds(cx, "theme-editor-side".into());
        let preview = bounds(cx, "theme-editor-preview".into());
        assert_eq!(side_scroll.max_offset().y, Pixels::ZERO);
        assert!(cx.debug_bounds("theme-editor-side-scrollbar").is_none());
        assert_eq!(side.size.width, px(300.));
        assert_eq!(preview.size.width, px(300.));
    };
    fits(cx);

    let original = cx.read(|cx| form.read(cx).draft);
    let mut gray = original;
    for kind in TokenKind::ALL {
        gray.set(kind, 0x808080);
    }
    for _ in 0..3 {
        if next_frame(cx) == 0 {
            break;
        }
    }
    assert_eq!(
        next_frame(cx),
        0,
        "no frame is asked for while nothing changes"
    );
    cx.update(|window, cx| {
        form.update(cx, |form, cx| {
            form.warnings = gray.readability_issues();
            cx.notify();
        });
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
    assert!(side_scroll.max_offset().y > Pixels::ZERO);
    assert!(
        cx.debug_bounds("theme-editor-side-scrollbar").is_none(),
        "the frame that lays the overflow out draws no track"
    );
    assert_eq!(next_frame(cx), 1, "and asks for the next frame");
    assert!(cx.debug_bounds("theme-editor-side-scrollbar").is_some());

    for kind in TokenKind::ALL {
        type_hex(cx, &form, kind, "#808080");
    }
    let count = cx.read(|cx| form.read(cx).warnings.len());
    assert!(count > 17, "{count} warnings");
    assert!(
        side_scroll.max_offset().y > Pixels::ZERO,
        "the column overflows"
    );
    let side = bounds(cx, "theme-editor-side".into());
    let track = bounds(cx, "theme-editor-side-scrollbar".into());
    assert_eq!(track.size.width, Scrollbar::width());
    assert_eq!(track.right(), side.right(), "the track is at its edge");
    assert_eq!(track.top(), side.top());
    assert_eq!(track.size.height, side.size.height);
    assert_eq!(side.size.width, px(300.) + Scrollbar::width());
    let preview = bounds(cx, "theme-editor-preview".into());
    let last = bounds(cx, format!("theme-warning-{}", count - 1));
    assert_eq!(preview.size.width, px(300.), "the content keeps its width");
    assert_eq!(preview.left(), side.left());
    assert!(last.right() <= track.left());

    for kind in TokenKind::ALL {
        type_hex(cx, &form, kind, &custom::format_hex(original.get(kind)));
    }
    fits(cx);
}

#[gpui::test]
fn the_alert_opens_at_rest_under_reduce_motion(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1440.), px(900.)));
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_theme_editor(None, window, cx)));
    let opening = cx
        .debug_bounds("theme-editor-save")
        .expect("the update that opens the editor draws its alert");
    for _ in 0..3 {
        if next_frame(cx) == 0 {
            break;
        }
    }
    assert_eq!(next_frame(cx), 0, "nothing asks for a frame");
    assert_eq!(
        bounds(cx, "theme-editor-save".into()),
        opening,
        "the first frame draws the alert at rest"
    );
}

#[gpui::test]
fn the_alert_asks_for_no_frame_once_it_has_slid_in(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    assert!(!cx.update(|_, cx| cx.reduce_motion()), "default motion");
    cx.simulate_resize(size(px(1440.), px(900.)));
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_theme_editor(None, window, cx)));
    let opening = cx
        .debug_bounds("theme-editor-save")
        .expect("the update that opens the editor draws its alert");
    cx.executor().advance_clock(
        *gpui_kit::component::dialog::ANIMATION_DURATION + std::time::Duration::from_millis(50),
    );
    for _ in 0..3 {
        if next_frame(cx) == 0 {
            break;
        }
    }
    assert_eq!(
        next_frame(cx),
        0,
        "the alert asks for no frame once it is at rest"
    );
    let rested = bounds(cx, "theme-editor-save".into());
    let travel = rested.top() - opening.top();
    assert!(
        travel > px(0.) && travel <= px(900. / 10.),
        "the alert slides down into place from at most a tenth of the window above: from {opening:?} to {rested:?}"
    );
}

#[gpui::test]
fn warnings_past_the_side_column_are_out_of_reach(cx: &mut TestAppContext) {
    use gpui::accesskit::{Node, Rect};

    let (app, cx) = open_app(cx);
    cx.simulate_resize(size(px(1440.), px(900.)));
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_theme_editor(None, window, cx)));
    cx.run_until_parked();
    let form = form(cx, &app);
    for kind in TokenKind::ALL {
        type_hex(cx, &form, kind, "#808080");
    }
    let count = cx.read(|cx| form.read(cx).warnings.len());
    written::forget();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    let scale = cx.update(|window, _| f64::from(window.scale_factor()));
    let physical = |bounds: Bounds<Pixels>| Rect {
        x0: f64::from(f32::from(bounds.left())) * scale,
        y0: f64::from(f32::from(bounds.top())) * scale,
        x1: f64::from(f32::from(bounds.right())) * scale,
        y1: f64::from(f32::from(bounds.bottom())) * scale,
    };
    let window = physical(Bounds::new(
        point(px(0.), px(0.)),
        size(px(1440.), px(900.)),
    ));
    let meets = |a: Rect, b: Rect| !a.intersect(b).is_empty();
    let column = physical(bounds(cx, "theme-editor-side".into())).intersect(window);
    let warnings: Vec<Rect> = (0..count)
        .map(|index| physical(bounds(cx, format!("theme-warning-{index}"))))
        .collect();
    assert!(
        warnings.iter().any(|warning| !meets(*warning, column)),
        "{count} warnings run past the column's visible bottom at {}",
        column.y1
    );
    let mut tree = written::Assembly::default().written("theme-editor-warnings", None);
    if !tree.has("theme-editor-warnings") {
        tree = tree.written("theme-editor-side", None);
        let mut group = Node::new(Role::Group);
        group.set_label("Readability warnings");
        group.set_bounds(physical(bounds(cx, "theme-editor-warnings".into())));
        tree = tree.node("theme-editor-warnings", group, Some("theme-editor-side"));
    }
    for (index, bounds) in warnings.iter().enumerate() {
        let mut warning = Node::new(Role::Label);
        warning.set_label(format!("warning {index}"));
        warning.set_bounds(*bounds);
        tree = tree.node(
            &format!("theme-warning-{index}"),
            warning,
            Some("theme-editor-warnings"),
        );
    }
    let found = reachable(tree.tree(window, None));
    for (index, bounds) in warnings.iter().enumerate() {
        let label = format!("warning {index}");
        if meets(*bounds, column) || !found.iter().any(|node| node.label.as_ref() == Some(&label)) {
            continue;
        }
        let neighbour = [index.checked_sub(1), Some(index + 1)]
            .into_iter()
            .flatten()
            .filter_map(|other| warnings.get(other))
            .any(|other| meets(*other, column));
        assert!(
            neighbour,
            "{label} at {bounds:?} is reached, wholly below the column's visible bottom at {}",
            column.y1
        );
    }
}

#[gpui::test]
fn the_longest_description_clears_the_warning_slot(cx: &mut TestAppContext) {
    const LONGEST: &str = "Primary buttons, focus rings, the caret and active list borders.";
    const WIDTH_AT_11_PX: f32 = 301.53;
    assert_eq!(
        TokenKind::Accent.description(),
        LONGEST,
        "re-measure WIDTH_AT_11_PX after a copy change"
    );
    assert!(
        TokenKind::ALL
            .iter()
            .all(|kind| kind.description().len() <= LONGEST.len()),
        "a longer description needs its own measurement"
    );
    let (app, cx) = open_app(cx);
    cx.simulate_resize(size(px(1000.), px(680.)));
    for size in [13, 18] {
        cx.update(|window, cx| {
            app.update(cx, |app, _| app.settings.interface_text_size = size);
            appearance::apply_text_sizes(size, 12, window, cx);
            app.update(cx, |app, cx| app.open_theme_editor(None, window, cx));
        });
        settle(cx);
        let form = form(cx, &app);
        assert!(!cx.read(|cx| form.read(cx).wide), "stacked");
        let description = bounds(cx, "theme-token-description-accent".into());
        let gap = cx.update(|window, _| window.rem_size() * 0.5);
        let slot = description.right() + gap;
        let end = description.left() + appearance::ui_text(11.) * (WIDTH_AT_11_PX / 11.);
        assert!(
            slot - end >= px(12.),
            "at {size} pt the description ends {:?} before the slot",
            slot - end
        );
        cx.simulate_keystrokes("escape");
        settle(cx);
    }
}

fn rows_built_after(
    cx: &mut VisualTestContext,
    form: &Entity<ThemeForm>,
    act: impl FnOnce(&mut VisualTestContext),
) -> Vec<TokenKind> {
    let renders = |cx: &mut VisualTestContext| -> Vec<(TokenKind, usize)> {
        cx.read(|cx| {
            form.read(cx)
                .rows
                .iter()
                .map(|row| (row.kind, row.view.read(cx).renders))
                .collect()
        })
    };
    let before = renders(cx);
    act(cx);
    cx.run_until_parked();
    renders(cx)
        .into_iter()
        .zip(before)
        .filter(|((_, after), (_, before))| after > before)
        .map(|((kind, _), _)| kind)
        .collect()
}

#[gpui::test]
fn a_hex_keystroke_builds_its_row_and_replays_the_others(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    cx.update(|window, _| window.activate_window());
    settle(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    click(cx, "custom-themes-new");
    let form = form(cx, &app);
    next_frame(cx);
    mouse_away(cx);
    let kind = TokenKind::ALL[4];
    let other = TokenKind::ALL[9];
    let hex = cx.read(|cx| form.read(cx).row(kind).hex.clone());
    let picker = cx.read(|cx| form.read(cx).row(other).picker.clone());
    cx.update(|window, cx| hex.read(cx).focus_handle(cx).focus(window, cx));
    settle(cx);
    cx.simulate_input("6");
    settle(cx);
    cx.simulate_input("6");
    settle(cx);
    assert!(cx.read(|cx| form.read(cx).row(kind).invalid));

    let before = cx.read(|cx| hex.read(cx).value().to_string());
    let built = rows_built_after(cx, &form, |cx| cx.simulate_input("7"));
    let after = cx.read(|cx| hex.read(cx).value().to_string());
    assert!(
        after.len() == before.len() + 1 && after.contains("67"),
        "the key reached the field: {before:?} -> {after:?}"
    );
    assert_eq!(built, vec![kind], "the keystroke builds its row alone");

    let built = rows_built_after(cx, &form, |cx| {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(600));
    });
    assert_eq!(built, vec![kind], "a caret blink builds its row alone");

    let built = rows_built_after(cx, &form, |cx| {
        cx.update(|_, cx| picker.update(cx, |_, cx| cx.notify()));
    });
    assert_eq!(built, vec![other], "a picker change builds its row alone");

    let built = rows_built_after(cx, &form, draw_once);
    assert!(
        built.is_empty(),
        "an idle frame replays every row: {built:?}"
    );
}

#[gpui::test]
fn exporting_and_importing_round_trips_a_theme_without_applying_it(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    let theme = with_active_harbor(cx, &app);
    let fixture = tempfile::tempdir().unwrap();
    let destination = fixture.path().join("harbor.gitturtle-theme.json");

    let hold = hold_preference_executor(cx, &app);
    let (notice, error) = export_to(cx, &app, 7, Some(destination.clone()), Some(hold));
    assert_eq!(error, None);
    let notice = notice.expect("the card reports the written path");
    assert!(notice.contains("Harbor"), "{notice}");
    assert!(
        notice.contains(&written_path_text(&destination)),
        "{notice}"
    );
    assert!(
        notice.contains("harbor.gitturtle-theme.json"),
        "the file name survives the clamp: {notice}"
    );
    assert_eq!(std::fs::read(&destination).unwrap(), theme.to_document());
    assert_eq!(std::fs::read_dir(fixture.path()).unwrap().count(), 1);

    let applied_before = applied(cx);
    let hold = hold_preference_executor(cx, &app);
    let (notice, error) = import_file(cx, &app, Some(destination), Some(hold));
    assert_eq!(error, None);
    let notice = notice.expect("the card reports the import");
    assert!(notice.contains("Harbor (imported)"), "{notice}");
    let (themes, selection, highlighted) = cx.read(|cx| {
        let app = app.read(cx);
        (
            app.custom_themes.clone(),
            app.settings.theme,
            app.theme_editor.imported,
        )
    });
    assert_eq!(themes.len(), 2);
    assert_eq!(themes[0], theme);
    assert_eq!(themes[1].name, "Harbor (imported)");
    assert_eq!(themes[1].palette, theme.palette);
    assert_eq!(themes[1].base, theme.base);
    assert_eq!(
        highlighted,
        Some(themes[1].id),
        "the new row is highlighted"
    );
    assert_eq!(selection, ThemeSelection::Custom(7));
    assert_eq!(applied(cx), applied_before);
    settle(cx);
    assert!(settings_widgets::page_shows(cx, "export-custom-theme-8"));
}

#[gpui::test]
fn cancelling_is_quiet_and_an_unwritable_destination_reports_its_failure(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    let theme = with_active_harbor(cx, &app);

    assert_eq!(export_to(cx, &app, 7, None, None), (None, None));
    assert_eq!(import_file(cx, &app, None, None), (None, None));
    assert_eq!(
        cx.read(|cx| app.read(cx).custom_themes.clone()),
        vec![theme]
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let fixture = tempfile::tempdir().unwrap();
        let locked = fixture.path().join("locked");
        std::fs::create_dir(&locked).unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o500)).unwrap();
        let (notice, error) = export_to(cx, &app, 7, Some(locked.join("harbor.json")), None);
        let entries = std::fs::read_dir(&locked).unwrap().count();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(notice, None);
        let error = error.expect("the card reports the refused destination");
        assert!(error.starts_with("Could not export “Harbor”:"), "{error}");
        assert_eq!(entries, 0, "no partial or temporary file is left behind");
    }
}

#[gpui::test]
fn refused_documents_name_their_problem_and_change_nothing(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    let theme = with_active_harbor(cx, &app);
    let fixture = tempfile::tempdir().unwrap();
    let sunset = CustomTheme::from_base(1, "Sunset", ThemeChoice::Nord);
    let document = |edit: fn(&str) -> String| {
        let text = String::from_utf8(sunset.to_document()).expect("valid utf-8");
        edit(&text).into_bytes()
    };
    let write = |name: &str, bytes: Vec<u8>| {
        let path = fixture.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    };

    let mut cases: Vec<(&str, PathBuf, String)> = vec![
        (
            "65 KiB file",
            write("large.json", vec![b' '; 65 * 1024]),
            "This theme file is larger than 64 KiB, the most GitTurtle imports.".into(),
        ),
        (
            "a folder",
            fixture.path().to_path_buf(),
            "A theme file must be a regular file; this one is a folder.".into(),
        ),
        (
            "not JSON",
            write("prose.json", b"this is not a theme".to_vec()),
            "This file is not a GitTurtle theme: expected ident at line 1 column 2.".into(),
        ),
        (
            "a newer format version",
            write(
                "newer.json",
                document(|text| text.replacen("\"version\": 1", "\"version\": 2", 1)),
            ),
            "This theme was exported by a newer GitTurtle (format version 2). Update GitTurtle to import it.".into(),
        ),
        (
            "a missing token",
            write(
                "missing.json",
                document(|text| {
                    let mut out: Vec<String> = text
                        .lines()
                        .filter(|line| !line.contains("\"hunk\":"))
                        .map(str::to_owned)
                        .collect();
                    // If the removed line was the final entry before `}`, strip trailing comma above.
                    if let Some(pos) = out.iter().position(|line| line.trim() == "}")
                        && pos > 0
                        && let Some(prev) = out[pos - 1].strip_suffix(',')
                    {
                        out[pos - 1] = prev.to_owned();
                    }
                    out.join("\n")
                }),
            ),
            "The theme file is missing the token “hunk”.".into(),
        ),
        (
            "an unknown key",
            write(
                "unknown.json",
                document(|text| {
                    text.replacen(
                        "\"version\": 1,",
                        "\"version\": 1,\n  \"sparkle\": \"#ffffff\",",
                        1,
                    )
                }),
            ),
            "The theme file has an unknown key “sparkle”.".into(),
        ),
    ];
    #[cfg(unix)]
    {
        let target = write("target.json", sunset.to_document());
        let link = fixture.path().join("linked.json");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        cases.push((
            "a symbolic link",
            link,
            "A theme file must be a regular file; this one is a symbolic link.".into(),
        ));
    }

    for (what, path, expected) in cases {
        let (notice, error) = import_file(cx, &app, Some(path), None);
        assert_eq!(notice, None, "{what}");
        assert_eq!(error, Some(expected), "{what}");
        let (themes, highlighted) = cx.read(|cx| {
            let app = app.read(cx);
            (app.custom_themes.clone(), app.theme_editor.imported)
        });
        assert_eq!(themes, vec![theme.clone()], "{what} leaves the store alone");
        assert_eq!(highlighted, None, "{what}");
    }

    let valid = write("sunset.json", sunset.to_document());
    let full: Vec<CustomTheme> = (1..=MAX_CUSTOM_THEMES as u32)
        .map(|id| CustomTheme::from_base(id, format!("Theme {id}"), ThemeChoice::Nord))
        .collect();
    cx.update(|_, cx| {
        app.update(cx, |app, cx| app.set_custom_themes(full.clone(), cx));
    });
    settle(cx);
    let (notice, error) = import_file(cx, &app, Some(valid), None);
    assert_eq!(notice, None);
    assert_eq!(
        error,
        Some(format!(
            "Up to {MAX_CUSTOM_THEMES} custom themes can be saved. Delete one before importing another."
        ))
    );
    assert_eq!(cx.read(|cx| app.read(cx).custom_themes.clone()), full);
}

#[gpui::test]
fn an_import_the_full_preference_executor_refuses_changes_nothing(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    let theme = with_active_harbor(cx, &app);
    let fixture = tempfile::tempdir().unwrap();
    let path = fixture.path().join("sunset.json");
    let sunset = CustomTheme::from_base(1, "Sunset", ThemeChoice::Nord);
    std::fs::write(&path, sunset.to_document()).unwrap();
    let (release, wait) = std::sync::mpsc::channel::<()>();
    let (started, running) = std::sync::mpsc::channel::<()>();
    let _running = cx.read(|cx| {
        app.read(cx).preferences_writer.submit(move || {
            started.send(()).unwrap();
            let _ = wait.recv();
            Ok(())
        })
    });
    running.recv().unwrap();
    let _queued: Vec<_> = cx.read(|cx| {
        let writer = &app.read(cx).preferences_writer;
        (0..8).map(|_| writer.submit(|| Ok(()))).collect()
    });

    let (notice, error) = import_file(cx, &app, Some(path), None);
    drop(release);
    assert_eq!(notice, None);
    assert_eq!(
        error.as_deref(),
        Some(
            "Could not read the theme file: Background executor is busy or unavailable. Try again after the current operation finishes."
        )
    );
    let (themes, highlighted) = cx.read(|cx| {
        let app = app.read(cx);
        (app.custom_themes.clone(), app.theme_editor.imported)
    });
    assert_eq!(themes, vec![theme]);
    assert_eq!(highlighted, None);
}

#[gpui::test]
fn a_document_with_an_enormous_base_imports_with_a_bounded_notice(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    let theme = with_active_harbor(cx, &app);
    let fixture = tempfile::tempdir().unwrap();
    let sunset = CustomTheme::from_base(1, "Sunset", ThemeChoice::Nord);
    let text = String::from_utf8(sunset.to_document()).expect("valid utf-8");
    let enormous = "b".repeat(63 * 1024);
    let replaced = text.replacen(
        "\"base\": \"nord\"",
        &format!("\"base\": \"{enormous}\""),
        1,
    );
    assert_ne!(replaced, text, "base field replaced");
    let path = fixture.path().join("enormous-base.json");
    let bytes = replaced.into_bytes();
    assert!(
        bytes.len() < custom::MAX_THEME_DOCUMENT_BYTES,
        "{}",
        bytes.len()
    );
    std::fs::write(&path, bytes).unwrap();

    let (notice, error) = import_file(cx, &app, Some(path), None);
    assert_eq!(error, None);
    let notice = notice.expect("the card reports the import");
    assert!(notice.contains("Imported “Sunset”."), "{notice}");
    assert!(
        notice.len() < 400,
        "the notice stays a sentence, not a document: {} characters",
        notice.chars().count()
    );
    assert!(
        notice.contains(&format!(
            "The base theme “{}…” is not available",
            "b".repeat(custom::MAX_BASE_FRAGMENT_CHARS)
        )),
        "{notice}"
    );
    let themes = cx.read(|cx| app.read(cx).custom_themes.clone());
    assert_eq!(themes.len(), 2);
    assert_eq!(themes[0], theme);
    assert_eq!(themes[1].name, "Sunset");
    assert_eq!(themes[1].base, ThemeChoice::Midnight);
    assert_eq!(themes[1].palette, sunset.palette);
}

#[gpui::test]
fn a_long_name_collision_keeps_the_notice_within_the_card(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    let fixture = tempfile::tempdir().unwrap();
    let long = "a".repeat(128);
    let existing = CustomTheme::from_base(7, long, ThemeChoice::Nord);
    let clamped = format!("{}…", "a".repeat(custom::MAX_MESSAGE_FRAGMENT_CHARS));
    let long_base = "aurora-nine-unknown-base-".repeat(5);
    assert_eq!(long_base.len(), 125);

    for unknown_base in [false, true] {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.set_custom_themes(vec![existing.clone()], cx);
                app.settings.theme = ThemeSelection::Custom(7);
                app.apply_appearance(window, cx);
            })
        });
        settle(cx);
        let mut text = String::from_utf8(existing.to_document()).expect("valid utf-8");
        if unknown_base {
            let updated = text.replacen(
                "\"base\": \"nord\"",
                &format!("\"base\": \"{long_base}\""),
                1,
            );
            assert_ne!(updated, text, "base field replaced");
            text = updated;
        }
        let path = fixture
            .path()
            .join(format!("collision-{unknown_base}.json"));
        std::fs::write(&path, text.into_bytes()).unwrap();

        let (notice, error) = import_file(cx, &app, Some(path), None);
        assert_eq!(error, None);
        let notice = notice.expect("the card reports the import");
        if unknown_base {
            assert!(
                notice.chars().count() <= custom::MAX_NOTICE_CHARS,
                "{} characters: {notice}",
                notice.chars().count()
            );
            assert!(notice.starts_with("Imported “aaaaaaaa"), "{notice}");
            assert!(notice.contains("…”. A theme named “aaaaaaaa"), "{notice}");
            assert!(
                notice.contains("…” already exists, so the imported one was renamed. The base theme “aurora-nine-"),
                "{notice}"
            );
            assert!(
                notice.ends_with("…” is not available in this version of GitTurtle; Midnight is used as the base."),
                "{notice}"
            );
        } else {
            assert_eq!(
                notice,
                format!(
                    "Imported “{clamped}”. A theme named “{clamped}” already exists, so the imported one was renamed."
                )
            );
        }
        let resolved = format!("{} (imported)", "a".repeat(117));
        let quoted_sources = [resolved.as_str(), existing.name.as_str(), &long_base];
        let fragments = notice
            .split('“')
            .skip(1)
            .map(|rest| rest.split('”').next().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(fragments.len(), if unknown_base { 3 } else { 2 });
        for (fragment, source) in fragments.iter().zip(quoted_sources) {
            let kept = fragment
                .strip_suffix('…')
                .expect("a 125-byte string is cut");
            assert!(
                kept.chars().count() >= custom::MIN_MESSAGE_FRAGMENT_CHARS
                    && kept.chars().count() <= custom::MAX_MESSAGE_FRAGMENT_CHARS
                    && kept.len() < source.len()
                    && source.starts_with(kept),
                "{fragment}"
            );
        }
        let themes = cx.read(|cx| app.read(cx).custom_themes.clone());
        assert_eq!(themes.len(), 2);
        assert_eq!(themes[0], existing);
        assert_eq!(themes[1].name, format!("{} (imported)", "a".repeat(117)));
        assert_eq!(
            themes[1].base,
            if unknown_base {
                ThemeChoice::Midnight
            } else {
                ThemeChoice::Nord
            }
        );
        assert_eq!(themes[1].palette, existing.palette);
    }
}
