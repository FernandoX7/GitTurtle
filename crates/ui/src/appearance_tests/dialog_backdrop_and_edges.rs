use super::*;
use core::prelude::v1::test;

/// In every palette a dialog's backdrop dims the page until the dialog's
/// surface stands at least 1.05:1 lighter than every page surface beneath
/// it, with no more than 60% black and no more black than that takes;
/// where 60% cannot lift a near-black canvas that far, the dialog is at
/// least level with every dimmed surface wherever 60% allows that. With
/// the kit's 20% black, Midnight's dialog was darker than History's
/// dimmed panel (1.03:1 the other way) and 1.00:1 over the dimmed
/// subtle; there its edge keeps 3:1 against the dialog and the dimmed
/// page alike.
#[test]
fn every_dialog_stands_above_the_page_its_backdrop_dims() {
    /// The least lift of `canvas` over the page surfaces dimmed by
    /// `alpha`, below 1 where one dimmed surface is lighter.
    fn lift(palette: Palette, alpha: f64) -> f64 {
        [palette.canvas, palette.panel, palette.subtle]
            .map(|surface| {
                let dimmed = backdrop_over(surface, alpha);
                let ratio = contrast(palette.canvas, dimmed);
                if luminance(palette.canvas) >= luminance(dimmed) {
                    ratio
                } else {
                    1. / ratio
                }
            })
            .into_iter()
            .fold(f64::INFINITY, f64::min)
    }
    let mut lifted = 0;
    let mut failures = Vec::new();
    for (name, palette) in test_palettes() {
        let alpha = palette.dialog_backdrop();
        let kit = if palette.is_light() { 0.05 } else { 0.2 };
        if !(kit..=f64::from(DIALOG_BACKDROP_MAX_PERCENT) / 100.).contains(&alpha) {
            failures.push(format!("{name}: backdrop {alpha}"));
        }
        let most = lift(palette, f64::from(DIALOG_BACKDROP_MAX_PERCENT) / 100.);
        // Where even 60% cannot leave the dialog level with the dimmed
        // page, as over a black canvas, more black would not help: the
        // kit's own dim stays.
        if most < 1. {
            if (alpha - kit).abs() > 1e-9 {
                failures.push(format!("{name}: {alpha} where no dim helps"));
            }
            continue;
        }
        let floor = if most >= DIALOG_LIFT { DIALOG_LIFT } else { 1. };
        let reached = lift(palette, alpha);
        if reached < floor {
            failures.push(format!("{name}: {reached:.3}:1 at {alpha}, needs {floor}"));
        }
        if alpha > kit + 0.005 && lift(palette, alpha - 0.01) >= floor {
            failures.push(format!("{name}: {alpha} where {} lifts it", alpha - 0.01));
        }
        lifted += usize::from(floor == DIALOG_LIFT);
    }
    assert!(failures.is_empty(), "{failures:#?}");
    assert!(lifted >= 20, "the built-in palettes lift: {lifted}");

    let midnight = ThemeChoice::Midnight.palette();
    let alpha = midnight.dialog_backdrop();
    assert!(
        alpha > 0.2,
        "Midnight's backdrop {alpha} darkens past the kit's"
    );
    for surface in [midnight.canvas, midnight.panel, midnight.subtle] {
        let dimmed = backdrop_over(surface, alpha);
        let edge = contrast(midnight.border, dimmed);
        assert!(
            edge >= POPUP_EDGE,
            "Midnight's edge over #{dimmed:06x}: {edge:.3}:1"
        );
    }
    assert!(contrast(midnight.border, midnight.canvas) >= POPUP_EDGE);
}

/// Applying a palette installs its backdrop as the kit's overlay, which
/// every dialog draws beneath itself.
#[gpui::test]
fn the_applied_overlay_is_the_palettes_backdrop(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        for choice in [ThemeChoice::Midnight, ThemeChoice::Daylight] {
            choice.apply(None, cx);
            let overlay = Theme::global(cx).colors.overlay;
            let alpha = choice.palette().dialog_backdrop() as f32;
            assert!(
                overlay.l == 0. && (overlay.a - alpha).abs() < 1e-6,
                "{choice:?}: overlay {overlay:?}, backdrop {alpha}"
            );
        }
    });
}

/// A probe that opens a bare kit dialog holding `dialog-edge-probe`.
struct DialogProbe;

impl gpui::Render for DialogProbe {
    fn render(
        &mut self,
        _window: &mut gpui::Window,
        _cx: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        use gpui_kit::Styled as _;
        gpui::div().size_full()
    }
}

