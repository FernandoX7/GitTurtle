use super::*;
use crate::settings_widgets::{TITLE_LINE_HEIGHT, TitleLine, rem, shown};
use core::prelude::v1::test;

#[gpui::test]
fn a_control_too_tall_to_centre_is_lowered_to_keep_its_ring_in_its_row(cx: &mut TestAppContext) {
    struct Row {
        height: Pixels,
    }
    impl Render for Row {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().pt(px(100.)).child(
                div()
                    .debug_selector(|| "row".into())
                    .flex()
                    .items_start()
                    .justify_between()
                    .pt(rem())
                    .border_t_1()
                    .child(
                        div()
                            .debug_selector(|| "title".into())
                            .text_size(appearance::ui_text(12.))
                            .line_height(relative(TITLE_LINE_HEIGHT))
                            .child("Title"),
                    )
                    .child(TitleLine::new(
                        div()
                            .debug_selector(|| "control".into())
                            .w(px(40.))
                            .h(self.height)
                            .into_any_element(),
                        rem(),
                        px(3.),
                    )),
            )
        }
    }
    init_test_env(cx);
    let (view, cx) = cx.add_window_view(|_, _| Row { height: px(10.) });
    for interface in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(interface, 12, window, cx));
        for height in [10., 30., 40., 60., 120.] {
            cx.update(|window, cx| {
                view.update(cx, |row, cx| {
                    row.height = px(height);
                    cx.notify();
                });
                window.draw(cx).clear(cx);
            });
            let at = format!("{interface} pt, {height} px tall");
            let row = cx.debug_bounds("row").expect("the row");
            let title = cx.debug_bounds("title").expect("the title");
            let control = cx.debug_bounds("control").expect("the control");
            let centre = title.top() + title.size.height / 2.;
            let ring = control.dilate(px(3.));
            let separator = row.top() + px(1.);
            let centred = (control.center().y - centre).abs() <= px(0.5);
            let lowered = (ring.top() - separator).abs() <= px(0.5);
            assert!(
                (centred && ring.top() + px(0.5) >= separator) || (lowered && !centred),
                "{at}: the control {control:?} is neither centred on {centre:?} with its \
                 ring {ring:?} inside the row nor lowered to put it on the separator \
                 {separator:?}"
            );
            // Room enough to centre a 30 px control at either size; a
            // 120 px one never fits.
            if height <= 30. {
                assert!(centred, "{at}: centred");
            }
            if height >= 120. {
                assert!(lowered, "{at}: lowered to the separator");
            }
        }
    }
}

/// At the 32-theme bound New theme… and Import… are disabled, so their
/// tooltips are the only place that gives the reason and the remedy.
#[gpui::test]
fn bound_tooltips_say_what_to_delete(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    // A frame that builds the page, which a seeded store alone does not.
    let tooltips = |cx: &mut VisualTestContext| {
        assert!(shown(cx, "custom-themes-import").is_some());
        cx.read(|cx| app.read(cx).theme_editor.action_tooltips.borrow().clone())
    };
    let expected = |new: &str, import: &str| {
        [
            ("custom-themes-new".to_owned(), new.to_owned()),
            ("custom-themes-import".to_owned(), import.to_owned()),
        ]
    };
    seed_themes(cx, &app, preferences::MAX_CUSTOM_THEMES as u32 - 1);
    assert_eq!(
        tooltips(cx),
        expected(
            "Create a theme from a built-in base",
            "Add a theme from an exported JSON file"
        )
    );

    seed_themes(cx, &app, preferences::MAX_CUSTOM_THEMES as u32);
    assert_eq!(
        tooltips(cx),
        expected(
            "Up to 32 custom themes can be saved. Delete one before adding another.",
            "Up to 32 custom themes can be saved. Delete one before importing another."
        )
    );
    // Both are disabled: a click reaches neither the editor, which would
    // refuse with the bound, nor the import dialog.
    for selector in ["custom-themes-new", "custom-themes-import"] {
        let button = shown(cx, selector).unwrap_or_else(|| panic!("{selector} is drawn"));
        cx.simulate_click(button.center(), Modifiers::default());
        settle(cx);
        cx.read(|cx| {
            let editor = &app.read(cx).theme_editor;
            assert_eq!(editor.error(), None, "{selector}");
            assert_eq!(editor.preview(), None, "{selector}");
            assert!(!editor.transfer_pending(), "{selector}");
        });
    }
}
