use super::*;
use core::prelude::v1::test;

fn click_card(
    cx: &mut VisualTestContext,
    app: &Entity<GitTurtle>,
    choice: ThemeChoice,
) -> (Vec<Palette>, usize, usize) {
    let position = bounds(cx, format!("settings-theme-{}", choice as usize)).center();
    cx.simulate_event(MouseDownEvent {
        position,
        modifiers: Modifiers::default(),
        button: MouseButton::Left,
        click_count: 1,
        first_mouse: false,
    });
    let _ = drawn(cx, app);
    let previews_before = preview_renders(cx, app);
    let custom_before: usize = custom_preview_renders(cx, app)
        .into_iter()
        .map(|(_, renders)| renders)
        .sum();
    cx.simulate_event(MouseUpEvent {
        position,
        modifiers: Modifiers::default(),
        button: MouseButton::Left,
        click_count: 1,
    });
    let draws = drawn(cx, app);
    let custom_after: usize = custom_preview_renders(cx, app)
        .into_iter()
        .map(|(_, renders)| renders)
        .sum();
    (
        draws,
        preview_renders(cx, app) - previews_before,
        custom_after - custom_before,
    )
}

/// Builds of the open editor's own miniature so far.
fn draft_renders(cx: &mut VisualTestContext, form: &Entity<ThemeForm>) -> usize {
    cx.read(|cx| form.read(cx).preview_body.read(cx).renders())
}

/// Every live-preview edit and every Settings theme switch costs exactly
/// one whole-window draw, and that draw already shows the new palette.
///
/// The frame, not the palette work, is what this path is measured by
/// (`docs/development/themes/spec.md` §Performance): one whole-window
/// layout, paint and present of Settings with the dialog over it. Three
/// ways to spend a second one are asserted absent here: a frame that still
/// shows the old palette because the draft was applied later, a redundant
/// frame after the coalesced application of a same-frame burst, and the
/// frame a completed preference save asks for when its result changed
/// nothing the window shows.
///
/// `draws` records the palette of every draw. In a test build GPUI draws
/// each dirty window as effects flush, exactly as the platform draws it
/// when a frame is requested, so these are the window's own draws and not
/// the harness's: nothing below forces one. The switch is a real click on
/// the card; GPUI's click machinery calls `Window::refresh` on that mouse
/// up, which bars cached-view reuse for the frame, so the miniature reuse
/// is asserted on the edit frames and the click's rebuild is recorded.
///
/// Two saved themes put a Your themes group in the picker, so the custom
/// miniatures are under the same measurement: an edit of one of them
/// reuses every custom miniature, the edited theme's own included, and its
/// save gives only that theme's miniature the new palette.
#[gpui::test]
fn an_edit_and_a_switch_each_draw_the_window_once(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    cx.update(|window, _| window.activate_window());
    settle(cx);
    // The editor dialog otherwise slides in on the wall clock, its Save
    // moving between the bounds read and the press. Set once the
    // activation has settled: on macOS the window's activation reads
    // the system's setting again (`native_accessibility::sync_preferences`).
    cx.update(|_, cx| cx.set_reduce_motion(true));
    seed_themes(cx, &app, 2);

    // A Settings theme switch. The first save also writes the status line,
    // a visible change that rightly costs its frame; every switch after it
    // is the steady state.
    let _ = drawn(cx, &app);
    let (first, ..) = click_card(cx, &app, ThemeChoice::TokyoNight);
    assert!(
        !first.is_empty()
            && first
                .iter()
                .all(|p| *p == ThemeChoice::TokyoNight.palette()),
        "the click draws the new palette and never the old one: {first:?}"
    );
    drain_preference_writer(cx, &app);
    assert_eq!(
        cx.read(|cx| app.read(cx).status.clone()),
        "Settings saved",
        "the first save reports itself"
    );
    settle(cx);
    let _ = drawn(cx, &app);
    cx.run_until_parked();
    assert_eq!(
        drawn(cx, &app),
        [],
        "nothing is pending before the steady-state switch"
    );
    let (draws, rebuilt, custom_rebuilt) = click_card(cx, &app, ThemeChoice::Nord);
    assert_eq!(
        draws,
        [ThemeChoice::Nord.palette()],
        "a click switch draws the window once after its release, in the new palette"
    );
    // Recorded, not asserted away: GPUI's click path refreshes the window
    // on the mouse up, and a refresh rebuilds every cached view in that
    // frame, the twenty miniatures included. The reuse a switch could get
    // is the edit frames' below.
    assert_eq!(
        (rebuilt, custom_rebuilt),
        (ThemeChoice::ALL.len(), 2),
        "the click's Window::refresh rebuilds all twenty built-in miniatures and both custom ones"
    );
    drain_preference_writer(cx, &app);
    assert_eq!(
        drawn(cx, &app),
        [],
        "the completed save changed nothing visible, so it draws nothing"
    );

    // Live-preview edits of a saved theme, Seed 01, opened with its row's
    // Edit…. Opening the editor is its own frame; measure from the first
    // edit after it. While the dialog is open the focused name field
    // blinks its caret, which asks for frames of its own; those are not
    // this path's, so the edits below assert the applications they cost
    // and that no frame ever shows a stale palette.
    click(cx, "edit-custom-theme-1");
    let form = form(cx, &app);
    assert_eq!(cx.read(|cx| form.read(cx).base), ThemeChoice::ALL[0]);
    next_frame(cx);
    let inputs = cx.read(|cx| {
        [TokenKind::Canvas, TokenKind::Panel, TokenKind::Accent]
            .map(|kind| form.read(cx).row(kind).hex.clone())
    });
    let _ = drawn(cx, &app);

    for value in ["#101a26", "#0c1119", "#161c2a"] {
        let applied_before = applications(cx, &app);
        let previews_before = preview_renders(cx, &app);
        let custom_before = custom_preview_renders(cx, &app);
        let draft_before = draft_renders(cx, &form);
        // `replace_all` emits Change as typing the seventh character does.
        cx.update(|window, cx| {
            inputs[0].update(cx, |input, cx| input.replace_all(value, window, cx))
        });
        let draft = cx.read(|cx| form.read(cx).draft);
        assert_eq!(
            drawn(cx, &app),
            [draft],
            "{value} draws the window once, showing the draft and not the old palette"
        );
        assert_eq!(
            applications(cx, &app),
            applied_before + 1,
            "{value} applies its palette once"
        );
        // The picker's miniatures each draw one built-in palette, which
        // the draft does not alter: the edit frame reuses all twenty and
        // rebuilds only the draft's own.
        assert_eq!(
            preview_renders(cx, &app),
            previews_before,
            "{value} reuses every picker miniature"
        );
        // Seed 01's picker miniature draws its saved palette, not the
        // draft: it is reused like every other custom miniature.
        assert_eq!(
            custom_preview_renders(cx, &app),
            custom_before,
            "{value} reuses every custom miniature, the edited theme's own included"
        );
        assert_eq!(
            draft_renders(cx, &form),
            draft_before + 1,
            "{value} rebuilds only the draft's miniature"
        );
        // The coalescing callback has nothing left to apply, so it costs
        // no application and can only repeat the draft already on screen.
        let ran = cx.update(|window, cx| window.simulate_next_frame(cx));
        assert!(ran > 0, "{value} registered its coalescing callback");
        assert_eq!(
            applications(cx, &app),
            applied_before + 1,
            "the coalescing frame after {value} applies nothing"
        );
        for palette in drawn(cx, &app) {
            assert_eq!(
                palette, draft,
                "no frame after {value} draws a stale palette"
            );
        }
    }

    // A burst inside one frame: the first edit applies in its handler, so
    // its frame already shows it, and the rest apply once at the next
    // frame callback. Two applications for three edits, never an old
    // palette.
    let applied_before = applications(cx, &app);
    cx.update(|window, cx| {
        for (index, input) in inputs.iter().enumerate() {
            let text = format!("#10{index:02}20");
            input.update(cx, |input, cx| input.replace_all(text, window, cx));
        }
    });
    let in_handler = drawn(cx, &app);
    assert_eq!(in_handler.len(), 1, "the burst draws once in its handler");
    assert_eq!(
        in_handler[0].canvas, 0x100020,
        "and that frame already shows the burst's first edit"
    );
    assert_eq!(
        applications(cx, &app),
        applied_before + 1,
        "the burst's first edit applies in its handler"
    );
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
    });
    let draft = cx.read(|cx| form.read(cx).draft);
    let coalesced = drawn(cx, &app);
    assert!(
        !coalesced.is_empty(),
        "the coalescing frame draws the rest of the burst"
    );
    for palette in coalesced {
        assert_eq!(palette, draft, "and every frame of it draws that draft");
    }
    assert_eq!(
        applications(cx, &app),
        applied_before + 2,
        "the rest of the burst applies once, at the frame"
    );

    // Save the edited theme. The Save click's release refreshes the window
    // as every click does, so the save is measured from after the click's
    // frames have settled: the preference executor is held until then. Of
    // the retained miniatures only Seed 01's is given the saved palette,
    // and it draws that palette in the frame that shows the save. That
    // frame is drawn under GPUI's refresh again, because the kit restores
    // focus to Edit… as it closes the dialog and `Window::focus` refreshes;
    // recorded like the click's rebuild, not asserted away. Every frame
    // after it reuses every miniature.
    let hold = hold_preference_executor(cx, &app);
    click(cx, "theme-editor-save");
    settle(cx);
    assert!(
        cx.read(|cx| app.read(cx).theme_editor.save_pending()),
        "the save waits for the executor"
    );
    let _ = drawn(cx, &app);
    let changes_before = custom_palette_changes(cx, &app);
    drop(hold);
    wait_without_drawing(cx, &app, |cx| {
        cx.read(|cx| {
            let app = app.read(cx);
            !app.theme_editor.save_pending() && app.theme_editor.form.is_none()
        })
    });
    let saved = cx.read(|cx| app.read(cx).custom_themes[0].clone());
    assert_eq!(saved.palette, draft, "Seed 01 holds the burst's draft");
    assert_eq!(
        cx.read(|cx| app.read(cx).settings.theme),
        ThemeSelection::Custom(1),
        "the saved theme is selected"
    );
    assert_eq!(
        custom_palette_changes(cx, &app),
        [(1, changes_before[0].1 + 1), (2, changes_before[1].1)],
        "the save gives only Seed 01's miniature a new palette"
    );
    assert_eq!(
        cx.read(|cx| {
            app.read(cx)
                .theme_preview_body(ThemeSelection::Custom(1))
                .read(cx)
                .palette()
        }),
        saved.palette,
        "and that miniature draws it"
    );
    let draws = drawn(cx, &app);
    assert!(
        !draws.is_empty() && draws.iter().all(|palette| *palette == saved.palette),
        "the frames that show the save draw the saved palette: {draws:?}"
    );
    let custom_after = custom_preview_renders(cx, &app);
    assert!(
        custom_after[0].1 > changes_before[0].1,
        "Seed 01's miniature was rebuilt with its new palette: {custom_after:?}"
    );
    let after_save = (preview_renders(cx, &app), custom_after);
    cx.update(|_, cx| app.update(cx, |_, cx| cx.notify()));
    settle(cx);
    assert_eq!(
        (preview_renders(cx, &app), custom_preview_renders(cx, &app)),
        after_save,
        "a frame after the save reuses every miniature"
    );
}