/// A window holding [`DialogProbe`] with its dialog open.
pub(crate) fn dialog_probe(cx: &mut gpui::TestAppContext) -> &mut gpui::VisualTestContext {
    use gpui_kit::component::{Root, WindowExt as _};
    use gpui_kit::{AppContext as _, InteractiveElement as _, ParentElement as _, Styled as _};
    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|window, cx| {
        let probe = cx.new(|_| DialogProbe);
        Root::new(probe, window, cx)
    });
    cx.simulate_resize(gpui::size(gpui::px(800.), gpui::px(600.)));
    cx.update(|window, cx| {
        window.open_dialog(cx, |dialog, _, _| {
            dialog.title("Probe").child(
                gpui::div()
                    .debug_selector(|| "dialog-edge-probe".into())
                    .h(gpui::px(40.)),
            )
        })
    });
    crate::test_support::draw(cx);
    cx.executor()
        .advance_clock(*gpui_kit::component::dialog::ANIMATION_DURATION);
    crate::test_support::draw(cx);
    cx
}

/// The border colours of the dialog panel the last frame painted: the
/// smallest quad with a 1 px border on every side around the probe's
/// content, each colour once.
pub(crate) fn painted_dialog_edge(cx: &mut gpui::VisualTestContext) -> Vec<Hsla> {
    let content = cx
        .debug_bounds("dialog-edge-probe")
        .expect("the dialog's content");
    cx.update(|window, _| {
        let scale = window.scale_factor();
        let logical = |value: gpui_kit::ScaledPixels| gpui::px(value.as_f32() / scale);
        let quads = window.painted_quads();
        let bordered = |quad: &&gpui_kit::Quad| {
            let widths = quad.border_widths;
            [widths.top, widths.right, widths.bottom, widths.left]
                .iter()
                .all(|width| logical(*width) == gpui::px(1.))
        };
        let holds = |quad: &&gpui_kit::Quad| {
            logical(quad.bounds.left()) < content.left()
                && logical(quad.bounds.top()) < content.top()
                && logical(quad.bounds.right()) > content.right()
                && logical(quad.bounds.bottom()) > content.bottom()
        };
        let area = |quad: &&gpui_kit::Quad| {
            logical(quad.bounds.size.width).as_f32() * logical(quad.bounds.size.height).as_f32()
        };
        let panel = quads
            .iter()
            .filter(bordered)
            .filter(holds)
            .min_by(|a, b| area(a).total_cmp(&area(b)))
            .expect("the dialog paints a bordered panel around its content")
            .bounds;
        let mut edges = Vec::new();
        for quad in quads
            .iter()
            .filter(|quad| quad.bounds == panel)
            .filter(bordered)
        {
            if !edges.contains(&quad.border_color) {
                edges.push(quad.border_color);
            }
        }
        edges
    })
}

/// A kit dialog draws its panel's 1 px edge in the theme's `dialog_edge`
/// where an application sets one, and in the shared `border` otherwise,
/// as upstream does. The page's `border` is fitted against the page, not
/// against a dialog over a dimmed page: 1.28:1 in Braden.
#[gpui::test]
fn a_dialog_draws_its_edge_in_the_themes_dialog_edge(cx: &mut gpui::TestAppContext) {
    let cx = dialog_probe(cx);
    let unset = cx.update(|_, cx| {
        let theme = Theme::global_mut(cx);
        theme.dialog_edge = None;
        theme.border
    });
    crate::test_support::draw(cx);
    assert_eq!(painted_dialog_edge(cx), vec![unset], "unset: the border");
    let edge = Hsla::from(rgb(0x7a3e9d));
    cx.update(|_, cx| Theme::global_mut(cx).dialog_edge = Some(edge));
    crate::test_support::draw(cx);
    assert_eq!(painted_dialog_edge(cx), vec![edge], "set: the dialog edge");
}

