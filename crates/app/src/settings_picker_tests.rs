use super::*;
use core::prelude::v1::test;
use gitturtle_settings_ui::settings_widgets::rem;
use std::{cell::RefCell, rc::Rc};

pub(super) fn open_app(cx: &mut TestAppContext) -> (Entity<GitTurtle>, &mut VisualTestContext) {
    open_styled_app(cx, |root| root)
}

/// [`open_app`] with its window's root styled by `style`, as a test that
/// reads where text runs are drawn marks them (`width_walk::text_mark`).
fn open_styled_app(
    cx: &mut TestAppContext,
    style: impl FnOnce(gpui_kit::component::Root) -> gpui_kit::component::Root + 'static,
) -> (Entity<GitTurtle>, &mut VisualTestContext) {
    // GitTurtle::new starts a real preferences worker; saves reply from it.
    cx.executor().allow_parking();
    crate::views::tests::init_app(cx);
    cx.update(|cx| {
        theme_editor::init(cx);
    });
    let captured: Rc<RefCell<Option<Entity<GitTurtle>>>> = Default::default();
    let output = captured.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let app = cx.new(|cx| {
            GitTurtle::new(
                None,
                Preferences::default(),
                repository_tabs::Session::default(),
                activity::State::default(),
                recovery_drafts::State::default(),
                window,
                cx,
            )
        });
        *output.borrow_mut() = Some(app.clone());
        style(gpui_kit::component::Root::new(app, window, cx))
    });
    let app = captured.borrow().as_ref().unwrap().clone();
    // Tall enough that the Your themes card is on screen without scrolling.
    cx.simulate_resize(size(px(1440.), px(2400.)));
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.apply_appearance(window, cx);
            app.show_settings(window, cx)
        })
    });
    settle(cx);
    (app, cx)
}

pub(super) fn settle(cx: &mut VisualTestContext) {
    for _ in 0..2 {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    }
}

/// The miniature `selection`'s picker card embeds, which names the
/// selectors of its caption.
fn miniature(
    cx: &mut VisualTestContext,
    app: &Entity<GitTurtle>,
    selection: ThemeSelection,
) -> EntityId {
    cx.read(|cx| app.read(cx).theme_preview_body(selection).entity_id())
}

/// With a repository open, the Git identity's Name and Email labels are
/// medium, as the Projects setting titles beside them are, rather than
/// regular, and every theme card's name is medium rather than semibold.
/// On Linux the bundled interface font draws each weight in a face of its
/// own, so the difference shows.
#[gpui::test]
fn settings_labels_draw_in_medium(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = crate::tags::tests::tagged_repository(fixture.path());
    let (app, cx) = crate::tags::tests::window(cx, &repo);
    cx.update(|_, cx| theme_editor::init(cx));
    // Tall enough that every card is on screen without scrolling.
    cx.simulate_resize(size(px(1440.), px(2400.)));
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_settings(window, cx)));
    settle(cx);
    for label in ["Name", "Email"] {
        assert_eq!(
            appearance::drawn_weight(&format!("settings-field-label: {label}")),
            Some(FontWeight::MEDIUM),
            "the {label} label"
        );
    }
    for choice in ThemeChoice::ALL {
        let body = miniature(cx, &app, ThemeSelection::BuiltIn(choice));
        assert_eq!(
            appearance::drawn_weight(&format!("theme-name-{body}")),
            Some(FontWeight::MEDIUM),
            "the {} card's name",
            choice.label()
        );
    }
}

fn drawn(cx: &mut VisualTestContext, selector: String) -> Option<Bounds<Pixels>> {
    shown(cx, selector.leak())
}

/// The theme grid takes its columns from the width the page is drawn at,
/// not the window's. Beside the 240 px project list a 1,200 px window
/// leaves the page 960 px, below the 1,060 px breakpoint, so the dark
/// palettes' first row holds three cards, as a 960 px window without the
/// list does; at 18 pt a 1,480 px window, over the scaled breakpoint,
/// leaves the page 1,240 px, under it, and three as well. The grid laid
/// four out for the window's width in the room the page did not have.
#[gpui::test]
fn the_theme_grid_takes_its_columns_from_the_pages_width(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    let dark: Vec<_> = ThemeChoice::ALL
        .into_iter()
        .filter(|choice| !choice.is_light())
        .collect();
    let first_row = |cx: &mut VisualTestContext| {
        let card = |cx: &mut VisualTestContext, choice: ThemeChoice| {
            drawn(cx, format!("settings-theme-{}", choice as usize))
        };
        let top = card(cx, dark[0]).expect("the first dark card").top();
        dark.iter()
            .filter(|choice| card(cx, **choice).is_some_and(|card| card.top() == top))
            .count()
    };
    let code = cx.read(|cx| app.read(cx).settings.code_text_size);
    let text_size = |cx: &mut VisualTestContext, interface: u8| {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.settings.interface_text_size = interface;
                appearance::apply_text_sizes(interface, code, window, cx);
                cx.notify();
            })
        });
    };
    for (interface, width) in [(13, 1200.), (18, 1480.)] {
        let at = format!("{interface} pt in a {width} px window");
        text_size(cx, interface);
        cx.simulate_resize(size(px(width), px(2400.)));
        settle(cx);
        assert!(px(width) >= appearance::ui_size(1060.), "{at}");
        assert_eq!(first_row(cx), 4, "{at} without the project list");
        cx.update(|window, cx| app.update(cx, |app, cx| app.toggle_project_pane(window, cx)));
        settle(cx);
        let page = drawn(cx, "settings-scroll".into()).expect("the page");
        assert!(
            page.size.width <= px(width - 240.) + px(0.5)
                && page.size.width < appearance::ui_size(1060.),
            "{at}: the page {page:?} beside the project list"
        );
        assert_eq!(
            first_row(cx),
            3,
            "{at}: beside the project list, the {:?} page's columns",
            page.size.width
        );
        cx.update(|window, cx| app.update(cx, |app, cx| app.toggle_project_pane(window, cx)));
        settle(cx);
    }
    text_size(cx, 13);
    settle(cx);
}