/// `gitturtle.theme_edit_frame_ms` is stamped once per open and once per
/// burst of live-preview edits, and its end is taken in the paint of the
/// first draw after the handler, after the dialog layer painted, never in
/// a next-frame callback; an invalid value is not an edit.
#[gpui::test]
fn an_edit_trace_ends_in_that_frames_paint_after_the_dialog(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    let _ = edit_traces(cx, &app);
    let _ = drawn(cx, &app);

    // The open. `click` settles with two forced draws afterwards; the
    // trace is still taken once, by the first draw after the handler.
    let draws_before = draw_count(cx, &app);
    click(cx, "custom-themes-new");
    let opened = edit_traces(cx, &app);
    assert_eq!(opened.len(), 1, "an open is traced once: {opened:?}");
    assert!(
        opened[0].draw > draws_before && opened[0].draw <= draw_count(cx, &app),
        "the open's trace ends in a draw after its handler"
    );
    let form = form(cx, &app);
    next_frame(cx);
    assert!(
        edit_traces(cx, &app).is_empty(),
        "frames after the open add no trace"
    );
    let input = cx.read(|cx| form.read(cx).row(TokenKind::Canvas).hex.clone());

    for value in ["#101a26", "#0c1119"] {
        let draws_before = draw_count(cx, &app);
        cx.update(|window, cx| input.update(cx, |input, cx| input.replace_all(value, window, cx)));
        let draws_after = draw_count(cx, &app);
        assert_eq!(draws_after, draws_before + 1, "{value} draws once");
        let traces = edit_traces(cx, &app);
        assert_eq!(traces.len(), 1, "{value} is traced once: {traces:?}");
        let trace = traces[0];
        assert_eq!(
            trace.draw, draws_after,
            "the end stamp of {value} is taken during that draw's paint"
        );
        let painted = cx
            .read(|cx| form.read(cx).painted)
            .expect("the dialog painted");
        assert!(
            trace.started <= painted && painted <= trace.ended,
            "{value}: the probe paints after the dialog layer"
        );
        // The frame callbacks that follow the draw, and later frames, add
        // no line: the boundary is the paint, not a callback.
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
        });
        assert!(
            edit_traces(cx, &app).is_empty(),
            "no trace from the next-frame callback after {value}"
        );
        settle(cx);
        assert!(edit_traces(cx, &app).is_empty());
    }

    // An invalid value applies nothing and prints nothing.
    cx.update(|window, cx| input.update(cx, |input, cx| input.replace_all("#12", window, cx)));
    assert!(
        edit_traces(cx, &app).is_empty(),
        "an invalid value is not a live-preview edit"
    );

    // A burst before any draw is one line, from its first edit.
    let inputs = cx.read(|cx| {
        [TokenKind::Canvas, TokenKind::Panel, TokenKind::Accent]
            .map(|kind| form.read(cx).row(kind).hex.clone())
    });
    let before = Instant::now();
    cx.update(|window, cx| {
        for (index, input) in inputs.iter().enumerate() {
            let text = format!("#10{index:02}20");
            input.update(cx, |input, cx| input.replace_all(text, window, cx));
        }
    });
    let traces = edit_traces(cx, &app);
    assert_eq!(traces.len(), 1, "a same-frame burst is traced once");
    assert!(traces[0].started >= before);
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
    });
    assert!(
        edit_traces(cx, &app).is_empty(),
        "the coalesced application of the burst is not traced again"
    );
}

#[gpui::test]
fn the_card_keeps_the_plain_stacks_geometry_around_the_rows(cx: &mut TestAppContext) {
    const RING: Pixels = px(3.);
    fn within_half_device_pixel(actual: Pixels, expected: Pixels, what: String) {
        assert!(
            (actual - expected).abs() <= px(0.25),
            "{what}: {actual:?} against {expected:?}"
        );
    }
    let (app, cx) = open_app(cx);
    let rem = cx.update(|window, _| window.rem_size());
    let (border, padding) = (px(1.), rem);
    let picker = bounds(cx, "settings-theme-picker".into());
    let card = bounds(cx, "custom-themes-card".into());
    let header = bounds(cx, "custom-themes-header".into());
    let empty = bounds(cx, "custom-themes-empty".into());
    let below = bounds(cx, "text-size-setting-interface".into());
    assert_eq!(header.top(), card.top() + border + padding);
    assert!(
        empty.top() > header.bottom(),
        "the content follows the header"
    );
    within_half_device_pixel(
        card.bottom() - empty.bottom(),
        padding + border,
        "zero themes: the empty line ends at the card's padding".into(),
    );
    let stack_top = empty.top();
    let distance_below = below.top() - card.bottom();
    for themes in [1u32, 2, 8, 32] {
        seed_themes(cx, &app, themes);
        let rows = appearance::ui_size(30.) * themes.min(8) as f32;
        let picker_now = bounds(cx, "settings-theme-picker".into());
        let card_now = bounds(cx, "custom-themes-card".into());
        let header_now = bounds(cx, "custom-themes-header".into());
        let list_box = bounds(cx, "custom-themes-rows-box".into());
        let list = bounds(cx, "custom-themes-rows".into());
        let first = bounds(cx, "custom-theme-1".into());
        let below_now = bounds(cx, "text-size-setting-interface".into());
        assert!(
            picker_now.bottom() > picker.bottom(),
            "{themes} themes: the picker grew by its Your themes group"
        );
        assert_eq!(
            card_now.top() - picker_now.bottom(),
            card.top() - picker.bottom(),
            "{themes} themes: the card keeps its distance from the picker"
        );
        let offset = card_now.top() - card.top();
        assert_eq!(
            (header_now.top(), header_now.left(), header_now.size),
            (header.top() + offset, header.left(), header.size),
            "{themes} themes: the header moves with the card and nothing else"
        );
        assert_eq!(
            list_box.top(),
            stack_top + offset,
            "{themes} themes: the rows start where the stack's first row stood"
        );
        assert_eq!(
            list_box.size.height, rows,
            "{themes} themes: the box is the rows"
        );
        assert_eq!(
            first.top(),
            list_box.top(),
            "{themes} themes: the first row is at its top"
        );
        assert_eq!(first.size.height, appearance::ui_size(30.));
        assert_eq!(
            list.top(),
            list_box.top() - RING,
            "{themes} themes: the ring's room above"
        );
        assert_eq!(
            list.bottom(),
            list_box.bottom() + RING,
            "{themes} themes: and below"
        );
        assert_eq!(list.left(), list_box.left());
        assert_eq!(list.right(), list_box.right());
        within_half_device_pixel(
            card_now.size.height,
            card.size.height - empty.size.height + rows,
            format!("{themes} themes: the card grows by the rows less the empty line"),
        );
        within_half_device_pixel(
            card_now.bottom() - list_box.bottom(),
            padding + border,
            format!("{themes} themes: the rows end at the card's padding"),
        );
        within_half_device_pixel(
            below_now.top() - card_now.bottom(),
            distance_below,
            format!("{themes} themes: the setting below keeps its distance"),
        );
        if themes > 8 {
            let track = bounds(cx, "custom-themes-scrollbar".into());
            assert_eq!(
                track.top(),
                list_box.top(),
                "the track starts on the first row"
            );
            assert_eq!(
                track.size.height, list_box.size.height,
                "and spans the eight rows"
            );
            assert_eq!(track.right(), list_box.right(), "on the rows' right edge");
        }
    }
}