/// Enter on a Button Tab focused in a dialog's body presses that Button,
/// once, as the key goes down, and runs no default action: the ring
/// shows the control the keyboard acts on (`DESIGN.md`, "Keyboard").
/// A held Enter's repeats and its release press nothing more. In a
/// single-line field and on the default Button, Enter is the dialog's
/// default action, as before, and a multi-line field takes it as a new
/// line. Bound to the kit's Confirm, Enter on the body's Button ran the
/// default action and pressed nothing.
#[gpui::test]
fn enter_presses_the_focused_button_in_a_dialog(cx: &mut gpui::TestAppContext) {
    use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
    use gpui_kit::component::{Root, WindowExt as _};
    use gpui_kit::{AppContext as _, Focusable as _, KeyDownEvent, Keystroke, ParentElement as _};
    use std::{cell::Cell, rc::Rc};
    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|window, cx| {
        let probe = cx.new(|_| DialogProbe);
        Root::new(probe, window, cx)
    });
    cx.simulate_resize(gpui::size(gpui::px(800.), gpui::px(600.)));
    let (presses, confirms) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let press = cx.update(|_, cx| cx.focus_handle());
    let (field, notes) = cx.update(|window, cx| {
        (
            cx.new(|cx| InputState::new(window, cx)),
            cx.new(|cx| TextareaState::new(window, cx)),
        )
    });
    cx.update(|window, cx| {
        let (presses, confirms) = (presses.clone(), confirms.clone());
        let (press, field, notes) = (press.clone(), field.clone(), notes.clone());
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (presses, confirms) = (presses.clone(), confirms.clone());
            dialog
                .title("Probe")
                .child(Textarea::new(&notes))
                .child(Input::new(&field))
                .child(
                    crate::controls::button("probe-press", "Press", "", false)
                        .track_focus(&press)
                        .on_click(move |_, _, _| presses.set(presses.get() + 1)),
                )
                .footer(crate::scroll_cue::dialog_footer("OK", Some("Cancel")))
                .on_ok(move |_, _, _| {
                    confirms.set(confirms.get() + 1);
                    false
                })
        })
    });
    crate::test_support::draw(cx);
    let focused = |cx: &mut gpui::VisualTestContext, handle: &gpui::FocusHandle| {
        cx.update(|window, _| handle.is_focused(window))
    };
    let field_focus = cx.update(|_, cx| field.read(cx).focus_handle(cx));
    cx.update(|window, cx| window.focus(&field_focus, cx));
    crate::test_support::draw(cx);
    cx.simulate_keystrokes("tab");
    crate::test_support::draw(cx);
    assert!(focused(cx, &press), "Tab moves from the field onto Press");

    cx.simulate_keystrokes("enter");
    assert_eq!(
        (presses.get(), confirms.get()),
        (1, 0),
        "Enter presses Press"
    );
    for _ in 0..2 {
        cx.simulate_event(KeyDownEvent {
            keystroke: Keystroke::parse("enter").unwrap(),
            is_held: true,
            prefer_character_input: false,
        });
    }
    // Its release; a key-down before it is one more repeat, which
    // presses nothing under X11 too.
    let enter_up = |cx: &mut gpui::VisualTestContext| {
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: Keystroke::parse("enter").unwrap(),
        })
    };
    enter_up(cx);
    cx.simulate_keystrokes("enter");
    enter_up(cx);
    assert_eq!(
        (presses.get(), confirms.get()),
        (2, 0),
        "a held Enter's repeats press nothing; a fresh press presses once"
    );
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));

    cx.update(|window, cx| window.focus(&field_focus, cx));
    crate::test_support::draw(cx);
    cx.simulate_keystrokes("enter");
    enter_up(cx);
    assert_eq!(
        (presses.get(), confirms.get()),
        (2, 1),
        "in the field, the default"
    );

    let notes_focus = cx.update(|_, cx| notes.read(cx).focus_handle(cx));
    cx.update(|window, cx| window.focus(&notes_focus, cx));
    crate::test_support::draw(cx);
    cx.simulate_keystrokes("enter");
    assert_eq!(
        (presses.get(), confirms.get()),
        (2, 1),
        "in the notes, no default"
    );
    assert_eq!(cx.update(|_, cx| notes.read(cx).value().to_string()), "\n");

    // The default Button: the footer's last, after Cancel.
    cx.update(|window, cx| window.focus(&press, cx));
    crate::test_support::draw(cx);
    cx.simulate_keystrokes("tab tab");
    crate::test_support::draw(cx);
    cx.simulate_keystrokes("enter");
    assert_eq!(
        (presses.get(), confirms.get()),
        (2, 2),
        "on OK, the default"
    );
}

/// A window holding the dialog layer, 800 × 600, with nothing open.
fn enter_probe(cx: &mut gpui::TestAppContext) -> &mut gpui::VisualTestContext {
    use gpui_kit::AppContext as _;
    use gpui_kit::component::Root;
    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|window, cx| {
        let probe = cx.new(|_| DialogProbe);
        Root::new(probe, window, cx)
    });
    cx.simulate_resize(gpui::size(gpui::px(800.), gpui::px(600.)));
    cx
}

fn key_down(cx: &mut gpui::VisualTestContext, key: &str, is_held: bool) {
    cx.simulate_event(gpui_kit::KeyDownEvent {
        keystroke: gpui_kit::Keystroke::parse_with_os(key, crate::shortcuts::host_os()).unwrap(),
        is_held,
        prefer_character_input: false,
    });
    crate::test_support::draw(cx);
}