/// A native dialog's failure on the Your themes card is one text: the
/// guidance in the warning color and the service error it quotes on its
/// second line in muted text, secondary to it. Any other failure is one
/// warning run.
#[gpui::test]
fn a_dialog_failure_mutes_the_service_error_it_quotes(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    let (sender, receiver) = futures::channel::oneshot::channel();
    sender
        .send(Err(anyhow::anyhow!(
            "org.freedesktop.zbus.Error: The name org.freedesktop.portal.Desktop \
             was not provided by any .service files"
        )
        .context("Portal request failed")))
        .unwrap();
    let failure = futures::executor::block_on(folder_picker::selected_path_for(
        folder_picker::Picker::File,
        receiver,
    ))
    .unwrap_err();
    let start = failure
        .find('\n')
        .expect("the quoted error has its own line")
        + 1;
    assert!(failure[start..].starts_with("Details: Portal request failed"));
    assert_eq!(folder_picker::detail_start(&failure), Some(start));
    let p = cx.read(palette);
    assert_ne!(p.warning, p.muted);
    for (error, selector) in [
        (
            failure,
            format!(
                "custom-themes-error-{:06x}-{start}-{:06x}",
                p.warning, p.muted
            ),
        ),
        (
            "Could not read the theme file: not JSON\nat line 1".to_owned(),
            format!("custom-themes-error-{:06x}", p.warning),
        ),
    ] {
        cx.update(|_, cx| app.update(cx, |app, _| app.theme_editor.set_error(error.clone())));
        assert!(
            page_shows(cx, selector.clone().leak()),
            "{selector} for {error:?}"
        );
    }
}

/// Every quad the last frame painted, in logical pixels, in paint order.
fn painted_quads(cx: &mut VisualTestContext) -> Vec<Bounds<Pixels>> {
    cx.update(|window, _| {
        let scale = window.scale_factor();
        window
            .painted_quads()
            .into_iter()
            .map(|quad| {
                let b = quad.bounds;
                Bounds::from_corners(
                    point(px(b.left().as_f32() / scale), px(b.top().as_f32() / scale)),
                    point(
                        px(b.right().as_f32() / scale),
                        px(b.bottom().as_f32() / scale),
                    ),
                )
            })
            .collect()
    })
}

/// Toggling a Settings Switch moves nothing: every Switch track and the
/// rows around them keep their bounds, at 0.875, 1 and 1.25 of
/// the desktop text scale (Linux) and at 18 pt, and through the code font
/// row's off, pending, found and unavailable descriptions, which wrap to
/// different line counts in a 1,000 px window, with each toggle's save
/// answered before the page is measured. Show the project list is left
/// out: narrowing the page for its pane is what it does.
#[gpui::test]
fn toggling_a_settings_switch_moves_nothing(cx: &mut TestAppContext) {
    let (app, cx) = open_app(cx);
    let sizes: &[(u8, f32)] = if cfg!(target_os = "linux") {
        &[(13, 0.875), (13, 1.0), (13, 1.25), (18, 1.0)]
    } else {
        &[(13, 1.0), (18, 1.0)]
    };
    let mut switches = vec!["follow-system-switch", "settings-reopen-last-row"];
    let mut rows = vec![
        "follow-system-switch",
        "custom-themes-new",
        "text-size-setting-interface",
        "text-size-setting-code",
        "settings-density-0",
        "settings-reopen-last-row",
        "settings-scroll",
    ];
    if cfg!(target_os = "linux") {
        switches.push("code-font-switch");
        rows.extend(["code-font-setting", "code-font-switch"]);
    }
    // Every Switch track, the toggled one's included, then each row.
    let measure = |cx: &mut VisualTestContext| {
        let mut bounds: Vec<_> = painted_quads(cx)
            .into_iter()
            .filter(|quad| quad.size == size(px(36.), px(20.)))
            .collect();
        // A checked track may paint in another order.
        bounds.sort_by(|a, b| {
            (a.top(), a.left())
                .partial_cmp(&(b.top(), b.left()))
                .unwrap()
        });
        for row in &rows {
            bounds.push(shown(cx, row).unwrap_or_else(|| panic!("{row}")));
        }
        bounds
    };
    for &(interface, desktop) in sizes {
        cx.simulate_resize(size(px(1000.), px(5000.)));
        cx.update(|window, cx| {
            #[cfg(target_os = "linux")]
            appearance::set_desktop_text_scale(desktop, cx);
            #[cfg(not(target_os = "linux"))]
            assert_eq!(desktop, 1.0, "only Linux reports a desktop text scale");
            app.update(cx, |app, cx| {
                app.settings.interface_text_size = interface;
                app.apply_appearance(window, cx);
                cx.notify();
            });
        });
        settle(cx);
        let at = format!("{interface} pt at {desktop}");
        let rest = painted_quads(cx);
        for selector in &switches {
            let holder = shown(cx, selector).unwrap_or_else(|| panic!("{selector}"));
            let track = rest
                .iter()
                .copied()
                .find(|quad| quad.size == size(px(36.), px(20.)) && holder.contains(&quad.center()))
                .unwrap_or_else(|| panic!("{at}: {selector} draws its track"));
            let expected = measure(cx);
            let assert_still = |cx: &mut VisualTestContext, state: &str| {
                let now = measure(cx);
                let moved: Vec<_> = expected
                    .iter()
                    .zip(&now)
                    .filter(|(before, after)| before != after)
                    .take(3)
                    .collect();
                assert!(
                    moved.is_empty() && now.len() == expected.len(),
                    "{at}: {state} moved {moved:?} ({} bounds, then {})",
                    expected.len(),
                    now.len()
                );
            };
            // A click saves the settings on the preference writer, a
            // thread `run_until_parked` does not wait for. Drained, each
            // save answers before the page is measured; undrained, a
            // loaded host's writer fell a queue's length behind the
            // clicks, its bounded queue refused the next save, and the
            // refusal's "Could not save settings" notice stood above
            // every switch (hosted run 42902520118).
            let toggle = |cx: &mut VisualTestContext| {
                cx.simulate_click(track.center(), Modifiers::default());
                cx.read(|cx| app.read(cx).preferences_writer.drain());
                settle(cx);
            };
            toggle(cx);
            assert_still(cx, &format!("turning {selector} on"));
            #[cfg(target_os = "linux")]
            if *selector == "code-font-switch" {
                use crate::desktop_text;
                let answer = |cx: &mut VisualTestContext, found: Result<SharedString, String>| {
                    cx.update(|_, cx| {
                        let lookup = desktop_text::code_font_lookup_generation(cx);
                        desktop_text::answer_code_font_lookup(lookup, found, cx)
                    });
                    settle(cx);
                };
                answer(cx, Ok("Desktop Mono".into()));
                assert_still(cx, "the desktop's font found");
                toggle(cx);
                assert_still(cx, "turning the desktop's font off");
                toggle(cx);
                answer(cx, Err("Proportional Sans is not monospace.".into()));
                assert_still(cx, "the desktop's font unusable");
            }
            toggle(cx);
            assert_still(cx, &format!("turning {selector} off again"));
        }
    }
}