#[gpui::test]
fn page_keys_scroll_the_settings_page(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(1000.), px(680.)));
    settle(cx);
    let offset = |cx: &mut VisualTestContext| {
        cx.read(|cx| app.read(cx).theme_editor.page_scroll().offset().y)
    };
    let picker = |cx: &mut VisualTestContext| bounds(cx, "settings-theme-picker".into()).top();
    assert_eq!(offset(cx), Pixels::ZERO);
    let resting = picker(cx);
    cx.simulate_keystrokes("pagedown");
    settle(cx);
    let paged = offset(cx);
    assert!(paged < Pixels::ZERO, "Page Down scrolled nothing");
    assert_eq!(
        picker(cx),
        resting + paged,
        "the page was not drawn at its offset"
    );
    cx.simulate_keystrokes("end");
    settle(cx);
    let bottom = -cx.read(|cx| app.read(cx).theme_editor.page_scroll().max_offset().y);
    assert_eq!(offset(cx), bottom);
    cx.simulate_keystrokes("pageup");
    settle(cx);
    assert!(offset(cx) > bottom);
    cx.simulate_keystrokes("home");
    settle(cx);
    assert_eq!(offset(cx), Pixels::ZERO);
    assert_eq!(picker(cx), resting);
    cx.update(|window, cx| {
        let input = app.read(cx).identity_name_for_test().focus_handle(cx);
        window.focus(&input, cx);
    });
    cx.simulate_keystrokes("pagedown end");
    settle(cx);
    assert_eq!(offset(cx), Pixels::ZERO, "a text field gave up its keys");
}

#[gpui::test]
fn every_picker_card_draws_its_own_miniature(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    let inside = |outer: Bounds<Pixels>, inner: Bounds<Pixels>| {
        inner.left() >= outer.left()
            && inner.right() <= outer.right()
            && inner.top() >= outer.top()
            && inner.bottom() <= outer.bottom()
    };
    for choice in ThemeChoice::ALL {
        let card = bounds(cx, format!("settings-theme-{}", choice as usize));
        // Exactly one retained body is laid out inside this card.
        let embedded: Vec<(Palette, usize)> = cx
            .read(|cx| {
                app.read(cx)
                    .theme_previews
                    .iter()
                    .map(|(_, body)| {
                        let drawn = body.read(cx);
                        (body.entity_id(), drawn.palette(), drawn.renders())
                    })
                    .collect::<Vec<_>>()
            })
            .into_iter()
            .filter(|(id, ..)| {
                let selector: &'static str = format!("theme-miniature-{id}").leak();
                cx.debug_bounds(selector)
                    .is_some_and(|miniature| inside(card, miniature))
            })
            .map(|(_, palette, renders)| (palette, renders))
            .collect();
        assert_eq!(embedded.len(), 1, "{} holds one miniature", choice.label());
        let (palette, renders) = embedded[0];
        assert!(renders > 0, "{}'s miniature was drawn", choice.label());
        assert_eq!(
            palette.canvas,
            choice.palette().canvas,
            "{}'s miniature is drawn on its own canvas",
            choice.label()
        );
        assert_eq!(
            palette,
            choice.palette(),
            "{}'s miniature draws its own palette",
            choice.label()
        );
        // The lookup the picker uses agrees with what it rendered.
        assert_eq!(
            cx.read(|cx| {
                app.read(cx)
                    .theme_preview_body(ThemeSelection::BuiltIn(choice))
                    .read(cx)
                    .palette()
            }),
            choice.palette()
        );
    }
}

/// A finished export, a finished import and a confirmed delete each reach
/// the window by themselves, after the round trip through a native file
/// dialog that deactivates and reactivates the window.
///
/// Nothing here forces a draw once the dialog is answered: the preference
/// executor is held until the window is active again and its activation
/// frames are drawn, so the only thing left that can ask for a frame is the
/// completion's own `cx.notify()`. The one-render work removed
/// `Window::refresh` from `apply_appearance`, guards the preference-save
/// notification and embeds cached miniatures; none of that may leave a
/// completion without its frame, or the card stays busy on screen and its
/// disabled actions swallow whatever the user does next.
#[gpui::test]
fn a_finished_transfer_and_a_confirmed_delete_draw_their_result(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    cx.update(|window, _| window.activate_window());
    let theme = with_active_harbor(cx, &app);
    let fixture = tempfile::tempdir().unwrap();
    let destination = fixture.path().join("harbor.gitturtle-theme.json");
    // The native dialog takes the window's activation and gives it back.
    let answer_dialog = |cx: &mut VisualTestContext, answer: &dyn Fn(&mut VisualTestContext)| {
        cx.deactivate_window();
        answer(cx);
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
    };

    // Export.
    let hold = hold_preference_executor(cx, &app);
    click(cx, "export-custom-theme-7");
    assert!(!settings::page_shows(cx, "custom-themes-notice"));
    answer_dialog(cx, &|cx| {
        let destination = destination.clone();
        cx.simulate_new_path_selection(move |_| Some(destination));
    });
    assert!(
        transfer_result(cx, &app).2,
        "the write waits for the executor"
    );
    let _ = drawn(cx, &app);
    drop(hold);
    wait_without_drawing(cx, &app, |cx| !transfer_result(cx, &app).2);
    let (notice, error, _) = transfer_result(cx, &app);
    assert_eq!(error, None);
    assert!(notice.is_some_and(|notice| notice.contains("Harbor")));
    assert!(
        !drawn(cx, &app).is_empty(),
        "the finished export draws the window"
    );
    assert!(
        settings::page_shows(cx, "custom-themes-notice"),
        "and that frame shows the export notice"
    );
    assert_eq!(std::fs::read(&destination).unwrap(), theme.to_document());

    // Import.
    let hold = hold_preference_executor(cx, &app);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| app.import_custom_theme(window, cx));
    });
    cx.run_until_parked();
    assert!(
        !settings::page_shows(cx, "custom-themes-notice"),
        "acting on the card again clears the finished export"
    );
    answer_dialog(cx, &|cx| {
        let chosen = destination.clone();
        cx.simulate_path_prompt_response(move |_| Some(vec![chosen]));
    });
    assert!(
        transfer_result(cx, &app).2,
        "the read waits for the executor"
    );
    let _ = drawn(cx, &app);
    drop(hold);
    wait_without_drawing(cx, &app, |cx| {
        let (notice, error, pending) = transfer_result(cx, &app);
        !pending
            && (notice.is_some() || error.is_some())
            && !cx.read(|cx| app.read(cx).theme_editor.save_pending())
    });
    let (notice, error, _) = transfer_result(cx, &app);
    assert_eq!(error, None);
    assert!(notice.is_some_and(|notice| notice.contains("Harbor (imported)")));
    assert!(
        !drawn(cx, &app).is_empty(),
        "the finished import draws the window"
    );
    assert!(
        settings::page_shows(cx, "export-custom-theme-8"),
        "and that frame lists the imported theme"
    );
    assert!(settings::page_shows(cx, "custom-themes-notice"));

    // Delete, confirmed in the alert. Harbor is the selection, so the
    // confirmed removal also applies its base.
    let hold = hold_preference_executor(cx, &app);
    open_delete_alert(cx, &app);
    assert!(key_frame(cx, "tab", |window, cx| window.has_active_dialog(cx)));
    assert!(
        !key_frame(cx, "enter", |window, cx| window.has_active_dialog(cx)),
        "Return on Delete theme closes the alert"
    );
    assert!(
        cx.read(|cx| app.read(cx).theme_editor.save_pending()),
        "the removal waits for the store"
    );
    let _ = drawn(cx, &app);
    drop(hold);
    wait_without_drawing(cx, &app, |cx| {
        cx.read(|cx| {
            let app = app.read(cx);
            !app.theme_editor.save_pending() && app.custom_themes.len() == 1
        })
    });
    let draws = drawn(cx, &app);
    assert!(!draws.is_empty(), "the confirmed delete draws the window");
    assert_eq!(
        draws.last().copied(),
        Some(theme.base.palette()),
        "in the deleted theme's base palette"
    );
    assert!(
        !settings::page_shows(cx, "export-custom-theme-7"),
        "and that frame no longer lists the deleted theme"
    );
    assert!(settings::page_shows(cx, "export-custom-theme-8"));
}