fn key_up(cx: &mut gpui::VisualTestContext, key: &str) {
    cx.simulate_event(gpui_kit::KeyUpEvent {
        keystroke: gpui_kit::Keystroke::parse_with_os(key, crate::shortcuts::host_os()).unwrap(),
    });
    crate::test_support::draw(cx);
}

/// Opens dialog A, its focused body Button Delete… opening confirmation
/// B, whose default action counts a write: over A where `nested`, else
/// once A has closed, as Git profiles' Delete… opens Delete saved
/// profile. Returns the writes B ran.
fn open_delete(
    cx: &mut gpui::VisualTestContext,
    nested: bool,
) -> std::rc::Rc<std::cell::Cell<usize>> {
    use gpui_kit::ParentElement as _;
    use gpui_kit::component::WindowExt as _;
    let writes = std::rc::Rc::new(std::cell::Cell::new(0));
    let press = cx.update(|_, cx| cx.focus_handle());
    cx.update(|window, cx| {
        let (writes, press) = (writes.clone(), press.clone());
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let writes = writes.clone();
            dialog
                .title("A")
                .child(
                    crate::controls::button("delete", "Delete…", "", false)
                        .track_focus(&press)
                        .on_click(move |_, window, cx| {
                            if !nested {
                                window.close_dialog(cx);
                            }
                            let writes = writes.clone();
                            window.open_alert_dialog(cx, move |dialog, _, _| {
                                let writes = writes.clone();
                                dialog
                                    .title("B")
                                    .footer(crate::scroll_cue::dialog_footer(
                                        "Delete profile",
                                        Some("Cancel"),
                                    ))
                                    .on_ok(move |_, _, _| {
                                        writes.set(writes.get() + 1);
                                        true
                                    })
                            });
                        }),
                )
                .footer(crate::scroll_cue::dialog_footer("Close", None))
        })
    });
    crate::test_support::draw(cx);
    cx.update(|window, cx| window.focus(&press, cx));
    crate::test_support::draw(cx);
    writes
}

/// Enter held on a body Button that opens a confirmation, over its
/// dialog (`nested`) or in its place, runs no write: the press opens it,
/// and the held key's repeats reach a dialog that waits for that press
/// to come up and confirms only on a fresh one. A released press leaves
/// it open, and a fresh Enter then confirms it. The dialog's `Confirm`
/// binding took every repeat, so one press ran the write.
fn held_enter_on_a_button_that_opens_a_confirmation(cx: &mut gpui::TestAppContext, nested: bool) {
    use gpui_kit::component::WindowExt as _;
    let cx = enter_probe(cx);
    let writes = open_delete(cx, nested);
    key_down(cx, "enter", false);
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
    key_down(cx, "enter", true);
    key_down(cx, "enter", true);
    key_up(cx, "enter");
    assert_eq!(
        writes.get(),
        0,
        "nested {nested}: a held Enter ran no write"
    );
    key_down(cx, "enter", false);
    key_up(cx, "enter");
    assert_eq!(writes.get(), 1, "nested {nested}: a fresh Enter confirms");
}

#[gpui::test]
fn a_held_enter_never_confirms_what_it_opened_over_its_dialog(cx: &mut gpui::TestAppContext) {
    held_enter_on_a_button_that_opens_a_confirmation(cx, true);
}

#[gpui::test]
fn a_held_enter_never_confirms_what_it_opened_in_its_dialogs_place(cx: &mut gpui::TestAppContext) {
    held_enter_on_a_button_that_opens_a_confirmation(cx, false);
}

/// Under X11 a held key's repeats arrive as fresh presses with no
/// release between them: a second Enter going down before the first
/// comes up confirms nothing in the confirmation the first opened.
#[gpui::test]
fn a_repeat_that_looks_fresh_waits_for_the_enter_that_opened_the_dialog(
    cx: &mut gpui::TestAppContext,
) {
    let cx = enter_probe(cx);
    let writes = open_delete(cx, true);
    key_down(cx, "enter", false);
    key_down(cx, "enter", false);
    key_down(cx, "enter", false);
    assert_eq!(
        writes.get(),
        0,
        "no confirm before the opening Enter comes up"
    );
    key_up(cx, "enter");
    key_down(cx, "enter", false);
    assert_eq!(writes.get(), 1, "a fresh press after it confirms");
}