/// Where the leftmost text run the last frame drew inside `area` starts,
/// in a window whose root marks every text run
/// (`width_walk::text_mark`).
fn text_start_in(cx: &mut VisualTestContext, area: Bounds<Pixels>) -> Option<Pixels> {
    let mark = gpui_kit::Background::from(crate::width_walk::text_mark());
    cx.update(|window, _| {
        let scale = window.scale_factor();
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| quad.background == mark)
            .map(|quad| {
                let b = quad.bounds;
                Bounds::from_corners(
                    point(px(b.left().as_f32() / scale), px(b.top().as_f32() / scale)),
                    point(
                        px(b.right().as_f32() / scale),
                        px(b.bottom().as_f32() / scale),
                    ),
                )
            })
            .filter(|run| area.contains(&run.center()))
            .map(|run| run.left())
            .reduce(Pixels::min)
    })
}

/// The focus ring the last frame drew around a Button's or a Switch's
/// `control`: the bordered quad the installed `Theme::button_focus_ring`
/// paints there, within a device pixel.
fn ring_around(cx: &mut VisualTestContext, control: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
    cx.update(|window, cx| {
        let scale = window.scale_factor();
        let setting = gpui_kit::component::Theme::global(cx).button_focus_ring;
        let footprint = control.dilate(setting.gap + setting.width);
        window.painted_quads().into_iter().find_map(|quad| {
            let b = quad.bounds;
            let drawn = Bounds::from_corners(
                point(px(b.left().as_f32() / scale), px(b.top().as_f32() / scale)),
                point(
                    px(b.right().as_f32() / scale),
                    px(b.bottom().as_f32() / scale),
                ),
            );
            let near = [
                (drawn.left(), footprint.left()),
                (drawn.top(), footprint.top()),
                (drawn.right(), footprint.right()),
                (drawn.bottom(), footprint.bottom()),
            ]
            .into_iter()
            .all(|(edge, expected)| (edge - expected).abs() <= px(1. / scale));
            (near && quad.border_widths.top.as_f32() == setting.width.as_f32() * scale)
                .then_some(drawn)
        })
    })
}