/// A keystroke in the theme editor's Name field and a caret blink in it
/// each draw the window with the dialog built again and the Settings page
/// behind it replayed from the previous frame: the page is a cached view
/// (`settings::SettingsPage`) that nothing inside the dialog notifies.
#[gpui::test]
fn dialog_keystrokes_and_caret_blinks_reuse_the_settings_page(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    cx.update(|window, _| window.activate_window());
    settle(cx);
    click(cx, "custom-themes-new");
    let form = form(cx, &app);
    next_frame(cx);
    mouse_away(cx);
    let name = cx.read(|cx| form.read(cx).name.clone());
    assert!(
        cx.update(|window, cx| name.read(cx).focus_handle(cx).is_focused(window)),
        "the editor opens with Name focused"
    );
    assert_eq!(
        page_builds_after(cx, &app, |_| {}),
        (0, 0),
        "nothing is pending before the keystroke"
    );

    let dialog = form_renders(cx, &form);
    let before = cx.read(|cx| name.read(cx).value().to_string());
    // The first key after pointer input switches the window's input
    // modality, and GPUI refreshes the whole window for that
    // (`Window::dispatch_event`); a warm-up key takes that frame.
    cx.simulate_input("w");
    settle(cx);
    let (built, drew) = page_builds_after(cx, &app, |cx| cx.simulate_input("x"));
    let after = cx.read(|cx| name.read(cx).value().to_string());
    assert!(
        after != before && after.contains('x'),
        "the key reached the Name field: {before:?} -> {after:?}"
    );
    assert!(drew >= 1, "the keystroke draws the window");
    assert!(
        form_renders(cx, &form) > dialog,
        "and builds the dialog again"
    );
    assert_eq!(built, 0, "while the Settings page behind it is replayed");

    let dialog = form_renders(cx, &form);
    let (built, drew) = page_builds_after(cx, &app, |cx| {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(600));
    });
    assert!(drew >= 1, "the caret blink draws the window");
    assert!(
        form_renders(cx, &form) > dialog,
        "and builds the dialog again"
    );
    assert_eq!(built, 0, "while the Settings page behind it is replayed");
}

#[gpui::test]
fn input_on_a_picker_card_builds_the_page_again(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    cx.update(|window, _| window.activate_window());
    settle(cx);
    let card = ThemeChoice::TokyoNight;
    let position = bounds(cx, format!("settings-theme-{}", card as usize)).center();
    let modifiers = Modifiers::default();

    let (built, _) = page_builds_after(cx, &app, |cx| {
        cx.simulate_mouse_move(position, None, modifiers)
    });
    assert!(
        built >= 1,
        "hovering a card builds the page again ({built})"
    );
    assert_eq!(
        page_builds_after(cx, &app, |cx| {
            cx.update(|_, cx| app.update(cx, |_, cx| cx.notify()))
        }),
        (0, 1),
        "a frame that moves nothing on the hovered page replays it"
    );

    let (built, _) = page_builds_after(cx, &app, |cx| {
        cx.simulate_event(MouseDownEvent {
            position,
            modifiers,
            button: MouseButton::Left,
            click_count: 1,
            first_mouse: false,
        })
    });
    assert!(
        built >= 1,
        "pressing a card builds the page again ({built})"
    );

    // The switch's save waits behind this, so the store's answer and the
    // status line it sets come in a frame of their own.
    let hold = hold_preference_executor(cx, &app);
    let (built, _) = page_builds_after(cx, &app, |cx| {
        cx.simulate_event(MouseUpEvent {
            position,
            modifiers,
            button: MouseButton::Left,
            click_count: 1,
        })
    });
    assert!(
        built >= 1,
        "a picker switch builds the page again ({built})"
    );
    assert_eq!(
        cx.read(|cx| app.read(cx).settings.theme),
        ThemeSelection::BuiltIn(card)
    );
    let page = page_renders(cx, &app);
    assert_ne!(cx.read(|cx| app.read(cx).status.clone()), "Settings saved");
    drop(hold);
    drain_preference_writer(cx, &app);
    assert_eq!(cx.read(|cx| app.read(cx).status.clone()), "Settings saved");
    assert_eq!(
        page_renders(cx, &app),
        page + 1,
        "the first save's status line builds the page again"
    );

    // Keyboard focus on another card builds the page (its focus ring).
    // Focus moves through `Window::focus`, where Tab and a press end.
    let target = ThemeChoice::CatppuccinMocha;
    assert_ne!(target, card);
    let handle = cx.read(|cx| {
        app.read(cx)
            .theme_card_focus(ThemeSelection::BuiltIn(target))
            .clone()
    });
    let (built, _) = page_builds_after(cx, &app, |cx| {
        cx.update(|window, cx| window.focus(&handle, cx))
    });
    assert!(
        built >= 1,
        "moving keyboard focus onto a card builds the page again ({built})"
    );
    assert!(cx.update(|window, _| handle.is_focused(window)));
}

/// A hovered card's preview border is drawn over its miniature, as when
/// the miniature was inline: the card layer paints each card's miniature,
/// caption fill and cached body, then the hover ring last, from the
/// pointer state the page's probe read in the same frame. The caption's
/// fill follows hover and press as its group styles did. Pressing keeps
/// the card hovered, the card stays ringed once selected, and leaving it
/// drops the ring while its miniature stays in the layer.
#[gpui::test]
fn a_hovered_card_draws_its_miniature_under_its_border(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    cx.update(|window, _| window.activate_window());
    settle(cx);
    let choice = ThemeChoice::TokyoNight;
    let card = ThemeSelection::BuiltIn(choice);
    let p = choice.palette();
    let (body, slots) = cx.read(|cx| {
        let app = app.read(cx);
        (
            app.theme_preview_body(card).entity_id(),
            app.picker_cards.clone(),
        )
    });
    use settings::CardPart::{Body, Fill, Miniature, Ring};
    assert!(slots.len() >= ThemeChoice::ALL.len());
    assert_eq!(
        slots.painted(body),
        [Miniature, Fill(p.panel), Body],
        "no card is hovered yet"
    );
    let position = bounds(cx, format!("settings-theme-{}", choice as usize)).center();
    let modifiers = Modifiers::default();

    cx.simulate_mouse_move(position, None, modifiers);
    settle(cx);
    assert_eq!(
        slots.painted(body),
        [Miniature, Fill(p.hover), Body, Ring],
        "the hovered card's ring, over its miniature"
    );

    cx.simulate_event(MouseDownEvent {
        position,
        modifiers,
        button: MouseButton::Left,
        click_count: 1,
        first_mouse: false,
    });
    settle(cx);
    assert_eq!(
        slots.painted(body),
        [Miniature, Fill(p.selected), Body, Ring],
        "a pressed card is hovered"
    );

    cx.simulate_event(MouseUpEvent {
        position,
        modifiers,
        button: MouseButton::Left,
        click_count: 1,
    });
    settle(cx);
    assert!(card_checked(cx, &app, card), "the click selected the card");
    settle(cx);
    assert_eq!(
        slots.painted(body),
        [Miniature, Fill(p.hover), Body, Ring],
        "a selected, hovered card"
    );

    mouse_away(cx);
    assert_eq!(
        slots.painted(body),
        [Miniature, Fill(p.panel), Body],
        "no card is hovered"
    );
}

/// A hover, a press and a switch on a picker card each draw the window
/// once. The card layer prepaints the card under the clip of the state
/// that frame shows, so its paint asks for no further frame, and no card
/// body or miniature is built twice for one input: the hover builds the
/// hovered card's body and miniature again under the ring's clip, and
/// the press and the release, which refresh the window, build every
/// card's once.
#[gpui::test]
fn pointer_input_on_a_picker_card_draws_one_frame(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    cx.update(|window, _| window.activate_window());
    settle(cx);
    let choice = ThemeChoice::TokyoNight;
    let card = ThemeSelection::BuiltIn(choice);
    let position = bounds(cx, format!("settings-theme-{}", choice as usize)).center();
    let modifiers = Modifiers::default();
    let cards = cx.read(|cx| app.read(cx).theme_card_bodies.len());
    let each = |built: usize| vec![built; cards];
    let only_the_card = cx.read(|cx| {
        app.read(cx)
            .theme_card_bodies
            .iter()
            .map(|(selection, _)| usize::from(*selection == card))
            .collect::<Vec<_>>()
    });

    let hover = pointer_frames(cx, &app, |cx| {
        cx.simulate_mouse_move(position, None, modifiers)
    });
    assert_eq!(hover.draws, 1, "the hover draws once");
    assert_eq!(hover.asked, 0, "the hover's frame asks for no other");
    assert_eq!(
        hover.bodies, only_the_card,
        "the hover builds its card's body"
    );
    assert_eq!(
        hover.miniatures, only_the_card,
        "and its card's miniature, under the ring's clip"
    );

    let press = pointer_frames(cx, &app, |cx| {
        cx.simulate_event(MouseDownEvent {
            position,
            modifiers,
            button: MouseButton::Left,
            click_count: 1,
            first_mouse: false,
        })
    });
    assert_eq!(press.draws, 1, "the press draws once");
    assert_eq!(press.asked, 0, "the press's frame asks for no other");
    assert_eq!(press.bodies, each(1), "the press builds each body once");
    assert_eq!(press.miniatures, each(1), "and each miniature once");

    // The switch's save waits behind this, so the status line it sets
    // comes in a frame of its own, outside the one under test.
    let hold = hold_preference_executor(cx, &app);
    let release = pointer_frames(cx, &app, |cx| {
        cx.simulate_event(MouseUpEvent {
            position,
            modifiers,
            button: MouseButton::Left,
            click_count: 1,
        })
    });
    assert_eq!(cx.read(|cx| app.read(cx).settings.theme), card);
    assert_eq!(release.draws, 1, "the switch draws once");
    assert_eq!(release.asked, 0, "the switch's frame asks for no other");
    assert_eq!(release.bodies, each(1), "the switch builds each body once");
    assert_eq!(release.miniatures, each(1), "and each miniature once");
    drop(hold);
    drain_preference_writer(cx, &app);
}