/// A dialog opened with no Enter down takes its first Enter, once, as
/// the key goes down; the held key's repeats confirm nothing more, and
/// Space on a body Button acts as it comes up, opening nothing early.
#[gpui::test]
fn a_dialog_opened_with_no_enter_down_confirms_on_the_first_press(cx: &mut gpui::TestAppContext) {
    use gpui_kit::component::WindowExt as _;
    let cx = enter_probe(cx);
    let confirms = std::rc::Rc::new(std::cell::Cell::new(0));
    cx.update(|window, cx| {
        let confirms = confirms.clone();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let confirms = confirms.clone();
            dialog
                .title("Opened by a click")
                .footer(crate::scroll_cue::dialog_footer("OK", Some("Cancel")))
                .on_ok(move |_, _, _| {
                    confirms.set(confirms.get() + 1);
                    false
                })
        })
    });
    crate::test_support::draw(cx);
    key_down(cx, "enter", false);
    assert_eq!(confirms.get(), 1, "the first Enter confirms");
    key_down(cx, "enter", true);
    key_down(cx, "enter", true);
    key_up(cx, "enter");
    assert_eq!(confirms.get(), 1, "a held Enter's repeats confirm nothing");
    cx.update(|window, cx| window.close_all_dialogs(cx));
    crate::test_support::draw(cx);

    let writes = open_delete(cx, true);
    key_down(cx, "space", false);
    key_down(cx, "space", true);
    assert!(
        cx.update(|window, cx| window.has_active_dialog(cx)),
        "A stays open"
    );
    key_up(cx, "space");
    assert_eq!(
        writes.get(),
        0,
        "Space opened the confirmation and ran nothing"
    );
}