/// Where a ghost Button, which paints nothing at rest, stands at a
/// Settings card's text edge, its content stands on the edge and its
/// frame in the card's padding before it (DESIGN.md, "One left edge"),
/// at 13 and 18 pt: Git identity's Manage named profiles…, its "user"
/// icon on the edge its field labels and notes start at; Reset edits,
/// wrapped onto a line of its own below Save repository identity, its
/// icon there too; the Interface text size's −, wrapped below its
/// description, its label on its title's edge; and, with no repository
/// open, Choose a project, its icon on the edge the card's lines start
/// at. The icons draw no text, so the test reads where each label is
/// drawn, every text run marked, and places the icon its 16 px and their
/// 6 px gap before it. Tab onto each, where it stands at the edge, draws
/// its ring whole inside the card's 1 px border and the page's view.
/// Beside Save, in a single column of cards, Reset edits stays 0.5 rem
/// past it; beside its text the − is not measured, as it never moved
/// there. Standing their frames on the edge, Reset edits and Choose a
/// project started their icons 10 px past it at 13 pt and 14 px at
/// 18 pt, and the − its label 6.5 and 9 px; Manage, stretched across the
/// card, centred its content in it.
#[gpui::test]
async fn settings_ghost_buttons_stand_their_content_on_the_cards_text_edge(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, cx, _) =
        crate::width_walk::open(crate::width_walk::Page::History, cx).await;
    cx.update(|window, cx| {
        cx.set_reduce_motion(true);
        app.update(cx, |app, cx| app.show_settings(window, cx))
    });
    crate::views::tests::settle(&app, cx).await;
    // An edit, so Save and Reset edits take focus.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.identity_name_for_test()
                .update(cx, |input, cx| input.set_value("Another Name", window, cx))
        })
    });
    settle(cx);
    let code = cx.read(|cx| app.read(cx).settings.code_text_size);
    let handles = cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            [
                app.page_focus("settings-manage-profiles", cx),
                app.page_focus("use-current-identity", cx),
                app.page_focus(("text-size-decrease", 0_usize), cx),
            ]
        })
    });
    let mut wrapped = Vec::new();
    let mut failures = Vec::new();
    for (interface, width) in [
        (13, 1480.),
        (18, 1480.),
        (13, 1000.),
        (13, 760.),
        (18, 1000.),
        (18, 760.),
        (13, 360.),
        (18, 461.),
    ] {
        let at = format!("{interface} pt at {width}");
        cx.simulate_resize(size(px(width), px(980.)));
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.settings.interface_text_size = interface;
                appearance::apply_text_sizes(interface, code, window, cx);
                cx.notify();
            })
        });
        settle(cx);
        let slack = cx.update(|window, _| px(1. / window.scale_factor()));
        for (index, selector) in [
            "settings-manage-profiles",
            "use-current-identity",
            "text-size-decrease-interface",
        ]
        .into_iter()
        .enumerate()
        {
            // Tab onto it, from the control before it, which also scrolls
            // it into the page's view.
            cx.update(|window, cx| {
                window.focus(&handles[index], cx);
                window.focus_prev(cx);
            });
            settle(cx);
            cx.simulate_keystrokes("tab");
            settle(cx);
            if !cx.update(|window, _| handles[index].is_focused(window)) {
                failures.push(format!("{at}: Tab does not reach {selector}"));
                continue;
            }
            let card_selector = if index == 2 {
                "settings-section: Appearance"
            } else {
                "settings-section: Git identity"
            };
            let (Some(frame), Some(card), Some(view)) = (
                drawn(cx, selector.to_owned()),
                drawn(cx, card_selector.to_owned()),
                drawn(cx, "settings-scroll".to_owned()),
            ) else {
                failures.push(format!("{at}: {selector} is not drawn"));
                continue;
            };
            let Some(label) = text_start_in(cx, frame) else {
                failures.push(format!("{at}: {selector} {frame:?} draws no label"));
                continue;
            };
            // Where its content starts, and the text edge it stands at:
            // the card's text where its lines lead the card, the text
            // size's title for the −.
            let (content, edge) = match index {
                0 => (
                    icon_before(cx, label),
                    text_start_in(cx, card.intersect(&view)),
                ),
                1 => {
                    let Some(save) = drawn(cx, "save-repository-identity".to_owned()) else {
                        failures.push(format!("{at}: Save repository identity is not drawn"));
                        continue;
                    };
                    if save.top() + slack >= frame.top() {
                        // Beside Save, where it always stood.
                        wrapped.push(format!("Reset edits beside Save at {at}"));
                        if (frame.left() - save.right() - rem() * 0.5).abs() > slack {
                            failures.push(format!(
                                "{at}: beside Save {save:?}, Reset edits {frame:?} is not \
                                 0.5 rem past it"
                            ));
                        }
                        continue;
                    }
                    wrapped.push(format!("Reset edits at {at}"));
                    (
                        icon_before(cx, label),
                        text_start_in(cx, card.intersect(&view)),
                    )
                }
                _ => {
                    let (Some(title), Some(detail)) = (
                        drawn(cx, "setting-title: Interface text size".to_owned()),
                        drawn(cx, "setting-detail: Interface text size".to_owned()),
                    ) else {
                        failures.push(format!("{at}: the text size's row is not drawn"));
                        continue;
                    };
                    if frame.top() + slack < detail.bottom() {
                        // Beside its text, where it always stood.
                        continue;
                    }
                    wrapped.push(format!("− at {at}"));
                    (label, Some(title.left()))
                }
            };
            failures.extend(on_the_edge(
                cx, &at, selector, content, edge, frame, card, view,
            ));
        }
    }
    // Git identity with no repository open: Choose a project, its
    // "folder" icon on the edge the card's lines start at.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.close_repository_tab(0, window, cx);
            app.show_settings(window, cx)
        })
    });
    crate::views::tests::settle(&app, cx).await;
    let choose =
        cx.update(|_, cx| app.update(cx, |app, cx| app.page_focus("settings-open-projects", cx)));
    for (interface, width) in [(13, 1480.), (18, 1480.), (13, 360.), (18, 461.)] {
        let at = format!("{interface} pt at {width}, no repository open");
        cx.simulate_resize(size(px(width), px(980.)));
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.settings.interface_text_size = interface;
                appearance::apply_text_sizes(interface, code, window, cx);
                cx.notify();
            })
        });
        settle(cx);
        cx.update(|window, cx| {
            window.focus(&choose, cx);
            window.focus_prev(cx);
        });
        settle(cx);
        cx.simulate_keystrokes("tab");
        settle(cx);
        if !cx.update(|window, _| choose.is_focused(window)) {
            failures.push(format!("{at}: Tab does not reach Choose a project"));
            continue;
        }
        let (Some(frame), Some(card), Some(view)) = (
            drawn(cx, "settings-open-projects".to_owned()),
            drawn(cx, "settings-section: Git identity".to_owned()),
            drawn(cx, "settings-scroll".to_owned()),
        ) else {
            failures.push(format!("{at}: Choose a project is not drawn"));
            continue;
        };
        let Some(label) = text_start_in(cx, frame) else {
            failures.push(format!("{at}: Choose a project {frame:?} draws no label"));
            continue;
        };
        let content = icon_before(cx, label);
        let edge = text_start_in(cx, card.intersect(&view));
        failures.extend(on_the_edge(
            cx,
            &at,
            "settings-open-projects",
            content,
            edge,
            frame,
            card,
            view,
        ));
    }
    for required in [
        "Reset edits at 13 pt at 360",
        "Reset edits at 18 pt at 461",
        "− at 13 pt at 360",
        "− at 18 pt at 461",
    ] {
        assert!(
            wrapped.iter().any(|layout| layout == required),
            "{required} wraps: {wrapped:?}"
        );
    }
    for size in ["13 pt", "18 pt"] {
        assert!(
            wrapped
                .iter()
                .any(|layout| layout.starts_with(&format!("Reset edits beside Save at {size}"))),
            "Reset edits stands beside Save in some layout at {size}: {wrapped:?}"
        );
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// A leading icon's left edge, from where the label after it starts:
/// the icon's 16 px and their 6 px gap before it, as layout places them
/// on device pixels.
fn icon_before(cx: &mut VisualTestContext, label: Pixels) -> Pixels {
    cx.update(|window, _| {
        label
            - window.pixel_snap(appearance::ui_size(6.))
            - window.pixel_snap(appearance::ui_size(16.))
    })
}

/// Where a ghost Button `selector`, drawn at `frame` and focused by Tab,
/// fails to stand its `content` on the text's `edge`, within a device
/// pixel, or draws its ring past its `card`'s 1 px border or the page's
/// `view`, by half a device pixel.
#[expect(clippy::too_many_arguments)]
fn on_the_edge(
    cx: &mut VisualTestContext,
    at: &str,
    selector: &str,
    content: Pixels,
    edge: Option<Pixels>,
    frame: Bounds<Pixels>,
    card: Bounds<Pixels>,
    view: Bounds<Pixels>,
) -> Vec<String> {
    let slack = cx.update(|window, _| px(1. / window.scale_factor()));
    let Some(edge) = edge else {
        return vec![format!("{at}: no text is drawn at {selector}'s card")];
    };
    let mut failures = Vec::new();
    if (content - edge).abs() > slack {
        failures.push(format!(
            "{at}: {selector} {frame:?} starts its content at {content:?}, not on the \
             text's edge {edge:?}"
        ));
    }
    let Some(ring) = ring_around(cx, frame) else {
        failures.push(format!("{at}: focused by Tab, {selector} draws no ring"));
        return failures;
    };
    let within = |outer: Bounds<Pixels>| {
        ring.left() + slack / 2. >= outer.left()
            && ring.top() + slack / 2. >= outer.top()
            && ring.right() <= outer.right() + slack / 2.
            && ring.bottom() <= outer.bottom() + slack / 2.
    };
    let border = Bounds::from_corners(
        card.origin + point(px(1.), px(1.)),
        card.bottom_right() - point(px(1.), px(1.)),
    );
    if !within(border) || !within(view) {
        failures.push(format!(
            "{at}: {selector}'s ring {ring:?} leaves its card's border {border:?} or the \
             page's view {view:?}"
        ));
    }
    failures
}

/// Tab walks Settings with a repository open in a 1,480 × 800 window at
/// 13 pt, and every text field it stops on is named by the words drawn
/// beside it, read from the node the drawn field writes. The Git
/// identity's Name and Email fields had no name of their own, so their
/// nodes carried only their placeholders: the 47th stop, Name, after the
/// 20 theme cards and the page's other controls, read "Your name".
#[gpui::test]
fn every_settings_field_tab_reaches_is_named(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = crate::tags::tests::tagged_repository(fixture.path());
    let (app, cx) = crate::tags::tests::window(cx, &repo);
    cx.update(|_, cx| theme_editor::init(cx));
    cx.simulate_resize(size(px(1480.), px(800.)));
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_settings(window, cx)));
    settle(cx);
    let fields = cx.read(|cx| {
        let app = app.read(cx);
        [
            ("External editor", app.settings_editor_for_test()),
            ("Default branch", app.settings_branch_for_test()),
            ("Name", app.identity_name_for_test()),
            ("Email", app.identity_email_for_test()),
        ]
    });
    let handles: Vec<FocusHandle> = cx.read(|cx| {
        fields
            .iter()
            .map(|(_, field)| field.focus_handle(cx))
            .collect()
    });
    // Each field Tab stops on: its stop, its expected name and the name
    // its node gives.
    let mut reached: Vec<(usize, &str, Option<String>)> = Vec::new();
    let mut order: Vec<FocusHandle> = Vec::new();
    for _ in 0..200 {
        cx.simulate_keystrokes("tab");
        settle(cx);
        let focused = cx
            .update(|window, cx| window.focused(cx))
            .expect("Tab keeps focus");
        if order.contains(&focused) {
            break;
        }
        order.push(focused.clone());
        if let Some(at) = handles.iter().position(|handle| *handle == focused) {
            let (expected, field) = &fields[at];
            let name = crate::views::tests::input_node(cx, field)
                .label()
                .map(str::to_owned);
            reached.push((order.len(), *expected, name));
        }
    }
    for (expected, _) in &fields {
        let (stop, _, name) = reached
            .iter()
            .find(|(_, field, _)| field == expected)
            .unwrap_or_else(|| panic!("Tab reaches the {expected} field: {reached:?}"));
        assert_eq!(
            name.as_deref(),
            Some(*expected),
            "stop {stop}: the {expected} field is named by its label"
        );
    }
}