/// What one input on the Settings page drew: the window's draws, the
/// next-frame callbacks its frames asked for, and each picker card's body
/// and miniature builds, in `theme_card_bodies` order. The input's own
/// effects draw its frame; the next frame is then delivered once, so a
/// frame a paint asked for is drawn and counted too.
fn pointer_frames(
    cx: &mut VisualTestContext,
    app: &Entity<GitTurtle>,
    act: impl FnOnce(&mut VisualTestContext),
) -> PointerFrames {
    let builds = |cx: &mut VisualTestContext| {
        cx.read(|cx| {
            let app = app.read(cx);
            app.theme_card_bodies
                .iter()
                .map(|(selection, body)| {
                    let miniature = app.theme_preview_body(*selection).read(cx).renders();
                    (body.read(cx).renders(), miniature)
                })
                .collect::<Vec<_>>()
        })
    };
    // Deliver the frames earlier draws asked for, so the ones counted
    // below are this input's.
    for _ in 0..8 {
        settle(cx);
        if cx.update(|window, cx| window.simulate_next_frame(cx)) == 0 {
            break;
        }
    }
    let before = builds(cx);
    let draws = draw_count(cx, app);
    act(cx);
    cx.run_until_parked();
    let asked = cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    let after = builds(cx);
    let built = |pick: fn(&(usize, usize)) -> usize| {
        after
            .iter()
            .zip(&before)
            .map(|(after, before)| pick(after) - pick(before))
            .collect()
    };
    PointerFrames {
        draws: draw_count(cx, app) - draws,
        asked,
        bodies: built(|(body, _)| *body),
        miniatures: built(|(_, miniature)| *miniature),
    }
}

struct PointerFrames {
    draws: usize,
    asked: usize,
    bodies: Vec<usize>,
    miniatures: Vec<usize>,
}

/// Builds of each picker card's cached body so far.
fn card_body_renders(
    cx: &mut VisualTestContext,
    app: &Entity<GitTurtle>,
) -> Vec<(ThemeSelection, usize)> {
    cx.read(|cx| {
        app.read(cx)
            .theme_card_bodies
            .iter()
            .map(|(selection, body)| (*selection, body.read(cx).renders()))
            .collect()
    })
}

/// Draw single frames, with no work run between them, until one has
/// built the Settings page since `page` builds: the frame that shows a
/// change the page follows. The test app also draws a dirty window when
/// it flushes an update's effects, which may be that frame.
fn draw_until_page_built(cx: &mut VisualTestContext, app: &Entity<GitTurtle>, page: usize) {
    for _ in 0..3 {
        if page_renders(cx, app) > page {
            return;
        }
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }
    assert!(page_renders(cx, app) > page, "a frame builds the page");
}

/// The cards whose bodies were built between two counts.
fn bodies_built(
    before: &[(ThemeSelection, usize)],
    after: &[(ThemeSelection, usize)],
) -> Vec<ThemeSelection> {
    after
        .iter()
        .filter(|(selection, renders)| {
            before
                .iter()
                .find(|(drawn, _)| drawn == selection)
                .is_none_or(|(_, was)| was != renders)
        })
        .map(|(selection, _)| *selection)
        .collect()
}

/// A live-preview edit builds the cached page again but replays every
/// picker card body whose key it left alone (`settings::CardKey`, set by
/// the app's self-observer). An edit of the canvas or the accent changes
/// the key of the one card whose check badge draws it (the canvas rings
/// the badge), which is built again in the edit's own frame.
#[gpui::test]
fn a_live_preview_edit_replays_the_card_bodies_it_leaves_alone(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    cx.update(|window, _| window.activate_window());
    settle(cx);
    let selected = cx
        .read(|cx| app.read(cx).selected_theme_card(cx))
        .expect("a card is selected");
    click(cx, "custom-themes-new");
    let form = form(cx, &app);
    next_frame(cx);
    mouse_away(cx);
    let inputs = cx.read(|cx| {
        [TokenKind::Canvas, TokenKind::Accent].map(|kind| form.read(cx).row(kind).hex.clone())
    });
    for (input, value, built) in [
        (&inputs[0], "#101a26", vec![selected]),
        (&inputs[1], "#ff8800", vec![selected]),
    ] {
        settle(cx);
        let applied = applications(cx, &app);
        let bodies = card_body_renders(cx, &app);
        let page = page_renders(cx, &app);
        cx.update(|window, cx| input.update(cx, |input, cx| input.replace_all(value, window, cx)));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        draw_until_page_built(cx, &app, page);
        assert_eq!(applications(cx, &app), applied + 1, "{value} is previewed");
        assert_eq!(
            bodies_built(&bodies, &card_body_renders(cx, &app)),
            built,
            "{value}'s frame builds the card bodies whose key it changed, and no other"
        );
    }
}

/// A picker switch moves the check badge: the app's self-observer sets
/// the new keys before the switch's frame, which builds the two bodies
/// whose badge changed and replays every other card body.
#[gpui::test]
fn a_switch_builds_the_two_card_bodies_whose_badge_moved(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    cx.update(|window, _| window.activate_window());
    settle(cx);
    let from = cx
        .read(|cx| app.read(cx).selected_theme_card(cx))
        .expect("a card is selected");
    let to = ThemeChoice::ALL
        .into_iter()
        .map(ThemeSelection::BuiltIn)
        .find(|choice| *choice != from)
        .expect("another built-in theme");
    mouse_away(cx);
    let bodies = card_body_renders(cx, &app);
    let page = page_renders(cx, &app);
    cx.update(|window, cx| app.update(cx, |app, cx| app.choose_theme(to, window, cx)));
    draw_until_page_built(cx, &app, page);
    let mut built = bodies_built(&bodies, &card_body_renders(cx, &app));
    built.sort_by_key(|selection| format!("{selection:?}"));
    let mut expected = vec![from, to];
    expected.sort_by_key(|selection| format!("{selection:?}"));
    assert_eq!(
        built, expected,
        "the switch's frame builds the two cards whose badge moved"
    );
    assert!(card_checked(cx, &app, to));
    assert!(!card_checked(cx, &app, from));
}

/// The app's own sites, none of which refreshes the window: a settings
/// change and a save refused by validation (`save_preferences`) and a
/// palette application (`apply_appearance`, here a live-preview edit)
/// each build the page once in their one frame, and the edit still reuses
/// every picker miniature. A desktop text-scale change refreshes the
/// window (`appearance::apply_text_sizes`) and builds the page once too.
#[gpui::test]
fn settings_text_scale_and_palette_changes_build_the_page_once(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    cx.update(|window, _| window.activate_window());
    // The first save's reply sets the status line, which builds the page
    // in a frame of its own (`input_on_a_picker_card_builds_the_page_again`);
    // take it before measuring.
    cx.update(|window, cx| app.update(cx, |app, cx| app.save_preferences(window, cx)));
    drain_preference_writer(cx, &app);
    let (built, drew) = page_builds_after(cx, &app, |cx| {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.settings.graph_spacing += 2;
                app.save_preferences(window, cx);
            })
        })
    });
    assert_eq!(
        (built, drew),
        (1, 1),
        "a settings change builds the page once in its frame"
    );
    drain_preference_writer(cx, &app);

    let (built, drew) = page_builds_after(cx, &app, |cx| {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.settings.default_branch.clear();
                app.save_preferences(window, cx);
            })
        })
    });
    assert_eq!(
        (built, drew),
        (1, 1),
        "a save refused by validation builds the page once, with its error"
    );
    assert!(cx.read(|cx| {
        app.read(cx)
            .operation_error
            .as_deref()
            .is_some_and(|error| error.starts_with("Could not save settings:"))
    }));
    cx.update(|_, cx| app.update(cx, |app, _| app.settings.default_branch = "main".into()));

    // As `appearance::set_desktop_text_scale` does: the new factor, then
    // the text sizes re-applied to the window, which refreshes it.
    let (built, drew) = page_builds_after(cx, &app, |cx| {
        cx.update(|window, cx| {
            cx.set_global(appearance::DesktopTextScale(1.25));
            let settings = app.read(cx).settings.clone();
            appearance::apply_text_sizes(
                settings.interface_text_size,
                settings.code_text_size,
                window,
                cx,
            );
        })
    });
    assert_eq!(
        (built, drew),
        (1, 1),
        "a desktop text-scale change builds the page once"
    );

    click(cx, "custom-themes-new");
    let form = form(cx, &app);
    next_frame(cx);
    mouse_away(cx);
    let hex = cx.read(|cx| form.read(cx).row(TokenKind::Canvas).hex.clone());
    let previews = preview_renders(cx, &app);
    let (built, drew) = page_builds_after(cx, &app, |cx| {
        cx.update(|window, cx| hex.update(cx, |input, cx| input.replace_all("#101a26", window, cx)))
    });
    assert_eq!(
        (built, drew),
        (1, 1),
        "a live-preview edit builds the page once in its one frame"
    );
    assert_eq!(
        preview_renders(cx, &app),
        previews,
        "and that frame still reuses every picker miniature"
    );
}