/// In every palette a dialog's edge holds 3:1 against the dialog's
/// surface and against every page surface its backdrop dims, keeping
/// `border` where that already does and otherwise taking the least step
/// toward the text side that does. Braden's `border` stood 1.28:1 off its
/// dialog, and the popup edge's 1.4:1 left its edge 1.41:1 off the dimmed
/// page. Every applied palette draws its dialog in that edge.
#[gpui::test]
fn every_dialog_edge_holds_against_the_dialog_and_the_dimmed_page(cx: &mut gpui::TestAppContext) {
    let mut failures = Vec::new();
    for (name, palette) in test_palettes() {
        let edge = palette.dialog_edge();
        let alpha = palette.dialog_backdrop();
        let surfaces = [
            ("dialog", palette.canvas),
            ("dimmed canvas", backdrop_over(palette.canvas, alpha)),
            ("dimmed panel", backdrop_over(palette.panel, alpha)),
            ("dimmed subtle", backdrop_over(palette.subtle, alpha)),
        ];
        let least = |color: u32| {
            surfaces
                .iter()
                .map(|&(_, surface)| contrast(color, surface))
                .fold(f64::INFINITY, f64::min)
        };
        for (surface, color) in surfaces {
            let ratio = contrast(edge, color);
            if ratio < DIALOG_EDGE {
                failures.push(format!(
                    "{name}: #{edge:06x} on the {surface} #{color:06x} {ratio:.3}:1"
                ));
            }
        }
        if least(palette.border) >= DIALOG_EDGE {
            if edge != palette.border {
                failures.push(format!("{name}: #{edge:06x} where the border clears"));
            }
        } else {
            // The edge is a step from the border toward the text side,
            // and the step before it, one 256th nearer the border,
            // misses the rule: it moves no further than it must.
            let extreme = if palette.is_light() {
                0x000000
            } else {
                0xffffff
            };
            let nth = |n: u32| {
                [16, 8, 0].into_iter().fold(0, |color, shift| {
                    let from = (palette.border >> shift) & 0xff;
                    let to = (extreme >> shift) & 0xff;
                    color | (((from * (256 - n) + to * n) / 256) << shift)
                })
            };
            match (1..=256).find(|&n| nth(n) == edge) {
                Some(n) if least(nth(n - 1)) < DIALOG_EDGE => {}
                _ => failures.push(format!("{name}: #{edge:06x} is not the least step")),
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
    let braden = ThemeChoice::Daylight.palette();
    assert_ne!(braden.dialog_edge(), braden.border, "Braden's edge moves");

    let cx = dialog_probe(cx);
    for (name, palette) in test_palettes() {
        cx.update(|window, cx| palette.apply(palette.is_light(), Some(window), cx));
        crate::test_support::draw(cx);
        assert_eq!(
            painted_dialog_edge(cx),
            vec![Hsla::from(rgb(palette.dialog_edge()))],
            "{name}: the dialog draws its edge"
        );
    }
}

/// A dialog's bordered Cancel (`tags::dialog_cancel`) draws the dialog's
/// edge at rest, hovered and pressed in every palette, 3:1 or more
/// against the dialog around it. In the page's `border` it stood 1.28:1
/// off Braden's dialog, and the kit sets a secondary Button's edge from
/// its theme in each of those states, over any colour its caller gives.
#[gpui::test]
fn a_dialogs_cancel_draws_the_dialog_edge_in_every_state(cx: &mut gpui::TestAppContext) {
    use gpui_kit::component::{Root, WindowExt as _};
    use gpui_kit::{
        AppContext as _, InteractiveElement as _, Modifiers, MouseButton, ParentElement as _, point,
    };
    cx.update(gpui_kit::init);
    // The dialog otherwise slides in on the wall clock, its Cancel
    // moving between the bounds read and the press.
    cx.update(|cx| cx.set_reduce_motion(true));
    let (_, cx) = cx.add_window_view(|window, cx| {
        let probe = cx.new(|_| DialogProbe);
        Root::new(probe, window, cx)
    });
    cx.simulate_resize(gpui::size(gpui::px(800.), gpui::px(600.)));
    cx.update(|window, cx| {
        window.open_dialog(cx, |dialog, _, _| {
            dialog.title("Probe").child(
                crate::scroll_cue::dialog_cancel("probe-cancel", "Cancel")
                    .debug_selector(|| "probe-cancel".into()),
            )
        })
    });
    let mut failures = Vec::new();
    for (name, palette) in test_palettes() {
        cx.update(|window, cx| palette.apply(palette.is_light(), Some(window), cx));
        crate::test_support::draw(cx);
        let edge = palette.dialog_edge();
        let ratio = contrast(edge, palette.canvas);
        if ratio < DIALOG_EDGE {
            failures.push(format!("{name}: #{edge:06x} {ratio:.3}:1 on the dialog"));
        }
        let center = cx
            .debug_bounds("probe-cancel")
            .expect("the Cancel")
            .center();
        let painted = |cx: &mut gpui::VisualTestContext| {
            crate::test_support::draw(cx);
            crate::test_support::painted_edges(cx, "probe-cancel")
        };
        let rest = painted(cx);
        cx.simulate_mouse_move(center, None, Modifiers::default());
        let hovered = painted(cx);
        cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
        let pressed = painted(cx);
        cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
        let away = point(gpui::px(-1.), gpui::px(-1.));
        cx.simulate_mouse_move(away, None, Modifiers::default());
        for (state, edges) in [
            ("at rest", rest),
            ("hovered", hovered),
            ("pressed", pressed),
        ] {
            if edges != vec![Hsla::from(rgb(edge))] {
                failures.push(format!("{name} {state}: {edges:?}, not #{edge:06x}"));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// In every palette, light and dark, a scrollbar's thumb holds 2:1
/// against each surface its track lies on, the canvas, the panel,
/// `subtle` and the raised surface the pickers' tracks rest on, as fitted
/// and as drawn a channel step nearer that surface, keeping `border`
/// where that already does and otherwise taking the least step toward
/// the text side that does, and stays quieter than secondary text there.
/// In `border` it stood 1.52:1 off Midnight's canvas, 1.39:1 off its
/// panel and 1.28:1 off Braden's canvas; fitted without the drawn step,
/// Midnight's #444f5f drew #434e5e on Keyboard Shortcuts' raised track,
/// 1.98:1.
#[test]
fn every_scrollbar_thumb_reads_two_to_one_and_quieter_than_secondary_text() {
    let mut failures = Vec::new();
    let mut moved = 0;
    let (mut light, mut dark) = (0, 0);
    for (name, palette) in test_palettes() {
        if palette.is_light() {
            light += 1;
        } else {
            dark += 1;
        }
        let thumb = palette.scrollbar_thumb();
        let surfaces = [
            ("canvas", palette.canvas),
            ("panel", palette.panel),
            ("subtle", palette.subtle),
            ("raised", palette.raised()),
        ];
        // The least of the colour's contrasts, as fitted and as drawn a
        // channel step nearer each surface.
        let least = |color: u32| {
            surfaces
                .iter()
                .map(|&(_, surface)| {
                    contrast(color, surface).min(contrast(drawn_nearer(color, surface), surface))
                })
                .fold(f64::INFINITY, f64::min)
        };
        for (surface, color) in surfaces {
            let ratio = contrast(thumb, color);
            let drawn = contrast(drawn_nearer(thumb, color), color);
            let text = contrast(palette.muted, color);
            if ratio < SCROLL_THUMB || drawn < SCROLL_THUMB || ratio >= text {
                failures.push(format!(
                    "{name}: #{thumb:06x} {ratio:.3}:1 ({drawn:.3}:1 drawn) on the {surface}, \
                     secondary text {text:.3}:1"
                ));
            }
        }
        if least(palette.border) >= SCROLL_THUMB {
            if thumb != palette.border {
                failures.push(format!("{name}: #{thumb:06x} where the border clears"));
            }
            continue;
        }
        moved += 1;
        // The thumb is a step from the border toward the text side, and
        // the step before it, one 256th nearer the border, misses.
        let extreme = if palette.is_light() {
            0x000000
        } else {
            0xffffff
        };
        let nth = |n: u32| {
            [16, 8, 0].into_iter().fold(0, |color, shift| {
                let from = (palette.border >> shift) & 0xff;
                let to = (extreme >> shift) & 0xff;
                color | (((from * (256 - n) + to * n) / 256) << shift)
            })
        };
        match (1..=256).find(|&n| nth(n) == thumb) {
            Some(n) if least(nth(n - 1)) < SCROLL_THUMB => {}
            _ => failures.push(format!("{name}: #{thumb:06x} is not the least step")),
        }
    }
    assert!(moved > 0, "some palette's thumb moves off its border");
    assert!(
        light > 0 && dark > 0,
        "light and dark palettes: {light}, {dark}"
    );
    let midnight = test_palettes()
        .into_iter()
        .find(|(name, _)| name == "Midnight")
        .expect("Midnight")
        .1;
    let thumb = midnight.scrollbar_thumb();
    assert!(
        contrast(drawn_nearer(thumb, midnight.raised()), midnight.raised()) >= SCROLL_THUMB,
        "Midnight's #{thumb:06x} holds 2:1 drawn on Keyboard Shortcuts' raised track"
    );
    assert!(failures.is_empty(), "{failures:#?}");
}

/// The thumb a scrollbar draws over rows (`Palette::over_rows_thumb`, the
/// Working body's) holds 2:1 by luminance, as fitted and as drawn a
/// channel step nearer, against the panel and a hovered, selected and
/// hovered selected row in every palette, and on the section headings'
/// `subtle`, and stays quieter than secondary text on the rows, which
/// its hovered state takes: the least step
/// from the palette's thumb toward the text, that thumb included. The
/// palette's thumb stood 1.46:1 on Midnight's selected row (#45505f on
/// #223b3b).
#[test]
fn the_thumb_over_rows_reads_two_to_one_on_every_row() {
    let mut failures = Vec::new();
    for (name, palette) in test_palettes() {
        let thumb = palette.over_rows_thumb();
        let rows = palette.thumb_rows();
        if Labels::fit(palette).over_rows_thumb != thumb {
            failures.push(format!("{name}: the labels keep another thumb"));
        }
        // The least of a colour's contrasts, as fitted and as drawn a
        // channel step nearer each row.
        let least = |color: u32| {
            rows.iter()
                .map(|&(_, row)| contrast(color, row).min(contrast(drawn_nearer(color, row), row)))
                .fold(f64::INFINITY, f64::min)
        };
        for (row, color) in rows {
            let ratio = contrast(thumb, color);
            let drawn = contrast(drawn_nearer(thumb, color), color);
            let text = contrast(palette.muted, color);
            if ratio < SCROLL_THUMB || drawn < SCROLL_THUMB || ratio >= text {
                failures.push(format!(
                    "{name}: #{thumb:06x} {ratio:.3}:1 ({drawn:.3}:1 drawn) on the {row}, \
                     secondary text {text:.3}:1"
                ));
            }
        }
        // The section headings' surface, which the palette's thumb is
        // fitted to, holds it too, as fitted and as drawn a channel step
        // nearer.
        let subtle = contrast(thumb, palette.subtle);
        let drawn = contrast(drawn_nearer(thumb, palette.subtle), palette.subtle);
        if subtle < SCROLL_THUMB || drawn < SCROLL_THUMB {
            failures.push(format!(
                "{name}: #{thumb:06x} {subtle:.3}:1 ({drawn:.3}:1 drawn) on the headings' \
                 subtle"
            ));
        }
        // A step from the palette's thumb toward the text, the thumb
        // itself or one whose step before it, one 256th nearer the
        // palette's thumb, misses.
        let base = palette.scrollbar_thumb();
        let nth = |n: u32| {
            [16, 8, 0].into_iter().fold(0, |color, shift| {
                let from = (base >> shift) & 0xff;
                let to = (palette.text >> shift) & 0xff;
                color | (((from * (256 - n) + to * n) / 256) << shift)
            })
        };
        match (0..=256).find(|&n| nth(n) == thumb) {
            Some(0) => {}
            Some(n) if least(nth(n - 1)) < SCROLL_THUMB => {}
            _ => failures.push(format!("{name}: #{thumb:06x} is not the least step")),
        }
    }
    let midnight = ThemeChoice::Midnight.palette();
    assert_ne!(
        midnight.over_rows_thumb(),
        midnight.scrollbar_thumb(),
        "Midnight's thumb moves off its selected row"
    );
    assert!(failures.is_empty(), "{failures:#?}");
}

/// The thumb of a scrollbar on a failed page's notice
/// (`Palette::removed_thumb`), whose track rests on the removed
/// background, holds 2:1 by luminance there, as fitted and as drawn a
/// channel step nearer, in every built-in and Omarchy palette, stays
/// quieter than secondary text there, which its hovered state takes, and
/// is the least step from the palette's thumb toward the text, that thumb
/// included; the labels hold it. The palette's thumb stood 1.66:1 on
/// Ember's removed background and 1.74:1 on Midnight's.
#[test]
fn the_removed_thumb_reads_two_to_one_on_the_removed_background() {
    let mut failures = Vec::new();
    for (name, palette) in test_palettes() {
        let thumb = palette.removed_thumb();
        let surface = palette.removed_background;
        if Labels::fit(palette).removed_thumb != thumb {
            failures.push(format!("{name}: the labels keep another thumb"));
        }
        // The least of a colour's contrasts, as fitted and as drawn a
        // channel step nearer the surface.
        let least = |color: u32| {
            contrast(color, surface).min(contrast(drawn_nearer(color, surface), surface))
        };
        let ratio = contrast(thumb, surface);
        let text = contrast(palette.muted, surface);
        if least(thumb) < SCROLL_THUMB || ratio >= text {
            failures.push(format!(
                "{name}: #{thumb:06x} {ratio:.3}:1 ({:.3}:1 drawn) on #{surface:06x}, \
                 secondary text {text:.3}:1",
                contrast(drawn_nearer(thumb, surface), surface)
            ));
        }
        let base = palette.scrollbar_thumb();
        let nth = |n: u32| {
            [16, 8, 0].into_iter().fold(0, |color, shift| {
                let from = (base >> shift) & 0xff;
                let to = (palette.text >> shift) & 0xff;
                color | (((from * (256 - n) + to * n) / 256) << shift)
            })
        };
        match (0..=256).find(|&n| nth(n) == thumb) {
            Some(0) => {}
            Some(n) if least(nth(n - 1)) < SCROLL_THUMB => {}
            _ => failures.push(format!("{name}: #{thumb:06x} is not the least step")),
        }
    }
    for choice in [ThemeChoice::Ember, ThemeChoice::Midnight] {
        let palette = choice.palette();
        assert_ne!(
            palette.removed_thumb(),
            palette.scrollbar_thumb(),
            "{}: the thumb moves off the removed background",
            choice.label()
        );
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// Where no step toward the text holds 2:1 on every row, as where the
/// text itself reads under 2:1 on a selected row, the thumb over rows
/// takes the least step from the palette's thumb toward white in a dark
/// palette and black in a light one that holds it, and never the text:
/// Midnight and Braden given their selected row's colour as text.
#[test]
fn the_thumb_over_rows_leaves_a_text_that_misses_for_the_extreme() {
    for choice in [ThemeChoice::Midnight, ThemeChoice::Daylight] {
        let mut palette = choice.palette();
        palette.text = palette.selected;
        let name = choice.label();
        let thumb = palette.over_rows_thumb();
        let rows = palette.thumb_rows();
        let least = |color: u32| {
            rows.iter()
                .map(|&(_, row)| contrast(color, row).min(contrast(drawn_nearer(color, row), row)))
                .fold(f64::INFINITY, f64::min)
        };
        assert!(
            least(palette.text) < SCROLL_THUMB,
            "{name}: the text misses on a row"
        );
        assert_ne!(thumb, palette.text, "{name}: the thumb is not the text");
        assert!(
            least(thumb) >= SCROLL_THUMB,
            "{name}: #{thumb:06x} holds 2:1 on every row"
        );
        let (base, extreme) = (
            palette.scrollbar_thumb(),
            if palette.is_light() {
                0x000000
            } else {
                0xffffff
            },
        );
        let nth = |n: u32| {
            [16, 8, 0].into_iter().fold(0, |color, shift| {
                let from = (base >> shift) & 0xff;
                let to = (extreme >> shift) & 0xff;
                color | (((from * (256 - n) + to * n) / 256) << shift)
            })
        };
        match (1..=256).find(|&n| nth(n) == thumb) {
            Some(n) if least(nth(n - 1)) < SCROLL_THUMB => {}
            _ => panic!("{name}: #{thumb:06x} is not the least step toward #{extreme:06x}"),
        }
    }
}