/// A held Return in the repository identity's Name or Email asks for one
/// Git configuration write per press, under X11 too: with the
/// repository's configuration locked, the write fails at once and the
/// field keeps focus, then the key's repeats arrive (`REPEATS`), each
/// waited out until the write has answered. The form writes once and
/// says why; after the key-up a new press writes again. Once the lock
/// goes during a hold, its repeats still write nothing, and the next
/// press saves the identity. The fields saved on their own `PressEnter`,
/// which the field sends for every Enter key-down, so each repeat after
/// the quick failure began another write.
#[gpui::test]
async fn a_held_return_in_the_identity_form_writes_once_per_press(cx: &mut TestAppContext) {
    use crate::branch_actions::tests::{REPEATS, enter};
    use crate::tags::tests::draw;
    use std::cell::Cell;
    let fixture = tempfile::tempdir().unwrap();
    let repo = crate::tags::tests::tagged_repository(fixture.path());
    let (app, cx) = crate::tags::tests::window(cx, &repo);
    cx.update(|_, cx| theme_editor::init(cx));
    // Git's identity is read before the form is edited, as the page
    // shows it, so the edits are kept as edits when it is read again.
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    crate::views::tests::settle(&app, cx).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_settings(window, cx)));
    settle(cx);
    assert!(
        app.read_with(cx, |app, _| app.profile.is_some()),
        "Git's identity is read"
    );
    // Git refuses to write a configuration another process has locked.
    let lock = repo.path().join(".git").join("config.lock");
    std::fs::write(&lock, "").unwrap();
    let (name, email) = cx.read(|cx| {
        let app = app.read(cx);
        (app.identity_name_for_test(), app.identity_email_for_test())
    });
    cx.update(|window, cx| {
        name.update(cx, |input, cx| {
            input.set_value("Another Person", window, cx)
        });
        email.update(cx, |input, cx| {
            input.set_value("another@example.com", window, cx)
        });
    });
    settle(cx);
    // Identity writes, counted as each begins.
    let writes = Rc::new(Cell::new(0_usize));
    let _counting = cx.update(|_, cx| {
        let writes = writes.clone();
        let mut was = false;
        cx.observe(&app, move |app, cx| {
            let now = app.read(cx).operation_busy == Some("Saving repository identity…");
            writes.set(writes.get() + usize::from(now && !was));
            was = now;
        })
    });
    // The write's answer lands, and the frames after it.
    let lands = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| app.operations.drain());
        cx.run_until_parked();
        draw(cx);
    };
    let focused = |field: &Entity<InputState>, cx: &mut VisualTestContext| {
        cx.update(|window, cx| field.read(cx).focus_handle(cx).is_focused(window))
    };
    for (field, which) in [(&name, "Name"), (&email, "Email")] {
        cx.update(|window, cx| field.read(cx).focus_handle(cx).focus(window, cx));
        draw(cx);
        for press in ["the first press", "a new press after the key-up"] {
            let at = format!("{which}, {press}");
            let after = writes.get() + 1;
            enter(cx, Some(false));
            lands(cx);
            assert_eq!(writes.get(), after, "{at}: one write");
            assert!(
                app.read_with(cx, |app, _| app.operation_busy.is_none()
                    && app.operation_error.is_some()),
                "{at}: it fails and says why"
            );
            assert!(focused(field, cx), "{at}: the field keeps focus");
            for (repeat, events) in REPEATS {
                for down in events {
                    enter(cx, *down);
                }
                lands(cx);
                assert_eq!(writes.get(), after, "{at}, {repeat}: no other write");
            }
            enter(cx, None);
            draw(cx);
        }
    }
    // The lock goes while the key is held: its repeats still write
    // nothing, and the next press saves the identity.
    let after = writes.get() + 1;
    enter(cx, Some(false));
    lands(cx);
    assert_eq!(writes.get(), after, "the press with the lock held writes");
    std::fs::remove_file(&lock).unwrap();
    for (repeat, events) in REPEATS {
        for down in events {
            enter(cx, *down);
        }
        lands(cx);
        assert_eq!(
            writes.get(),
            after,
            "unlocked, {repeat}: the held key writes nothing"
        );
    }
    enter(cx, None);
    draw(cx);
    enter(cx, Some(false));
    lands(cx);
    enter(cx, None);
    draw(cx);
    assert_eq!(writes.get(), after + 1, "a new press writes again");
    let saved = fixture_config(repo.path(), "user.email");
    assert_eq!(saved, "another@example.com", "and saves the identity");
}