/// The Your themes card's sites, each held apart from any refresh by
/// occupying the preference executor: an export's start and its result,
/// an import's start, its parsed document and the store's answer, a save
/// submitted from the editor, the bound error on New theme…, and the
/// store's answer to a confirmed delete.
#[gpui::test]
fn the_your_themes_card_builds_the_page_once_at_each_step(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    cx.update(|window, _| window.activate_window());
    with_active_harbor(cx, &app);
    let fixture = tempfile::tempdir().unwrap();
    let exported = fixture.path().join("harbor.gitturtle-theme.json");

    // Export.
    let hold = hold_preference_executor(cx, &app);
    let (built, drew) = page_builds_after(cx, &app, |cx| {
        cx.update(|window, cx| app.update(cx, |app, cx| app.export_custom_theme(7, window, cx)))
    });
    assert_eq!(
        (built, drew),
        (1, 1),
        "starting an export builds the busy card once"
    );
    cx.simulate_new_path_selection({
        let exported = exported.clone();
        move |_| Some(exported)
    });
    settle(cx);
    let page = page_renders(cx, &app);
    drop(hold);
    wait_without_drawing(cx, &app, |cx| !transfer_result(cx, &app).2);
    assert_eq!(
        page_renders(cx, &app),
        page + 1,
        "the finished export builds the page once"
    );
    assert!(
        settings::page_shows(cx, "custom-themes-notice"),
        "and that frame shows its notice"
    );

    // Import: the read job queues behind `hold`, and `hold_save`, queued
    // after it, holds the save the parsed document submits.
    let hold = hold_preference_executor(cx, &app);
    let (built, drew) = page_builds_after(cx, &app, |cx| {
        cx.update(|window, cx| app.update(cx, |app, cx| app.import_custom_theme(window, cx)))
    });
    assert_eq!(
        (built, drew),
        (1, 1),
        "starting an import builds the busy card once"
    );
    assert!(
        !settings::page_shows(cx, "custom-themes-notice"),
        "acting on the card again clears the export notice"
    );
    cx.simulate_path_prompt_response({
        let chosen = exported;
        move |_| Some(vec![chosen])
    });
    cx.run_until_parked();
    let (hold_save, save_held) = hold_preference_executor_reached(cx, &app);
    let page = page_renders(cx, &app);
    drop(hold);
    // The read was queued before the hold that keeps its save waiting, so
    // it has answered once the writer reaches that hold; draining instead
    // would wait behind the hold.
    save_held.recv().expect("the writer reaches the hold");
    cx.run_until_parked();
    assert!(!transfer_result(cx, &app).2, "the read answered");
    assert!(
        cx.read(|cx| app.read(cx).theme_editor.save_pending()),
        "the parsed document's save waits for the store"
    );
    assert_eq!(
        page_renders(cx, &app),
        page + 1,
        "the parsed document builds the page once"
    );
    let page = page_renders(cx, &app);
    drop(hold_save);
    wait_without_drawing(cx, &app, |cx| {
        !cx.read(|cx| app.read(cx).theme_editor.save_pending())
    });
    assert_eq!(
        page_renders(cx, &app),
        page + 1,
        "the store's answer builds the page once"
    );
    assert!(
        settings::page_shows(cx, "export-custom-theme-8"),
        "and that frame lists the imported theme"
    );

    // A save submitted from the editor.
    click(cx, "custom-themes-new");
    let form = form(cx, &app);
    next_frame(cx);
    mouse_away(cx);
    let hold = hold_preference_executor(cx, &app);
    let (built, drew) = page_builds_after(cx, &app, |cx| {
        cx.update(|window, cx| form.update(cx, |form, cx| form.submit(window, cx)))
    });
    assert_eq!(
        (built, drew),
        (1, 1),
        "a submitted save builds the busy card once"
    );
    assert!(cx.read(|cx| app.read(cx).theme_editor.save_pending()));
    drop(hold);
    wait_for(cx, &app, |cx| {
        !cx.read(|cx| app.read(cx).theme_editor.save_pending())
    });
    assert!(
        !cx.update(|window, cx| window.has_active_dialog(cx)),
        "the saved theme closes the editor"
    );

    // A confirmed delete of the first row, Harbor. The alert gives focus
    // back as it closes and the window repairs it in the next frame;
    // those frames, and time after them, pass before the store answers.
    let rows = cx.read(|cx| app.read(cx).custom_themes.len());
    let hold = hold_preference_executor(cx, &app);
    open_delete_alert(cx, &app);
    assert!(key_frame(cx, "tab", |window, cx| window.has_active_dialog(cx)));
    assert!(
        !key_frame(cx, "enter", |window, cx| window.has_active_dialog(cx)),
        "Return on Delete theme closes the alert"
    );
    assert!(cx.read(|cx| app.read(cx).theme_editor.save_pending()));
    native_frame(cx);
    native_frame(cx);
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(400));
    cx.run_until_parked();
    settle(cx);
    let page = page_renders(cx, &app);
    drop(hold);
    wait_without_drawing(cx, &app, |cx| {
        !cx.read(|cx| app.read(cx).theme_editor.save_pending())
    });
    assert_eq!(cx.read(|cx| app.read(cx).custom_themes.len()), rows - 1);
    assert_eq!(
        page_renders(cx, &app),
        page + 1,
        "the confirmed delete's answer builds the page once"
    );
    assert!(
        !settings::page_shows(cx, "export-custom-theme-7")
            && settings::page_shows(cx, "export-custom-theme-8"),
        "and that frame lists the rows without the deleted one"
    );

    // New theme… at the bound.
    seed_themes(cx, &app, MAX_CUSTOM_THEMES as u32);
    let (built, drew) = page_builds_after(cx, &app, |cx| {
        cx.update(|window, cx| app.update(cx, |app, cx| app.open_theme_editor(None, window, cx)))
    });
    assert_eq!(
        (built, drew),
        (1, 1),
        "the bound error builds the page once"
    );
    assert!(cx.read(|cx| app.read(cx).theme_editor.error.is_some()));
}

/// An import the user cancels in the file prompt builds the page at its
/// start and again at its end, which re-enables the card. The end has
/// no other notify of the page: a cancelled import adds no theme and saves
/// nothing, so only `import_custom_theme`'s completion can build it.
#[gpui::test]
fn a_cancelled_import_builds_the_page_when_it_ends(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    cx.update(|window, _| window.activate_window());
    let (built, drew) = page_builds_after(cx, &app, |cx| {
        cx.update(|window, cx| app.update(cx, |app, cx| app.import_custom_theme(window, cx)))
    });
    assert_eq!(
        (built, drew),
        (1, 1),
        "the import's start builds the page once"
    );
    assert!(
        transfer_result(cx, &app).2,
        "the card is busy while the prompt is open"
    );
    let (built, drew) =
        page_builds_after(cx, &app, |cx| cx.simulate_path_prompt_response(|_| None));
    assert!(!transfer_result(cx, &app).2, "the cancelled import ended");
    assert_eq!(
        (built, drew),
        (1, 1),
        "and its end builds the page once, so the card is enabled again"
    );
}

/// The page's own text inputs reach it through its observers
/// (`SettingsPage::new`): typing in Default branch and a caret blink there
/// each build the page, since the input's view node is registered outside
/// the page (`ViewNodeAnchor`) and its notify dirties only the input, the
/// app and the root.
#[gpui::test]
fn typing_and_a_caret_blink_in_a_settings_input_build_the_page(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    cx.update(|window, _| window.activate_window());
    let input = cx.read(|cx| app.read(cx).settings_branch_for_test());
    cx.update(|window, cx| input.read(cx).focus_handle(cx).focus(window, cx));
    settle(cx);
    // The first key after pointer input refreshes the whole window
    // (`Window::dispatch_event`'s input-modality switch).
    cx.simulate_input("x");
    settle(cx);
    let before = cx.read(|cx| input.read(cx).value().to_string());
    let (built, drew) = page_builds_after(cx, &app, |cx| cx.simulate_input("y"));
    let after = cx.read(|cx| input.read(cx).value().to_string());
    assert!(
        after != before && after.contains('y'),
        "the key reached Default branch: {before:?} -> {after:?}"
    );
    assert!(drew >= 1, "the keystroke draws the window");
    assert!(
        built >= 1,
        "and builds the page, which shows the value ({built})"
    );

    let (built, drew) = page_builds_after(cx, &app, |cx| {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(600));
    });
    assert!(drew >= 1, "the caret blink draws the window");
    assert!(
        built >= 1,
        "and builds the page, which shows the caret ({built})"
    );
}

/// State the page shows but other features change reaches it through the
/// app's self-observer (`GitTurtle::reconcile_settings_page`): the
/// operation error and busy state, the effective identity and the open
/// repository each build the page once when the app is notified, and a
/// notification that moved none of them replays it.
#[gpui::test]
fn state_from_other_features_builds_the_page_through_the_reconciler(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    fn notify(
        cx: &mut VisualTestContext,
        app: &Entity<GitTurtle>,
        change: fn(&mut GitTurtle),
    ) -> (usize, usize) {
        page_builds_after(cx, app, |cx| {
            cx.update(|_, cx| {
                app.update(cx, |app, cx| {
                    change(app);
                    cx.notify();
                })
            })
        })
    }
    assert_eq!(
        notify(cx, &app, |_| {}),
        (0, 1),
        "a notification that moves nothing the page shows draws the window with the page replayed"
    );
    assert_eq!(
        notify(cx, &app, |app| {
            app.operation_error = Some("Default branch: refused".into())
        }),
        (1, 1),
        "an operation error builds the page once"
    );
    assert_eq!(
        notify(cx, &app, |app| {
            app.operation_busy = Some("Saving repository identity…")
        }),
        (1, 1),
        "a busy operation builds the page once"
    );
    assert_eq!(notify(cx, &app, |app| app.operation_busy = None), (1, 1));
    assert_eq!(
        notify(cx, &app, |app| {
            app.profile = Some(gitturtle_core::GitProfile {
                signing: true,
                ..Default::default()
            })
        }),
        (1, 1),
        "a resolved identity builds the page once"
    );
    let repository = repository_fixture();
    let opened = GitRepository::open(repository.path()).unwrap();
    assert_eq!(
        page_builds_after(cx, &app, |cx| {
            cx.update(|_, cx| {
                app.update(cx, |app, cx| {
                    app.repository = Some(opened);
                    cx.notify();
                })
            })
        }),
        (1, 1),
        "an opened repository builds the page once"
    );
    assert_eq!(
        notify(cx, &app, |_| {}),
        (0, 1),
        "and at rest the page is replayed again"
    );
}

/// Saved custom themes are a third picker group of the same cards: named
/// "<name> theme", described by their base, marked when selected, warned
/// when their palette has readability findings, and chosen by a click
/// that applies the palette and saves the selection. Without a saved
/// theme there is no third group.
#[gpui::test]
fn custom_themes_form_a_third_picker_group(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    let initial = cx.read(|cx| app.read(cx).settings.theme);
    assert!(settings::page_shows(cx, "settings-theme-group-light"));
    assert!(settings::page_shows(cx, "settings-theme-group-dark"));
    assert!(
        !settings::page_shows(cx, "settings-theme-group-custom"),
        "no third group without a custom theme"
    );
    assert_eq!(
        cx.read(|cx| app.read(cx).card_names.borrow().len()),
        ThemeChoice::ALL.len()
    );
    assert!(card_checked(cx, &app, initial));

    let harbor = CustomTheme::from_base(7, "Harbor", ThemeChoice::Nord);
    let mut dawn = CustomTheme::from_base(9, "Dawn Chorus", ThemeChoice::RosePineDawn);
    // Muted text on the canvas at 1:1 fails the body-text rule.
    dawn.palette.muted = dawn.palette.canvas;
    assert!(!dawn.palette.readability_issues().is_empty());
    cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.set_custom_themes(vec![harbor.clone(), dawn.clone()], cx)
        })
    });
    settle(cx);

    let group = bounds(cx, "settings-theme-group-custom".into());
    let dark = bounds(cx, "settings-theme-group-dark".into());
    assert!(
        group.top() > dark.top(),
        "Your themes follows the built-in groups"
    );
    let harbor_card = bounds(cx, "settings-custom-theme-7".into());
    let dawn_card = bounds(cx, "settings-custom-theme-9".into());
    assert!(harbor_card.top() > group.top());
    assert_eq!(
        dawn_card.top(),
        harbor_card.top(),
        "two cards share the group's first row"
    );
    assert!(dawn_card.left() > harbor_card.right());

    // Every card is named "<name> theme" for assistive technology.
    let names = cx.read(|cx| app.read(cx).card_names.borrow().clone());
    assert_eq!(names.len(), ThemeChoice::ALL.len() + 2);
    let nord: &'static str = format!("settings-theme-{}", ThemeChoice::Nord as usize).leak();
    for (selector, name) in [
        ("settings-custom-theme-7", "Harbor theme"),
        ("settings-custom-theme-9", "Dawn Chorus theme"),
        (nord, "Nord theme"),
    ] {
        assert!(
            names.contains(&(selector.into(), name.into())),
            "{selector} is named {name:?}: {names:?}"
        );
    }

    // Each custom card holds its own retained miniature, drawing its palette.
    for theme in [&harbor, &dawn] {
        let card = bounds(cx, format!("settings-custom-theme-{}", theme.id));
        let (miniature, palette) = cx.read(|cx| {
            let body = app
                .read(cx)
                .theme_preview_body(ThemeSelection::Custom(theme.id));
            (body.entity_id(), body.read(cx).palette())
        });
        assert_eq!(palette, theme.palette, "{}'s miniature", theme.name);
        let inside = bounds(cx, format!("theme-miniature-{miniature}"));
        assert!(
            inside.top() >= card.top()
                && inside.bottom() <= card.bottom()
                && inside.left() >= card.left()
                && inside.right() <= card.right(),
            "{}'s miniature is inside its card: {inside:?} in {card:?}",
            theme.name
        );
    }
    assert!(!card_warned(cx, &app, ThemeSelection::Custom(7)));
    assert!(
        card_warned(cx, &app, ThemeSelection::Custom(9)),
        "Dawn Chorus shows the readability glyph"
    );
    assert!(card_checked(cx, &app, initial));
    assert!(!card_checked(cx, &app, ThemeSelection::Custom(7)));

    // Clicking Harbor applies its palette, marks its card and saves the
    // selection; it submits no read.
    let idle = submissions(cx, &app);
    cx.simulate_click(harbor_card.center(), Modifiers::default());
    settle(cx);
    assert_eq!(
        cx.read(|cx| app.read(cx).settings.theme),
        ThemeSelection::Custom(7)
    );
    assert_eq!(
        applied(cx),
        harbor.palette,
        "the click applied the custom palette"
    );
    assert!(card_checked(cx, &app, ThemeSelection::Custom(7)));
    assert!(!card_checked(cx, &app, initial));
    assert_eq!(
        submissions(cx, &app),
        idle,
        "a custom switch submitted a read"
    );
    drain_preference_writer(cx, &app);
    assert_eq!(
        Preferences::load().settings.theme,
        ThemeSelection::Custom(7),
        "the selection reached the store"
    );

    // Following the system marks no card and keeps the selection.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.settings.follow_system = true;
            app.apply_appearance(window, cx);
        })
    });
    settle(cx);
    assert!(!card_checked(cx, &app, ThemeSelection::Custom(7)));
    assert_eq!(
        cx.read(|cx| app.read(cx).settings.theme),
        ThemeSelection::Custom(7)
    );

    // A deleted theme loses its card and its miniature; the group goes
    // with the last one.
    cx.update(|_, cx| app.update(cx, |app, cx| app.set_custom_themes(vec![dawn.clone()], cx)));
    settle(cx);
    assert!(!settings::page_shows(cx, "settings-custom-theme-7"));
    assert!(settings::page_shows(cx, "settings-custom-theme-9"));
    assert_eq!(
        cx.read(|cx| app.read(cx).theme_previews.len()),
        ThemeChoice::ALL.len() + 1
    );
    cx.update(|_, cx| app.update(cx, |app, cx| app.set_custom_themes(Vec::new(), cx)));
    settle(cx);
    assert!(!settings::page_shows(cx, "settings-theme-group-custom"));
    assert_eq!(
        cx.read(|cx| app.read(cx).theme_previews.len()),
        ThemeChoice::ALL.len()
    );
}