/// The repository's own value of `key`, read with Git.
fn fixture_config(repository: &std::path::Path, key: &str) -> String {
    let output = std::process::Command::new("git")
        .args(["config", "--local", "--get", key])
        .current_dir(repository)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env(
            crate::test_support::git_fixture::FSYNC_NONE_ENV.0,
            crate::test_support::git_fixture::FSYNC_NONE_ENV.1,
        )
        .output()
        .expect("git runs");
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

/// Return in the Default branch field saves it once per press, and saves
/// it again after a save that failed. With a directory where the
/// preference store's file goes, a press saves and fails, and the value
/// stays in use and in the field beside the failure and Retry save; the
/// store is mended while the key is still held, and its repeats
/// (`REPEATS`) save nothing; after the key-up a new press saves it. A
/// press after a failed save found nothing new in the settings and saved
/// nothing, so Return in the field was a dead key, and the field saved
/// on its own `PressEnter`, which it sends for every Enter key-down.
#[gpui::test]
fn return_in_the_default_branch_saves_once_per_press_and_after_a_failure(cx: &mut TestAppContext) {
    use crate::branch_actions::tests::{REPEATS, enter};
    use crate::theme_editor::tests::drain_preference_writer;
    let (app, cx) = open_app(cx);
    drain_preference_writer(cx, &app);
    let store = crate::preferences::settings_path().expect("the store's path");
    if store.exists() {
        std::fs::remove_file(&store).unwrap();
    }
    std::fs::create_dir(&store).unwrap();
    let field = cx.read(|cx| app.read(cx).settings_branch_for_test());
    cx.update(|window, cx| {
        field.update(cx, |input, cx| input.set_value("trunk", window, cx));
        field.read(cx).focus_handle(cx).focus(window, cx);
    });
    settle(cx);
    let failed = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| {
            app.operation_error
                .as_deref()
                .is_some_and(|error| error.starts_with("Could not save settings:"))
        })
    };
    enter(cx, Some(false));
    drain_preference_writer(cx, &app);
    settle(cx);
    assert!(failed(cx), "the save fails and says so, beside Retry save");
    assert_eq!(
        app.read_with(cx, |app, _| app.settings.default_branch.clone()),
        "trunk",
        "the value stays in use"
    );
    // Mended while the key is held: its repeats save nothing.
    std::fs::remove_dir(&store).unwrap();
    for (repeat, events) in REPEATS {
        for down in events {
            enter(cx, *down);
        }
        drain_preference_writer(cx, &app);
        settle(cx);
        assert!(!store.exists(), "{repeat}: the held key saves nothing");
    }
    enter(cx, None);
    settle(cx);
    enter(cx, Some(false));
    drain_preference_writer(cx, &app);
    enter(cx, None);
    settle(cx);
    assert_eq!(
        crate::preferences::Preferences::load()
            .settings
            .default_branch,
        "trunk",
        "a new press saves it"
    );
    assert!(!failed(cx), "and the failure goes");
}

/// Return in the Default branch field saves the settings again after a
/// save that failed though another operation's error has replaced the
/// failure in the window's error line since: the failed save is its own
/// record (`DraftState::failed_save`), not that line's text, and the
/// save that then succeeds leaves the other error standing. Read from
/// the line, the press found nothing new and saved nothing.
#[gpui::test]
fn return_in_the_default_branch_saves_after_another_error_replaced_its_failure(
    cx: &mut TestAppContext,
) {
    use crate::branch_actions::tests::enter;
    use crate::theme_editor::tests::drain_preference_writer;
    let (app, cx) = open_app(cx);
    drain_preference_writer(cx, &app);
    let store = crate::preferences::settings_path().expect("the store's path");
    if store.exists() {
        std::fs::remove_file(&store).unwrap();
    }
    std::fs::create_dir(&store).unwrap();
    let field = cx.read(|cx| app.read(cx).settings_branch_for_test());
    cx.update(|window, cx| {
        field.update(cx, |input, cx| input.set_value("trunk", window, cx));
        field.read(cx).focus_handle(cx).focus(window, cx);
    });
    settle(cx);
    let press = |cx: &mut VisualTestContext| {
        enter(cx, Some(false));
        drain_preference_writer(cx, &app);
        enter(cx, None);
        settle(cx);
    };
    let error = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| {
            app.operation_error.as_deref().map(str::to_owned)
        })
    };
    press(cx);
    assert!(
        error(cx).is_some_and(|error| error.starts_with("Could not save settings:")),
        "the save fails and says so"
    );
    let other = "Could not fetch origin: the remote hung up";
    app.update(cx, |app, cx| {
        app.operation_error = Some(other.into());
        cx.notify();
    });
    settle(cx);
    std::fs::remove_dir(&store).unwrap();
    press(cx);
    assert_eq!(
        crate::preferences::Preferences::load()
            .settings
            .default_branch,
        "trunk",
        "a fresh press saves it"
    );
    assert_eq!(
        error(cx).as_deref(),
        Some(other),
        "the other operation's error stands"
    );
}