#[gpui::test]
fn picker_cards_keep_the_grid_geometry(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    seed_themes(cx, &app, 2);
    let light = ThemeChoice::ALL
        .iter()
        .filter(|choice| choice.is_light())
        .count();
    let dark = ThemeChoice::ALL.len() - light;
    let column = |card: &Bounds<Pixels>| f32::from(card.left()).round() as i64;
    for (width, height, columns) in [
        (1440., 900., 4),
        (1060., 900., 4),
        (1000., 680., 3),
        (700., 680., 2),
    ] {
        cx.simulate_resize(size(px(width), px(height)));
        settle(cx);
        let built_in: Vec<Bounds<Pixels>> = ThemeChoice::ALL
            .into_iter()
            .map(|choice| bounds(cx, format!("settings-theme-{}", choice as usize)))
            .collect();
        let custom: Vec<Bounds<Pixels>> = [1, 2]
            .into_iter()
            .map(|id| bounds(cx, format!("settings-custom-theme-{id}")))
            .collect();
        for card in built_in.iter().chain(&custom) {
            assert_eq!(card.size.height, px(132.), "at {width} px: {card:?}");
        }
        let lefts: std::collections::BTreeSet<i64> = built_in.iter().map(column).collect();
        assert_eq!(
            lefts.len(),
            columns,
            "at {width} px the grid has {columns} columns: {lefts:?}"
        );
        let tops: std::collections::BTreeSet<i64> = built_in
            .iter()
            .map(|card| f32::from(card.top()).round() as i64)
            .collect();
        assert_eq!(
            tops.len(),
            light.div_ceil(columns) + dark.div_ceil(columns),
            "at {width} px the built-ins fill their rows: {tops:?}"
        );
        if width == 1440. {
            assert!(
                tops.len() <= 5,
                "twenty built-ins take at most five rows at 1,440 × 900"
            );
        }
        assert_eq!(column(&custom[0]), *lefts.iter().next().unwrap());
        assert_eq!(column(&custom[1]), *lefts.iter().nth(1).unwrap());
        let last_built_in =
            built_in
                .iter()
                .map(|card| card.bottom())
                .fold(
                    px(0.),
                    |top, bottom| if bottom > top { bottom } else { top },
                );
        assert!(custom[0].top() > last_built_in);
    }
}

/// The miniature `selection`'s picker card embeds, for its selectors.
fn card_miniature(
    cx: &mut VisualTestContext,
    app: &Entity<GitTurtle>,
    selection: ThemeSelection,
) -> gpui::EntityId {
    cx.read(|cx| app.read(cx).theme_preview_body(selection).entity_id())
}

/// The caption is at least 54 px, not exactly: at interface text sizes
/// 12 and 11 its fixed padding, gaps, badge and swatches would squeeze the
/// truncating name and description below their line height and cut their
/// glyphs. The caption grows there and the miniature gives up the
/// difference; at the default size the card keeps its 70 px miniature.
#[gpui::test]
fn the_caption_keeps_its_text_lines_at_small_interface_sizes(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    cx.simulate_resize(size(px(1440.), px(900.)));
    let mut dawn = CustomTheme::from_base(9, "Dawn Chorus", ThemeChoice::RosePineDawn);
    dawn.palette.muted = dawn.palette.canvas;
    assert!(!dawn.palette.readability_issues().is_empty());
    let plain = ThemeSelection::BuiltIn(ThemeChoice::Nord);
    let code = cx.read(|cx| app.read(cx).settings.code_text_size);
    // Dawn Chorus is selected and warned: its name row holds the check
    // badge and the warning glyph, the tallest caption a card draws.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.set_custom_themes(vec![dawn.clone()], cx);
            app.settings.theme = ThemeSelection::Custom(9);
            app.apply_appearance(window, cx);
        })
    });
    settle(cx);
    assert!(card_checked(cx, &app, ThemeSelection::Custom(9)));
    assert!(card_warned(cx, &app, ThemeSelection::Custom(9)));
    assert!(!card_checked(cx, &app, plain) && !card_warned(cx, &app, plain));
    for interface in [13, 12, 11] {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.settings.interface_text_size = interface;
                appearance::apply_text_sizes(interface, code, window, cx);
                cx.notify();
            })
        });
        settle(cx);
        assert!(
            (f32::from(appearance::ui_text(13.)) - f32::from(interface)).abs() < 0.01,
            "interface text is {interface} px"
        );
        // Layout snaps each edge to a device pixel, so a whole line may
        // lose at most one of them.
        let device = cx.update(|window, _| px(1. / window.scale_factor()));
        let name_line = appearance::ui_text(12.) * 1.3 - device;
        let description_line = appearance::ui_text(10.) * 1.3 - device;
        for selection in [ThemeSelection::Custom(9), plain] {
            let miniature = card_miniature(cx, &app, selection);
            let card = bounds(
                cx,
                match selection {
                    ThemeSelection::Custom(id) => format!("settings-custom-theme-{id}"),
                    ThemeSelection::BuiltIn(choice) => {
                        format!("settings-theme-{}", choice as usize)
                    }
                    ThemeSelection::Omarchy => "settings-theme-omarchy".into(),
                },
            );
            let name = bounds(cx, format!("theme-name-{miniature}"));
            let description = bounds(cx, format!("theme-description-{miniature}"));
            assert!(
                name.size.height >= name_line,
                "at interface size {interface} {selection:?}'s name keeps its \
                 {name_line:?} line: {name:?}"
            );
            assert!(
                description.size.height >= description_line,
                "at interface size {interface} {selection:?}'s description keeps \
                 its {description_line:?} line: {description:?}"
            );
            assert!(
                description.top() >= name.bottom() && description.bottom() < card.bottom(),
                "at interface size {interface} {selection:?}'s lines stack inside \
                 the card: {name:?}, {description:?} in {card:?}"
            );
            let body = bounds(cx, format!("theme-miniature-{miniature}"));
            assert!(body.bottom() <= name.top());
            if interface == appearance::DEFAULT_INTERFACE_TEXT_SIZE {
                assert_eq!(card.size.height, px(132.));
                assert_eq!(
                    body.size.height,
                    px(70.),
                    "the default caption stays 54 px under a 70 px miniature"
                );
            }
        }
    }
}

/// The warning glyph is a status mark, drawn in the active palette as the
/// check badge is: a saved theme whose warning color equals its own panel
/// would otherwise draw an invisible disc on its caption.
#[gpui::test]
fn the_picker_warning_glyph_is_drawn_in_the_active_palette(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    let mut lantern = CustomTheme::from_base(5, "Lantern", ThemeChoice::Nord);
    lantern.palette.warning = lantern.palette.panel;
    assert!(
        !lantern.palette.readability_issues().is_empty(),
        "a warning on its own panel fails the surface rule"
    );
    cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.set_custom_themes(vec![lantern.clone()], cx);
            cx.notify();
        })
    });
    settle(cx);
    let active = applied(cx);
    assert_ne!(active, lantern.palette, "Lantern is not the applied theme");
    assert_ne!(active.warning, lantern.palette.warning);
    assert!(card_warned(cx, &app, ThemeSelection::Custom(5)));
    let miniature = card_miniature(cx, &app, ThemeSelection::Custom(5));
    let glyph = |cx: &mut VisualTestContext, p: Palette| {
        let selector: &'static str = format!(
            "theme-warning-glyph-{miniature}-{:06x}-{:06x}",
            p.warning, p.canvas
        )
        .leak();
        settings::shown(cx, selector)
    };
    assert!(
        glyph(cx, active).is_some(),
        "the glyph's disc and mark are the active warning and canvas"
    );
    assert!(
        glyph(cx, lantern.palette).is_none(),
        "the glyph is not drawn in the palette it flags"
    );
}

/// The editor previews its draft on the settings card: the same 132 px
/// card around the same 70 px miniature as a picker card.
#[gpui::test]
fn the_editor_preview_card_matches_a_picker_card(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    for viewport in [size(px(1000.), px(680.)), size(px(1440.), px(900.))] {
        cx.simulate_resize(viewport);
        settle(cx);
        let choice = ThemeChoice::Nord;
        let card = bounds(cx, format!("settings-theme-{}", choice as usize));
        let miniature = card_miniature(cx, &app, ThemeSelection::BuiltIn(choice));
        let card_body = bounds(cx, format!("theme-miniature-{miniature}"));
        cx.update(|window, cx| app.update(cx, |app, cx| app.open_theme_editor(None, window, cx)));
        settle(cx);
        let form = form(cx, &app);
        next_frame(cx);
        let preview = bounds(cx, "theme-editor-preview".into());
        let draft = cx.read(|cx| form.read(cx).preview_body.entity_id());
        let preview_body = bounds(cx, format!("theme-miniature-{draft}"));
        assert_eq!(
            preview.size.height, card.size.height,
            "at {viewport:?} the editor's preview card is a picker card's height"
        );
        assert_eq!(
            preview_body.size.height, card_body.size.height,
            "at {viewport:?} the editor's miniature is a picker miniature's height"
        );
        assert_eq!(preview.size.height, px(132.));
        cx.update(|window, cx| app.update(cx, |app, cx| app.close_theme_editor(window, cx)));
        settle(cx);
    }
}