/// As above, with a repository open, whose Git identity form, Name,
/// Email and its buttons, takes the place of Choose a project.
#[gpui::test]
fn tab_keeps_the_identity_form_in_view(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = crate::tags::tests::tagged_repository(fixture.path());
    let (app, cx) = crate::tags::tests::window(cx, &repo);
    cx.update(|_, cx| theme_editor::init(cx));
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_settings(window, cx)));
    assert_tab_keeps_controls_in_view(&app, cx, 33);
}

/// Tab walks Settings from its first control until focus returns to it,
/// then Shift-Tab walks back, through at least `controls` page controls.
fn assert_tab_keeps_controls_in_view(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    controls: usize,
) {
    use crate::tags::tests::draw;

    cx.simulate_resize(size(px(1000.), px(680.)));
    settle(cx);
    let page = cx.read(|cx| app.read(cx).theme_editor.page().clone());
    let room = cx.read(appearance::button_ring_room);
    // Takes one key and returns the control it focused, if that control
    // is on the page rather than in the window's header.
    let step = |cx: &mut VisualTestContext, key: &str| -> Option<FocusHandle> {
        page.take_painted();
        cx.simulate_keystrokes(key);
        draw(cx);
        let (focused, on_page) = cx.update(|window, cx| {
            let on_page = window
                .context_stack()
                .iter()
                .any(|context| context.contains(theme_editor::SETTINGS_CONTEXT));
            (window.focused(cx).expect("{key} keeps focus"), on_page)
        });
        if !on_page {
            return None;
        }
        let frames = page.take_painted();
        assert!(!frames.is_empty(), "{key} paints the page");
        let slack = px(0.01);
        for (index, frame) in frames.iter().enumerate() {
            let ring = frame
                .control
                .unwrap_or_else(|| panic!("frame {index} after {key} draws the focused control"))
                .dilate(room);
            assert!(
                ring.top() + slack >= frame.viewport.top()
                    && ring.bottom() <= frame.viewport.bottom() + slack,
                "frame {index} after {key} paints the focused control with its ring, \
                 {ring:?}, outside the page, {:?}",
                frame.viewport
            );
        }
        Some(focused)
    };
    // With nothing focused a key reaches no binding; start the walk.
    cx.update(|window, cx| window.focus_next(cx));
    settle(cx);
    let mut order: Vec<FocusHandle> = Vec::new();
    let mut deepest = px(0.);
    for _ in 0..200 {
        let Some(focused) = step(cx, "tab") else {
            continue;
        };
        if order.first() == Some(&focused) {
            break;
        }
        order.push(focused);
        deepest = deepest.min(page.scroll().offset().y);
    }
    assert!(
        order.len() >= controls,
        "Tab reached {} Settings controls",
        order.len()
    );
    let viewport = page.scroll().bounds().size.height;
    assert!(
        deepest < -viewport,
        "Tab scrolled the page past its first screen ({deepest:?}, {viewport:?} tall)"
    );
    // Back from the first control: Shift-Tab leaves the page for the
    // header, then walks the page from its foot to its top.
    let mut back: Vec<FocusHandle> = Vec::new();
    let mut highest = deepest;
    for _ in 0..200 {
        if let Some(focused) = step(cx, "shift-tab") {
            if back.first() == Some(&focused) {
                break;
            }
            back.push(focused);
            highest = highest.max(page.scroll().offset().y);
        }
    }
    back.reverse();
    assert_eq!(back, order, "Shift-Tab walks the same controls back");
    assert!(
        highest > -viewport,
        "Shift-Tab scrolled back to the page's first screen ({highest:?})"
    );
}

/// A Tab-focused, enabled Settings Switch draws the Button focus ring, 2 px
/// of full accent 1 px outside its track, whole inside every clip, at the
/// default and the largest interface size, and gaining focus moves nothing;
/// no unfocused Switch draws one. Hovering an enabled unchecked Switch lifts
/// its track to `Palette::switch_hover`; a checked or disabled one keeps its
/// resting fill.
#[gpui::test]
fn a_focused_switch_draws_the_button_ring_whole_and_moves_nothing(cx: &mut TestAppContext) {
    use gpui_kit::{ScaledPixels, component::ActiveTheme as _};

    /// Switch tracks (the 36 x 20 filled quads) with their fills, the
    /// Button-ring quads with whether their clip holds them whole, and the
    /// bounds of every other quad, in paint order.
    type Frame = (
        Vec<(Bounds<Pixels>, Background)>,
        Vec<(Bounds<Pixels>, bool)>,
        Vec<Bounds<Pixels>>,
    );
    fn frame(cx: &mut VisualTestContext) -> Frame {
        cx.update(|window, cx| {
            let scale = window.scale_factor();
            let logical = |b: Bounds<ScaledPixels>| {
                Bounds::from_corners(
                    point(px(b.left().as_f32() / scale), px(b.top().as_f32() / scale)),
                    point(
                        px(b.right().as_f32() / scale),
                        px(b.bottom().as_f32() / scale),
                    ),
                )
            };
            let ring = appearance::BUTTON_FOCUS_RING;
            let ring_color = cx.theme().ring.alpha(ring.opacity);
            let (mut tracks, mut sides, mut others) = (Vec::new(), Vec::new(), Vec::new());
            for quad in window.painted_quads() {
                let bounds = logical(quad.bounds);
                if quad.background.is_transparent()
                    && quad.border_color == ring_color
                    && quad.border_widths.top.as_f32() == ring.width.as_f32() * scale
                {
                    sides.push((quad.bounds, quad.content_mask.bounds));
                } else if !quad.background.is_transparent() && bounds.size == size(px(36.), px(20.))
                {
                    tracks.push((bounds, quad.background));
                } else {
                    others.push(bounds);
                }
            }
            // The kit paints a ring as one quad per side, each masked to
            // its side: the ring is whole when those masks cover it.
            let mut rings: Vec<(Bounds<Pixels>, bool)> = Vec::new();
            for (ring, _) in &sides {
                if rings.iter().any(|(seen, _)| *seen == logical(*ring)) {
                    continue;
                }
                let covered = sides
                    .iter()
                    .filter(|(other, _)| other == ring)
                    .map(|(_, mask)| *mask)
                    .reduce(|a, b| a.union(&b))
                    .unwrap();
                let whole = covered.left() <= ring.left()
                    && covered.top() <= ring.top()
                    && covered.right() >= ring.right()
                    && covered.bottom() >= ring.bottom();
                rings.push((logical(*ring), whole));
            }
            (tracks, rings, others)
        })
    }
    let around = |track: Bounds<Pixels>| {
        let room = appearance::BUTTON_FOCUS_RING.gap + appearance::BUTTON_FOCUS_RING.width;
        track.dilate(room)
    };

    let (app, cx) = open_app(cx);
    // Enable both Settings -> Updates switches (which stay intentionally
    // disabled on unbundled dev builds or before automatic checks are opted in)
    // so Tab rings and verifies every Settings switch track on all platforms.
    cx.update(|_, cx| {
        let mut snap = crate::updater::AppUpdater::snapshot(cx);
        snap.origin = gitturtle_updater::InstallOrigin::UserLocal {
            executable: std::path::PathBuf::from("/home/tester/.local/bin/gitturtle"),
        };
        snap.auto_check_updates = true;
        snap.auto_install_on_quit = false;
        snap.store_corrupt = None;
        snap.draining_for_restart = false;
        crate::updater::AppUpdater::set_snapshot_for_test(snap, cx);
    });
    let midnight = ThemeSelection::BuiltIn(ThemeChoice::Midnight);
    let select = |cx: &mut VisualTestContext, follow_system: bool| {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.settings.theme = midnight;
                app.settings.follow_system = follow_system;
                app.apply_appearance(window, cx);
            })
        });
        settle(cx);
    };
    select(cx, false);
    for (interface, height) in [(13, 3000.), (18, 6000.)] {
        cx.simulate_resize(size(px(1440.), px(height)));
        cx.update(|window, cx| appearance::apply_text_sizes(interface, 12, window, cx));
        cx.update(|window, cx| window.blur(cx));
        settle(cx);
        let (tracks, rings, others) = frame(cx);
        let switches: Vec<_> = tracks.iter().map(|(track, _)| *track).collect();
        assert!(switches.len() >= 3, "{interface} pt: {switches:?}");
        assert!(
            !rings
                .iter()
                .any(|(ring, _)| switches.iter().any(|t| around(*t) == *ring)),
            "{interface} pt: an unfocused switch draws a ring"
        );
        let mut seen = Vec::new();
        // With nothing focused a key reaches no binding; start the walk.
        cx.update(|window, cx| window.focus_next(cx));
        for _ in 0..300 {
            if seen.len() == switches.len() {
                break;
            }
            cx.simulate_keystrokes("tab");
            settle(cx);
            let (now_tracks, now_rings, now_others) = frame(cx);
            let ringed: Vec<_> = now_rings
                .iter()
                .filter(|(ring, _)| switches.iter().any(|t| around(*t) == *ring))
                .collect();
            let [(ring, whole)] = ringed[..] else {
                assert!(ringed.is_empty(), "{interface} pt: {ringed:?}");
                continue;
            };
            assert!(whole, "{interface} pt: a clip cuts the ring {ring:?}");
            assert_eq!(
                now_tracks.iter().map(|(t, _)| *t).collect::<Vec<_>>(),
                switches,
                "{interface} pt: a switch moved"
            );
            let missing = |from: &[Bounds<Pixels>], to: &[Bounds<Pixels>]| {
                let mut left = to.to_vec();
                from.iter()
                    .filter(|b| match left.iter().position(|o| o == *b) {
                        Some(at) => {
                            left.remove(at);
                            false
                        }
                        None => true,
                    })
                    .copied()
                    .collect::<Vec<_>>()
            };
            let (gone, came) = (missing(&others, &now_others), missing(&now_others, &others));
            assert!(
                gone.is_empty() && came.is_empty(),
                "{interface} pt: focus moved quads: {gone:?} became {came:?}"
            );
            if !seen.contains(ring) {
                seen.push(*ring);
            }
        }
        assert_eq!(
            seen.len(),
            switches.len(),
            "{interface} pt: Tab rings every switch"
        );
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    cx.simulate_resize(size(px(1440.), px(3000.)));
    cx.update(|window, cx| window.blur(cx));

    // The Follow system switch, hovered: unchecked, then checked.
    let hovered_fill = |cx: &mut VisualTestContext| {
        settle(cx);
        let area = shown(cx, "follow-system-switch").unwrap();
        let (tracks, _, _) = frame(cx);
        let (track, _) = *tracks
            .iter()
            .find(|(track, _)| area.contains(&track.center()))
            .unwrap();
        cx.simulate_mouse_move(track.center(), None, Modifiers::default());
        settle(cx);
        let (tracks, _, _) = frame(cx);
        let fill = tracks.iter().find(|(t, _)| *t == track).unwrap().1;
        cx.simulate_mouse_move(point(px(4.), px(4.)), None, Modifiers::default());
        fill
    };
    let fill = |color: u32| Background::from(Hsla::from(rgb(color)));
    select(cx, false);
    let unchecked = hovered_fill(cx);
    assert_eq!(unchecked, fill(cx.read(palette).switch_hover()));
    assert_ne!(unchecked, fill(cx.read(palette).border));
    select(cx, true);
    let checked = hovered_fill(cx);
    assert_eq!(
        checked,
        fill(cx.read(palette).accent),
        "a checked track keeps its accent"
    );

    #[cfg(target_os = "linux")]
    {
        // The Omarchy theme disables Follow system: its track keeps its
        // faded resting fill under the pointer.
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().join("current");
        std::fs::create_dir_all(root.join("theme")).unwrap();
        let colors = include_bytes!("../tests/fixtures/omarchy/tokyo-night.toml");
        std::fs::write(root.join("theme/colors.toml"), colors).unwrap();
        std::fs::write(root.join("theme.name"), "tokyo-night\n").unwrap();
        cx.update(|_, cx| drop(appearance::omarchy::install(Some(root.clone()), cx)));
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.settings.theme = ThemeSelection::Omarchy;
                app.settings.follow_system = false;
                app.apply_appearance(window, cx);
            })
        });
        let disabled = hovered_fill(cx);
        assert_eq!(disabled, fill(cx.read(palette).border).opacity(0.5));
    }
}
