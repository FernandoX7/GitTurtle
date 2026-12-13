use super::super::*;
use super::helpers::*;
use core::prelude::v1::test;

/// A press of Pull requests while a cancelled read still drains opens the panel at once,
/// its own local read waiting behind the drain, and the button is neither dimmed nor
/// announced unavailable. The press once did nothing, with nothing said, until the drain
/// had ended.
#[gpui::test]
async fn pull_requests_opens_at_once_over_a_cancelled_read_still_draining(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    use crate::workspace::refusals;
    let (_fixture, app, cx) = repository_window(cx);
    let panel = closed_panel(&app, cx);
    draw(cx);
    for kind in [
        RequestKind::Load,
        RequestKind::Compare,
        RequestKind::Templates,
    ] {
        app.update(cx, |app, _| app.operation_busy = Some(kind.label()));
        draw(cx);
        let refusal = refusals::get("pull-requests").expect("the button is built");
        assert!(
            !refusal.announced && !refusal.dimmed,
            "{kind:?}: {refusal:?}"
        );
    }
    // The cancelled read, draining: it holds the executor and the busy spell.
    let held = app.update(cx, |app, _| app.operations.hold());
    app.update(cx, |app, _| {
        app.operation_busy = Some(RequestKind::Load.label())
    });
    draw(cx);
    crate::copy_feedback::tests::click(cx, "pull-requests");
    draw(cx);
    assert!(
        cx.update(|window, cx| window.has_active_dialog(cx)),
        "the panel opens at once"
    );
    panel.read_with(cx, |panel, _| {
        assert!(
            panel.local_loading && !panel.local_loaded,
            "its local read waits behind the drain"
        );
    });

    app.update(cx, |app, _| app.operation_busy = None);
    drop(held);
    settle_panel(&app, cx).await;
    assert!(
        panel.read_with(cx, |panel, _| panel.local_loaded),
        "and runs once the drain has ended"
    );
}

/// A press of Pull requests the panel cannot answer, while a Git write, an outbound action
/// or an account change runs, leaves things as they are and says why in the status line
/// and its live region, again for each press; and the panel never opens later by itself
/// once the work has ended and the person has moved on.
#[gpui::test]
async fn a_press_of_pull_requests_a_write_refuses_says_why_and_never_opens_later(
    cx: &mut TestAppContext,
) {
    use crate::native_accessibility::written;
    use crate::tags::tests::draw;
    use crate::workspace::{BUSY_REASON, refusals};
    let (_fixture, app, cx) = repository_window(cx);
    let opener = app.read_with(cx, |app, _| app.pull_requests_focus.clone());
    cx.update(|window, cx| window.focus(&opener, cx));
    draw(cx);
    let press = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| app.update(cx, |app, cx| app.open_github_from_header(window, cx)));
        draw(cx);
    };
    let line = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| app.update(cx, |app, cx| app.status_line_drawn(window, cx)))
    };
    let heard = || written::announced_from("github-open-refused");
    for (label, reason) in [
        ("Committing…", BUSY_REASON),
        (RequestKind::Send.label(), RequestKind::Send.reason()),
        (RequestKind::Connect.label(), RequestKind::Connect.reason()),
        (
            RequestKind::Disconnect.label(),
            RequestKind::Disconnect.reason(),
        ),
    ] {
        app.update(cx, |app, _| app.operation_busy = Some(label));
        draw(cx);
        assert!(
            refusals::get("pull-requests")
                .expect("the button")
                .announced,
            "{label}: announced unavailable"
        );
        press(cx);
        assert!(
            !cx.update(|window, cx| window.has_active_dialog(cx)),
            "{label}: stays refused"
        );
        let sentence = open_refused_sentence(reason);
        assert_eq!(line(cx), sentence, "{label}: the status line says why");
        let said = heard();
        assert_eq!(said.len(), 1, "{label}: {said:?}");
        assert_eq!(said[0].1.live, gpui::accesskit::Live::Polite, "{label}");
        assert_eq!(
            written::get(&said[0].0).and_then(|node| node.node.label().map(str::to_owned)),
            Some(sentence.to_string()),
            "{label}: spoken in full"
        );
        assert!(
            cx.update(|window, _| opener.is_focused(window)),
            "{label}: focus stays on the button"
        );
        let first = said[0].0.clone();
        press(cx);
        let again = heard();
        assert_eq!(again.len(), 1, "{label}: {again:?}");
        assert_ne!(again[0].0, first, "{label}: a fresh node for each press");
    }

    app.update(cx, |app, _| app.operation_busy = None);
    cx.executor()
        .advance_clock(crate::copy_feedback::RESTORE_AFTER + std::time::Duration::from_millis(50));
    draw(cx);
    assert!(
        !cx.update(|window, cx| window.has_active_dialog(cx)),
        "nothing opens once the work has ended"
    );
    assert!(heard().is_empty(), "the note goes as it lapses");
}

/// A press of Pull requests a write refuses is answered for the whole busy spell, by a
/// click and by Enter, once the button looks refused as before it; the button stays a Tab
/// stop and its tooltip gives the reason in both phases. Drawn `.disabled`, the kit's
/// Button dropped both presses 200 ms into a Fetch, so a keyboard or Orca user got nothing
/// for the rest of it, and Tab stepped over it.
#[gpui::test]
async fn a_refused_press_of_pull_requests_is_answered_for_the_whole_busy_spell(
    cx: &mut TestAppContext,
) {
    use crate::native_accessibility::written;
    use crate::tags::tests::draw;
    use crate::workspace::{BUSY_LOOK_DELAY, BUSY_REASON, refusals};
    let (_fixture, app, cx) = repository_window(cx);
    draw(cx);
    let opener = app.read_with(cx, |app, _| app.pull_requests_focus.clone());
    let heard = || written::announced_from("github-open-refused");
    // Says the press was answered: the panel stays shut, the line gives the reason and a
    // fresh live region, the only one, speaks it.
    let answered = |cx: &mut VisualTestContext, phase: &str, last: Option<String>| {
        draw(cx);
        assert!(
            !cx.update(|window, cx| window.has_active_dialog(cx)),
            "{phase}: stays refused"
        );
        assert_eq!(
            cx.update(|window, cx| app.update(cx, |app, cx| app.status_line_drawn(window, cx))),
            open_refused_sentence(BUSY_REASON),
            "{phase}: the status line says why"
        );
        let said = heard();
        assert_eq!(said.len(), 1, "{phase}: {said:?}");
        assert_eq!(said[0].1.live, gpui::accesskit::Live::Polite, "{phase}");
        assert_ne!(Some(&said[0].0), last.as_ref(), "{phase}: a fresh node");
        said[0].0.clone()
    };
    const TOOLTIP: &str =
        "pull-requests/tooltip/Pull requests: wait for the current Git operation to finish";
    let tooltip_shows = |cx: &mut VisualTestContext| {
        let button = cx.debug_bounds("pull-requests").expect("the button");
        cx.simulate_mouse_move(button.center(), None, Modifiers::default());
        cx.executor().advance_clock(Duration::from_millis(500));
        draw(cx);
        let shown = cx.debug_bounds(TOOLTIP).is_some();
        cx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::default());
        draw(cx);
        shown
    };

    app.update(cx, |app, _| app.operation_busy = Some("Fetching…"));
    draw(cx);
    assert_eq!(
        refusals::get("pull-requests"),
        Some(refusals::Refusal {
            announced: true,
            dimmed: false
        }),
        "refused at once, the look waiting"
    );
    assert!(tooltip_shows(cx), "the reason before the busy look");
    crate::copy_feedback::tests::click(cx, "pull-requests");
    let first = answered(cx, "a click before the busy look", None);

    cx.executor().advance_clock(BUSY_LOOK_DELAY);
    cx.run_until_parked();
    draw(cx);
    assert!(
        app.read_with(cx, |app, _| app.operation_shown().is_some()),
        "past the delay the spell looks busy"
    );
    assert_eq!(
        refusals::get("pull-requests"),
        Some(refusals::Refusal {
            announced: true,
            dimmed: true
        }),
        "announced and dimmed"
    );
    assert!(tooltip_shows(cx), "the reason once it looks busy");
    crate::copy_feedback::tests::click(cx, "pull-requests");
    let clicked = answered(cx, "a click once it looks busy", Some(first));

    // A Tab stop still: met going forward from the stop before it.
    cx.update(|window, cx| window.focus(&opener, cx));
    draw(cx);
    cx.simulate_keystrokes("shift-tab");
    draw(cx);
    assert!(
        !cx.update(|window, _| opener.is_focused(window)),
        "Shift+Tab leaves it"
    );
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert!(
        cx.update(|window, _| opener.is_focused(window)),
        "Tab meets it while it looks busy"
    );
    let keystroke = gpui::Keystroke::parse("enter").unwrap();
    cx.simulate_event(gpui::KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(gpui::KeyUpEvent { keystroke });
    answered(cx, "Enter once it looks busy", Some(clicked));
    assert!(
        cx.update(|window, _| opener.is_focused(window)),
        "focus stays on the button"
    );
}

/// A refused press answers on the button too: its tooltip, resting there as the press lands,
/// stays through the press and reads the reason with its subject; the status line keeps it
/// for speech and history only while the panel is still refused, never after the write has
/// ended. It once hid with the press, and the reason stood 900 px away at the window's foot.
#[gpui::test]
async fn a_refused_press_of_pull_requests_answers_on_the_button(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    use crate::workspace::BUSY_REASON;
    let (_fixture, app, cx) = repository_window(cx);
    draw(cx);
    const TOOLTIP: &str =
        "pull-requests/tooltip/Pull requests: wait for the current Git operation to finish";
    let line = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| app.update(cx, |app, cx| app.status_line_drawn(window, cx)))
    };
    app.update(cx, |app, _| app.operation_busy = Some("Fetching…"));
    draw(cx);

    let button = cx.debug_bounds("pull-requests").expect("the button");
    cx.simulate_mouse_move(button.center(), None, Modifiers::default());
    cx.executor().advance_clock(Duration::from_millis(500));
    draw(cx);
    assert!(cx.debug_bounds(TOOLTIP).is_some(), "the reason on hover");

    cx.simulate_click(button.center(), Modifiers::default());
    draw(cx);
    assert!(
        cx.debug_bounds(TOOLTIP).is_some(),
        "still shown after the press"
    );
    assert_eq!(
        line(cx),
        open_refused_sentence(BUSY_REASON),
        "the status line says it too, while the write runs"
    );

    // The write ends with the note still fresh: nothing goes on saying to wait for it.
    app.update(cx, |app, _| app.operation_busy = None);
    draw(cx);
    let idle = line(cx);
    assert_ne!(
        idle,
        open_refused_sentence(BUSY_REASON),
        "a stale refusal never outlasts the write"
    );
}

fn key_down(cx: &mut VisualTestContext, key: &str, is_held: bool) {
    cx.simulate_event(gpui::KeyDownEvent {
        keystroke: gpui::Keystroke::parse_with_os(key, crate::shortcuts::host_os()).unwrap(),
        is_held,
        prefer_character_input: false,
    });
}

fn key_up(cx: &mut VisualTestContext, key: &str) {
    cx.simulate_event(gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse_with_os(key, crate::shortcuts::host_os()).unwrap(),
    });
}

/// The live regions that have said why a press of Pull requests could not open the panel.
fn refusals_heard() -> Vec<String> {
    crate::native_accessibility::written::announced_from("github-open-refused")
        .into_iter()
        .map(|(id, _)| id)
        .collect()
}

const REFUSED_SENTENCE: &str = "Pull requests: wait for the current Git operation to finish";

/// The text of Pull requests' tooltip as it says why the panel cannot open, the pointer's
/// and a keyboard press's answer alike.
const REFUSED_TOOLTIP: &str =
    "pull-requests/tooltip/Pull requests: wait for the current Git operation to finish";

/// The window with Pull requests reached by Tab and a write running, the window active, so
/// focus changes are reported and a blur heard.
fn refused_by_tab(
    cx: &mut TestAppContext,
) -> (
    tempfile::TempDir,
    Entity<GitTurtle>,
    FocusHandle,
    &mut VisualTestContext,
) {
    use crate::tags::tests::draw;
    let (fixture, app, cx) = repository_window(cx);
    cx.update(|window, _| window.activate_window());
    draw(cx);
    let opener = app.read_with(cx, |app, _| app.pull_requests_focus.clone());
    cx.update(|window, cx| window.focus(&opener, cx));
    draw(cx);
    cx.simulate_keystrokes("shift-tab");
    draw(cx);
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert!(
        cx.update(|window, _| opener.is_focused(window)),
        "Tab reaches Pull requests"
    );
    app.update(cx, |app, cx| {
        app.operation_busy = Some("Fetching…");
        cx.notify();
    });
    draw(cx);
    (fixture, app, opener, cx)
}

/// Whether the answer a keyboard press of Pull requests stands at the button is drawn.
fn answer_drawn(cx: &mut VisualTestContext) -> bool {
    cx.debug_bounds("pull-requests-answer").is_some()
}

/// The kit's tooltip popups the last frame drew, in the window's logical pixels: the fill
/// each tooltip draws, in the kit's popover fill with the theme's rounded corners, its 1 px
/// border drawn inside it, so its bounds are the popup's drawn edge, wherever it stands and
/// on as many lines as it takes. The window's raised surfaces share the fill but are square.
fn kit_tooltip_popups(cx: &mut VisualTestContext) -> Vec<Bounds<Pixels>> {
    let popover = cx.read(|cx| {
        gpui_kit::Background::from(gpui_kit::component::Theme::global(cx).tokens.popover)
    });
    cx.update(|window, _| {
        let scale = window.scale_factor();
        let logical = |value: gpui::ScaledPixels| px(value.as_f32() / scale);
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| {
                quad.background == popover && logical(quad.corner_radii.top_left) > px(0.)
            })
            .map(|quad| {
                Bounds::from_corners(
                    point(logical(quad.bounds.left()), logical(quad.bounds.top())),
                    point(logical(quad.bounds.right()), logical(quad.bounds.bottom())),
                )
            })
            .collect()
    })
}

/// The popups that say why Pull requests is refused, the pointer's tooltip and a keyboard
/// press's answer alike, at their drawn edges: each a kit tooltip popup
/// ([`kit_tooltip_popups`]) the popup's padding and its 1 px border larger than the reason's
/// text on every side, so a popup above the button or below it, wrapped at 18 pt, is
/// counted, and two that say it are both counted wherever each stands. Kept only where
/// wholly above the button and under 60 px tall, a popup below the button or wrapped went
/// uncounted.
fn tooltip_popups(cx: &mut VisualTestContext) -> Vec<Bounds<Pixels>> {
    let Some(text) = cx.debug_bounds(REFUSED_TOOLTIP) else {
        return Vec::new();
    };
    // The kit's tooltip popup: `px_2` and `py_0p5` inside its 1 px border.
    let (across, down) = cx.update(|window, _| {
        let rem = window.rem_size();
        (rem * 0.5 + px(1.), rem * 0.125 + px(1.))
    });
    let near = |a: Pixels, b: Pixels| (a - b).abs() <= px(1.);
    kit_tooltip_popups(cx)
        .into_iter()
        .filter(|popup| {
            near(popup.size.width, text.size.width + across * 2.)
                && near(popup.size.height, text.size.height + down * 2.)
        })
        .collect()
}

/// Asserts that the answer a keyboard press stands at Pull requests is one popup, the one
/// the answer's own element holds inside the kit's margin around the popup, whole in the
/// window 4 px clear of its edges, just above or just below the button, its drawn edge,
/// not its text, clear of the button's focus ring by the ring's room, and centred on the
/// button unless a side of the window holds it in. Returns the popup.
fn assert_answer_beside_button(cx: &mut VisualTestContext, at: &str) -> Bounds<Pixels> {
    let (room, window, margin) = cx.update(|window, cx| {
        (
            appearance::button_ring_room(cx),
            window.viewport_size(),
            // The popup's own margin inside the element the kit's positioner places.
            window.rem_size() * 0.75,
        )
    });
    let button = cx.debug_bounds("pull-requests").expect("the button");
    let popups = tooltip_popups(cx);
    assert_eq!(popups.len(), 1, "{at}: one popup says why: {popups:?}");
    let popup = popups[0];
    let held = cx
        .debug_bounds("pull-requests-answer")
        .unwrap_or_else(|| panic!("{at}: the answer is drawn"));
    let inside = Bounds::from_corners(
        held.origin + point(margin, margin),
        held.bottom_right() - point(margin, margin),
    );
    assert!(
        (inside.origin.x - popup.origin.x).abs() <= px(0.5)
            && (inside.origin.y - popup.origin.y).abs() <= px(0.5)
            && (inside.size.width - popup.size.width).abs() <= px(0.5)
            && (inside.size.height - popup.size.height).abs() <= px(0.5),
        "{at}: the popup {popup:?} is the answer's, inside its element {held:?}"
    );
    let above =
        popup.bottom() + room <= button.top() - room && popup.bottom() >= button.top() - px(32.);
    let below =
        popup.top() - room >= button.bottom() + room && popup.top() <= button.bottom() + px(32.);
    assert!(
        above || below,
        "{at}: the answer {popup:?} stands just above or just below the button {button:?}, \
         its drawn edge clear of the ring by the ring's {room:?}"
    );
    assert!(
        popup.left() >= px(4.)
            && popup.top() >= px(4.)
            && popup.right() <= window.width - px(4.)
            && popup.bottom() <= window.height - px(4.),
        "{at}: the answer {popup:?} lies whole in the {window:?} window"
    );
    let centred = (popup.center().x - button.center().x).abs() <= px(0.5);
    let side = px(4.) + margin + px(0.5);
    let held_in = popup.left() <= side || popup.right() >= window.width - side;
    assert!(
        centred || held_in,
        "{at}: the answer {popup:?} is centred on the button {button:?}"
    );
    popup
}

/// Return and Space on the focused Pull requests answer a refused press at the button, as a
/// click is answered under the pointer: reached by Tab, a write running, each pressed and
/// released before the spell looks busy and once it does, the reason stands in the button's
/// tooltip above it, clear of its ring, as the key goes down and through its release, focus
/// staying on the button; a fresh live region speaks it once for each press, and the key-up
/// says nothing more. The status line's note lapses after its 1.5 s and the answer stays,
/// focus still on the button, until Escape takes it away; that Escape does nothing else,
/// and the next goes on to the window's, which takes focus back to History. Return once
/// answered only in the status line at the window's foot, 900 px away, and then at the
/// button only for the status line's 1.5 s, too briefly to read.
#[gpui::test]
async fn a_refused_keyboard_press_of_pull_requests_answers_on_the_button(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    use crate::workspace::BUSY_LOOK_DELAY;
    let (_fixture, app, opener, cx) = refused_by_tab(cx);
    // Escape as the app binds it across the window, ahead of any key-down listener.
    cx.update(|_, cx| {
        cx.bind_keys([gpui::KeyBinding::new(
            "escape",
            crate::ClearSearch,
            Some("GitTurtle"),
        )])
    });
    let focused = |cx: &mut VisualTestContext| cx.update(|window, _| opener.is_focused(window));
    let mut last: Option<String> = None;
    for phase in ["before the busy look", "once it looks busy"] {
        if phase == "once it looks busy" {
            cx.executor().advance_clock(BUSY_LOOK_DELAY);
            cx.run_until_parked();
            draw(cx);
            assert!(
                app.read_with(cx, |app, _| app.operation_shown().is_some()),
                "past the delay the spell looks busy"
            );
        }
        for key in ["enter", "space"] {
            let at = format!("{key} {phase}");
            assert!(
                !answer_drawn(cx) && cx.debug_bounds(REFUSED_TOOLTIP).is_none(),
                "{at}: nothing stands at the button before the press"
            );
            key_down(cx, key, false);
            draw(cx);
            let button = cx.debug_bounds("pull-requests").expect("the button");
            assert!(answer_drawn(cx), "{at}: the reason stands at the button");
            let answer = assert_answer_beside_button(cx, &at);
            assert!(
                answer.bottom() <= button.top()
                    && (answer.center().x - button.center().x).abs() <= px(0.5),
                "{at}: the reason {answer:?} stands above the button {button:?}, centred on it"
            );
            let said = refusals_heard();
            assert_eq!(said.len(), 1, "{at}: {said:?}");
            assert_ne!(Some(&said[0]), last.as_ref(), "{at}: a fresh node");
            key_up(cx, key);
            draw(cx);
            assert!(
                !cx.update(|window, cx| window.has_active_dialog(cx)),
                "{at}: stays refused"
            );
            assert_eq!(refusals_heard(), said, "{at}: the key-up says nothing more");
            assert!(
                answer_drawn(cx),
                "{at}: the reason stays through the release"
            );
            assert!(focused(cx), "{at}: focus stays on the button");
            last = Some(said[0].clone());

            cx.executor()
                .advance_clock(crate::copy_feedback::RESTORE_AFTER + Duration::from_millis(50));
            draw(cx);
            assert!(
                refusals_heard().is_empty()
                    && app.read_with(cx, |app, _| app.github_refusal_line().is_none()),
                "{at}: the status line's note lapses"
            );
            assert!(
                answer_drawn(cx),
                "{at}: the reason stays at the button past the status line's note"
            );
            assert!(focused(cx), "{at}: focus stays on the button");

            cx.simulate_keystrokes("escape");
            draw(cx);
            assert!(!answer_drawn(cx), "{at}: Escape takes the reason away");
            assert!(focused(cx), "{at}: and does nothing else");
            cx.simulate_keystrokes("escape");
            draw(cx);
            assert!(
                !focused(cx),
                "{at}: the next Escape is the window's, which takes focus to History"
            );
            cx.update(|window, cx| window.focus(&opener, cx));
            draw(cx);
        }
    }
    app.update(cx, |app, _| app.operation_busy = None);
}

/// The answer a keyboard press stands at Pull requests keeps its drawn edge clear of the
/// button's focus ring at both ends of the sizes the app is checked at: at 13 pt in a
/// 1,480 × 973 window and at 18 pt in a 461 × 490 one, where the header wraps, Return on
/// the focused button draws one popup, just above or just below the button, whole in the
/// window, its edge, not its text, the ring's room clear of the ring
/// ([`assert_answer_beside_button`]). Measured at the text, which stands the popup's
/// padding and border inside that edge, a popup over the ring went unseen.
#[gpui::test]
async fn a_keyboard_answer_at_pull_requests_stands_clear_of_its_ring(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let (_fixture, app, opener, cx) = refused_by_tab(cx);
    cx.update(|_, cx| {
        appearance::ThemeChoice::Midnight.apply(None, cx);
        cx.set_reduce_motion(true);
        // Escape as the app binds it across the window, ahead of any key-down listener.
        cx.bind_keys([gpui::KeyBinding::new(
            "escape",
            crate::ClearSearch,
            Some("GitTurtle"),
        )]);
    });
    for (interface, width, height) in [(13, 1480., 973.), (18, 461., 490.)] {
        let at = format!("{interface} pt, {width} × {height}");
        crate::focus_ring::sweep::interface_size(cx, interface);
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        cx.update(|window, cx| window.focus(&opener, cx));
        draw(cx);
        key_down(cx, "enter", false);
        key_up(cx, "enter");
        draw(cx);
        assert_answer_beside_button(cx, &at);
        cx.simulate_keystrokes("escape");
        draw(cx);
        assert!(!answer_drawn(cx), "{at}: Escape ends the answer");
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    app.update(cx, |app, _| app.operation_busy = None);
}

/// `app`'s tab strip holding `count` repository tabs, its own repository's first and folders
/// beside it after, as a restored session holds them.
fn hold_tabs(
    app: &Entity<GitTurtle>,
    root: &std::path::Path,
    count: usize,
    cx: &mut VisualTestContext,
) {
    use crate::repository_tabs::{SavedPath, SavedTab, Session, State};
    app.update(cx, |app, cx| {
        let tabs = (0..count)
            .map(|index| SavedTab {
                path: SavedPath::Text(if index == 0 {
                    root.display().to_string()
                } else {
                    root.join(format!("held-{index}")).display().to_string()
                }),
                bookmark: Default::default(),
                unresolved: false,
                git_directories: None,
            })
            .collect();
        app.repository_tabs = State::from_session(Session {
            version: 1,
            tabs,
            active: 0,
            library: Vec::new(),
            groups: Vec::new(),
        });
        cx.notify();
    });
}

/// The header's and the tab strip's controls besides Pull requests that the last frame
/// drew, by name, each where the tab list's clip leaves it shown.
fn header_controls(cx: &mut VisualTestContext) -> Vec<(String, Bounds<Pixels>)> {
    let list = cx.debug_bounds("repository-tabs");
    let mut names = [
        "page-back",
        "repository-heading",
        "history-tab",
        "changes-tab",
        "cancel-git-operation",
        "projects",
        "profile-button",
        "settings",
        "main-menu",
        "new-repository-tab",
        "repository-workspaces",
    ]
    .map(String::from)
    .to_vec();
    for index in 0..8 {
        names.push(format!("repository-tab-{index}"));
        names.push(format!("repository-tab-close-{index}"));
    }
    names
        .into_iter()
        .filter_map(|name| {
            let bounds = cx.debug_bounds(name.clone().leak())?;
            let bounds = match list.filter(|_| name.starts_with("repository-tab-")) {
                Some(list) => bounds.intersect(&list),
                None => bounds,
            };
            (bounds.size.width > px(0.) && bounds.size.height > px(0.)).then_some((name, bounds))
        })
        .collect()
}

/// The controls in `controls` that `popup` covers by more than a pixel's rounding.
fn covered_by(
    popup: Bounds<Pixels>,
    controls: &[(String, Bounds<Pixels>)],
) -> Vec<(String, Bounds<Pixels>)> {
    controls
        .iter()
        .filter(|(_, control)| {
            let overlap = popup.intersect(control);
            overlap.size.width > px(0.5) && overlap.size.height > px(0.5)
        })
        .cloned()
        .collect()
}

/// The reason a refused press of Pull requests stands at the button covers none of the
/// header's and the tab strip's other controls, above the button where that side covers
/// none: at 13 pt in a 1,480 × 973 window, at 13 pt in a 461 × 490 one and at 18 pt in a
/// 461 × 490 one, where the header wraps, each with one repository tab and with four, Return
/// on the focused button draws the answer, its drawn edge clear of the return action, the
/// repository identity, History, Changes, the write's Cancel, Projects, the profile,
/// Settings, every tab and its close button, Menu, Open repository tab and Workspaces,
/// above the button with one tab at 13 pt in the 1,480 × 973 window and below it in every
/// other case, where above covers a tab or Changes; the pointer resting on the button once
/// Escape has taken the answer away draws its tooltip at exactly the same place, since the
/// kit's positioner places both. Placed above the button wherever it fitted, it covered the
/// tab strip's tabs for the whole write; drawn at a corner the answer computed, it stood
/// half a pixel from the pointer's tooltip.
#[gpui::test]
async fn a_refused_pull_requests_answer_covers_no_other_header_control(cx: &mut TestAppContext) {
    use crate::tags::tests::{TOOLTIP_DELAY, draw};
    let (fixture, app, opener, cx) = refused_by_tab(cx);
    cx.update(|_, cx| {
        appearance::ThemeChoice::Midnight.apply(None, cx);
        cx.set_reduce_motion(true);
        cx.bind_keys([gpui::KeyBinding::new(
            "escape",
            crate::ClearSearch,
            Some("GitTurtle"),
        )]);
    });
    use gpui_kit::base::Placement;
    let away = point(px(1.), px(1.));
    for (interface, width, height) in [(13, 1480., 973.), (13, 461., 490.), (18, 461., 490.)] {
        for tabs in [1, 4] {
            let at = format!("{interface} pt, {width} × {height}, {tabs} tabs");
            let side = if (interface, tabs) == (13, 1) && width == 1480. {
                Placement::Top
            } else {
                Placement::Bottom
            };
            hold_tabs(&app, fixture.path(), tabs, cx);
            crate::focus_ring::sweep::interface_size(cx, interface);
            cx.simulate_resize(size(px(width), px(height)));
            cx.simulate_mouse_move(away, None, Modifiers::default());
            draw(cx);
            cx.update(|window, cx| window.focus(&opener, cx));
            draw(cx);
            key_down(cx, "enter", false);
            key_up(cx, "enter");
            draw(cx);
            let answer = assert_answer_beside_button(cx, &at);
            let covered = covered_by(answer, &header_controls(cx));
            assert!(
                covered.is_empty(),
                "{at}: the answer {answer:?} covers {covered:?}"
            );
            let button = cx.debug_bounds("pull-requests").expect("the button");
            assert!(
                match side {
                    Placement::Top => answer.bottom() <= button.top(),
                    _ => answer.top() >= button.bottom(),
                },
                "{at}: the answer {answer:?} stands on the {side:?} side of the button \
                 {button:?}"
            );
            assert_eq!(
                app.read_with(cx, |app, _| app.github_refusal.side.get()),
                Some(side),
                "{at}: the side the pointer's tooltip takes"
            );

            // The pointer's tooltip there once the answer has gone.
            cx.simulate_keystrokes("escape");
            draw(cx);
            assert!(!answer_drawn(cx), "{at}: Escape ends the answer");
            let button = cx.debug_bounds("pull-requests").expect("the button");
            cx.simulate_mouse_move(button.center(), None, Modifiers::default());
            draw(cx);
            cx.executor().advance_clock(TOOLTIP_DELAY);
            cx.run_until_parked();
            draw(cx);
            cx.executor().advance_clock(Duration::from_millis(160));
            cx.run_until_parked();
            draw(cx);
            let pointer = tooltip_popups(cx);
            assert_eq!(pointer.len(), 1, "{at}: the pointer's tooltip says why");
            assert_eq!(
                pointer[0].origin, answer.origin,
                "{at}: the pointer's tooltip {:?} stands exactly where the answer stood \
                 {answer:?}",
                pointer[0]
            );
            cx.simulate_mouse_move(away, None, Modifiers::default());
            cx.executor().advance_clock(TOOLTIP_DELAY * 2);
            cx.run_until_parked();
            draw(cx);
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    app.update(cx, |app, _| app.operation_busy = None);
}

/// The pointer's tooltip at Pull requests takes the side the reason's popup takes in the
/// frame that chooses it, also where its hover began before the panel was refused: at 13 pt
/// in a 1,480 × 973 window holding four repository tabs, the pointer resting on the button
/// past the kit's 500 ms show delay, its idle tooltip above it, a write that starts then
/// draws, in its first frame, the reason's popup on the side chosen below, where above
/// covers the tab strip's tabs, and the pointer's tooltip there, saying why, wholly below
/// the button; the next frames keep it there. The kit placed the tooltip from the frame its
/// hover began in, so it stayed above, over the tabs, for the whole write, and a hover that
/// began during the write took the side a frame late.
#[gpui::test]
async fn a_pointer_tooltip_shown_before_the_refusal_takes_the_answers_side_at_once(
    cx: &mut TestAppContext,
) {
    use crate::tags::tests::{TOOLTIP_DELAY, draw};
    use gpui_kit::base::Placement;
    const IDLE: &str = "pull-requests/tooltip/Discover pull requests and review captured changes";
    let (fixture, app, cx) = repository_window(cx);
    cx.update(|window, cx| {
        window.activate_window();
        appearance::ThemeChoice::Midnight.apply(None, cx);
        cx.set_reduce_motion(true);
    });
    hold_tabs(&app, fixture.path(), 4, cx);
    crate::focus_ring::sweep::interface_size(cx, 13);
    cx.simulate_resize(size(px(1480.), px(973.)));
    draw(cx);
    let button = cx.debug_bounds("pull-requests").expect("the button");
    cx.simulate_mouse_move(button.center(), None, Modifiers::default());
    draw(cx);
    cx.executor()
        .advance_clock(TOOLTIP_DELAY + Duration::from_millis(150));
    cx.run_until_parked();
    draw(cx);
    let idle = cx.debug_bounds(IDLE).expect("the idle tooltip shows");
    assert!(
        idle.bottom() <= button.top(),
        "the idle tooltip {idle:?} stands above the button {button:?}"
    );

    app.update(cx, |app, cx| {
        app.operation_busy = Some("Fetching…");
        cx.notify();
    });
    for frame in 0..3 {
        one_frame(cx);
        let side = app.read_with(cx, |app, _| app.github_refusal.side.get());
        assert_eq!(
            side,
            Some(Placement::Bottom),
            "frame {frame}: the reason's popup takes the side below, clear of the tabs"
        );
        let pointer = tooltip_popups(cx);
        let button = cx.debug_bounds("pull-requests").expect("the button");
        assert_eq!(
            pointer.len(),
            1,
            "frame {frame}: the pointer's tooltip says why"
        );
        assert!(
            pointer[0].top() >= button.bottom(),
            "frame {frame}: the pointer's tooltip {:?} stands below the button {button:?}",
            pointer[0]
        );
        let covered = covered_by(pointer[0], &header_controls(cx));
        assert!(
            covered.is_empty(),
            "frame {frame}: the pointer's tooltip {:?} covers {covered:?}",
            pointer[0]
        );
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    app.update(cx, |app, _| app.operation_busy = None);
}

/// Where both sides of Pull requests would cover another control, the reason's popup takes
/// the side covering less of them, by area: a 200 × 40 popup, its drawn edge 12 px inside
/// at the 16 px rem, beside a 100 × 28 button with a 40 × 10 control under the drawn edge
/// above it and an 80 × 10 one under the drawn edge below it takes the top, and with the
/// two swapped the bottom. Always below, or below on a tie, fails one of these or the
/// cases where nothing is covered above.
#[gpui::test]
async fn the_pull_requests_answer_takes_the_side_covering_less(cx: &mut TestAppContext) {
    use gpui_kit::base::Placement;
    let cx = cx.add_empty_window();
    cx.update(|window, _| {
        window.set_rem_size(px(16.));
        let button = Bounds::new(point(px(400.), px(200.)), size(px(100.), px(28.)));
        let popup = size(px(200.), px(40.));
        // Centred on the button, in the drawn edge's rows above (172-188) or below (240-256).
        let control = |top: f32, width: f32| {
            Bounds::new(
                point(px(450. - width / 2.), px(top)),
                size(px(width), px(10.)),
            )
        };
        assert_eq!(
            pull_requests_answer_side(
                button,
                &[control(175., 40.), control(243., 80.)],
                popup,
                window
            ),
            Placement::Top,
            "less covered above"
        );
        assert_eq!(
            pull_requests_answer_side(
                button,
                &[control(175., 80.), control(243., 40.)],
                popup,
                window
            ),
            Placement::Bottom,
            "less covered below"
        );
    });
}

/// The answer a keyboard press stands at Pull requests hands the kit's tooltip overlay back
/// as it ends: the pointer meeting the button as Return goes down, before the frame that
/// answers the press, and leaving once the button offers no tooltip, then the write ending
/// past the kit's 500 ms show delay, no frame in the next 400 ms draws a popup, the reason
/// or the button's idle sentence. The button's request, left standing in the overlay as an
/// empty view, once drew its idle tooltip as the write ended, at a button the pointer had
/// left.
#[gpui::test]
async fn a_keyboard_answer_at_pull_requests_hands_the_tooltip_overlay_back(
    cx: &mut TestAppContext,
) {
    use crate::tags::tests::{TOOLTIP_DELAY, draw};
    let (_fixture, app, _opener, cx) = refused_by_tab(cx);
    cx.update(|_, cx| {
        appearance::ThemeChoice::Midnight.apply(None, cx);
        cx.set_reduce_motion(true);
    });
    cx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::default());
    draw(cx);
    let button = cx.debug_bounds("pull-requests").expect("the button");
    let at_button = |cx: &mut VisualTestContext| {
        [
            REFUSED_TOOLTIP,
            "pull-requests/tooltip/Discover pull requests and review captured changes",
            "pull-requests/tooltip/Pull requests · Discover pull requests and review captured \
             changes",
        ]
        .into_iter()
        .any(|tooltip| cx.debug_bounds(tooltip).is_some())
    };
    let tick = |cx: &mut VisualTestContext, by: Duration| {
        cx.executor().advance_clock(by);
        cx.run_until_parked();
        one_frame(cx);
    };

    // The pointer meets the button as the key goes down, before any frame answers it, and
    // leaves it once the button offers no tooltip.
    key_down(cx, "enter", false);
    cx.simulate_mouse_move(button.center(), None, Modifiers::default());
    key_up(cx, "enter");
    one_frame(cx);
    draw(cx);
    cx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::default());
    draw(cx);
    tick(cx, TOOLTIP_DELAY + Duration::from_millis(150));
    draw(cx);
    assert!(answer_drawn(cx), "the answer stands");
    let popups = kit_tooltip_popups(cx);
    assert_eq!(popups.len(), 1, "the answer's popup alone: {popups:?}");

    // The write ends, and the answer with it.
    app.update(cx, |app, cx| {
        app.operation_busy = None;
        cx.notify();
    });
    one_frame(cx);
    for step in 0..=8 {
        let at = format!("{} ms after the write", step * 50);
        assert!(!answer_drawn(cx), "{at}: the answer has gone");
        assert!(!at_button(cx), "{at}: no tooltip stands at Pull requests");
        let popups = kit_tooltip_popups(cx);
        assert!(popups.is_empty(), "{at}: no popup: {popups:?}");
        tick(cx, Duration::from_millis(50));
    }
}

/// Return going down on the focused Pull requests and the pointer meeting the button at `at`
/// in the answer's first frame, the one that still offers a pointer tooltip, before the next
/// is drawn, then Return coming up. The harness draws a window again and again once it has
/// handled an event, until nothing more asks for a frame, so a move simulated after the key
/// lands on the answer's second frame, as a person's move after the first 16 ms does.
fn meet_in_the_answers_first_frame(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.update(|window, cx| {
        window.dispatch_event(
            gpui::PlatformInput::KeyDown(gpui::KeyDownEvent {
                keystroke: gpui::Keystroke::parse("enter").unwrap(),
                is_held: false,
                prefer_character_input: false,
            }),
            cx,
        );
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
        window.dispatch_event(
            gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position: at,
                modifiers: Modifiers::default(),
                pressed_button: None,
            }),
            cx,
        );
    });
    key_up(cx, "enter");
}

/// The window at 13 pt and 461 × 490, where the header draws its full form wrapped onto two
/// rows, Pull requests and Settings sharing the second; its History and Changes are labelled
/// buttons, which offer no tooltip.
fn wrapped_full_header(cx: &mut VisualTestContext) {
    crate::focus_ring::sweep::interface_size(cx, 13);
    cx.simulate_resize(size(px(461.), px(490.)));
    crate::tags::tests::draw(cx);
    let settings = cx.debug_bounds("settings").expect("Settings");
    let button = cx.debug_bounds("pull-requests").expect("the button");
    assert!(
        settings.top() < button.bottom() && settings.bottom() > button.top(),
        "the wrapped full header's Settings {settings:?} shares Pull requests' row {button:?}"
    );
}

/// The window at 18 pt and 461 × 490, where the header draws its compact form: History and
/// Changes are glyph toggles beside Pull requests, each with its tooltip, its nearest
/// neighbours.
fn compact_form_header(cx: &mut VisualTestContext) {
    crate::focus_ring::sweep::interface_size(cx, 18);
    cx.simulate_resize(size(px(461.), px(490.)));
    crate::tags::tests::draw(cx);
    let toggles = ["history-tab", "changes-tab"].map(|toggle| cx.debug_bounds(toggle));
    let button = cx.debug_bounds("pull-requests").expect("the button");
    assert!(
        toggles.iter().all(|toggle| toggle.is_some_and(|toggle| {
            toggle.size.width == toggle.size.height
                && toggle.top() < button.bottom()
                && toggle.bottom() > button.top()
        })),
        "the compact form's glyph toggles {toggles:?} share Pull requests' row {button:?}"
    );
}

/// A form of the header ([`header_forms`]): its name, the function that lays it out, and the
/// neighbours of Pull requests a test hovers there.
type HeaderForm = (&'static str, fn(&mut VisualTestContext), [&'static str; 2]);

/// The header's two forms beside Pull requests at 461 × 490, each laid out by its function,
/// with the neighbours whose tooltips a test hovers there, a first and a second: the wrapped
/// full header's Settings, on the button's row, at 13 pt, the form a window takes at
/// typical sizes, and the compact form's Changes and History glyph toggles at 18 pt.
fn header_forms() -> [HeaderForm; 2] {
    [
        (
            "the wrapped full header",
            wrapped_full_header,
            ["settings", "settings"],
        ),
        (
            "the compact form",
            compact_form_header,
            ["changes-tab", "history-tab"],
        ),
    ]
}

/// Lays out the header in `form` with a write running again and Pull requests focused, the
/// pointer away from the header and past the kit's grace period, so a test of one form
/// starts as the first did.
fn rearm_in_form(
    app: &Entity<GitTurtle>,
    opener: &FocusHandle,
    form: fn(&mut VisualTestContext),
    cx: &mut VisualTestContext,
) {
    cx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::default());
    cx.executor()
        .advance_clock(crate::tags::tests::TOOLTIP_DELAY * 2);
    cx.run_until_parked();
    form(cx);
    cx.update(|window, cx| window.focus(opener, cx));
    app.update(cx, |app, cx| {
        app.operation_busy = Some("Fetching…");
        cx.notify();
    });
    crate::tags::tests::draw(cx);
}

/// The kit tooltip popups the last frame drew besides the ones that say why Pull requests
/// is refused ([`tooltip_popups`]).
fn neighbour_popups(cx: &mut VisualTestContext) -> Vec<Bounds<Pixels>> {
    let answers = tooltip_popups(cx);
    kit_tooltip_popups(cx)
        .into_iter()
        .filter(|popup| !answers.contains(popup))
        .collect()
}

/// Another control's tooltip keeps its own show delay beside a keyboard press's answer at
/// Pull requests and survives the answer's end, in both of the header's forms at 461 × 490
/// ([`header_forms`]): the pointer resting on the button, its tooltip saying why, as Return
/// goes down, resting there past the kit's 500 ms show delay while the answer stands, then
/// moving on to the neighbour, the wrapped full header's Settings at 13 pt or the compact
/// form's Changes glyph toggle at 18 pt, its tooltip shows beside the answer only once its
/// own delay has passed, and stays while the pointer rests there as the write ends and
/// takes the answer away. The button's leaving once hid whatever the kit's overlay held,
/// the neighbour's tooltip with it; an empty tooltip the button offered under the resting
/// pointer brought the neighbour's at once, sliding from Pull requests; and a button that
/// offered no tooltip from the answer's first frame kept the hover GPUI last told it of,
/// which the answer's end then ended, hiding the neighbour's tooltip.
#[gpui::test]
async fn a_neighbours_tooltip_survives_a_keyboard_answer_at_pull_requests(cx: &mut TestAppContext) {
    use crate::tags::tests::{TOOLTIP_DELAY, draw};
    let (_fixture, app, opener, cx) = refused_by_tab(cx);
    cx.update(|_, cx| {
        appearance::ThemeChoice::Midnight.apply(None, cx);
        cx.set_reduce_motion(true);
    });
    let tick = |cx: &mut VisualTestContext, by: Duration| {
        cx.executor().advance_clock(by);
        cx.run_until_parked();
        draw(cx);
    };
    for (form, lay_out, [neighbour, _]) in header_forms() {
        rearm_in_form(&app, &opener, lay_out, cx);
        let (button, neighbour) = (
            cx.debug_bounds("pull-requests").expect("the button"),
            cx.debug_bounds(neighbour).expect("the neighbour"),
        );

        // The pointer rests on the button, whose tooltip says why, and Return goes down.
        cx.simulate_mouse_move(button.center(), None, Modifiers::default());
        draw(cx);
        tick(cx, TOOLTIP_DELAY + Duration::from_millis(150));
        assert_eq!(
            tooltip_popups(cx).len(),
            1,
            "{form}: the pointer's tooltip says why"
        );
        key_down(cx, "enter", false);
        key_up(cx, "enter");
        draw(cx);
        assert!(answer_drawn(cx), "{form}: the reason stands at the button");

        // The pointer rests on the button past the show delay and the slide.
        cx.simulate_mouse_move(
            button.center() + point(px(2.), px(0.)),
            None,
            Modifiers::default(),
        );
        draw(cx);
        tick(cx, TOOLTIP_DELAY + Duration::from_millis(150));
        assert_eq!(
            tooltip_popups(cx).len(),
            1,
            "{form}: the answer alone says why"
        );
        let beside = neighbour_popups(cx);
        assert!(
            beside.is_empty(),
            "{form}: nothing stands beside the answer: {beside:?}"
        );

        // On to the neighbour.
        cx.simulate_mouse_move(neighbour.center(), None, Modifiers::default());
        draw(cx);
        tick(cx, TOOLTIP_DELAY - Duration::from_millis(50));
        assert!(answer_drawn(cx), "{form}: the answer stays");
        let beside = neighbour_popups(cx);
        assert!(
            beside.is_empty(),
            "{form}: the neighbour's tooltip waits its show delay: {beside:?}"
        );
        tick(cx, Duration::from_millis(100));
        assert_eq!(
            neighbour_popups(cx).len(),
            1,
            "{form}: then the neighbour's tooltip shows beside the answer"
        );

        // The write ends, and the answer with it.
        app.update(cx, |app, cx| {
            app.operation_busy = None;
            cx.notify();
        });
        draw(cx);
        assert!(!answer_drawn(cx), "{form}: the answer goes with the write");
        for step in 0..=6 {
            tick(cx, Duration::from_millis(100));
            assert_eq!(
                kit_tooltip_popups(cx).len(),
                1,
                "{form}, {} ms after the write: the neighbour's tooltip stays",
                step * 100 + 100
            );
        }
    }
}

/// An answer a keyboard press stands at Pull requests that ends within the kit's show delay
/// of the pointer meeting the button leaves no tooltip there, in both of the header's forms
/// at 461 × 490 ([`header_forms`]): Return on the focused button, the pointer meeting it in
/// the answer's first frame, the one that still offers a tooltip, and leaving it in the
/// next, which offers none, then the write ending 200 ms after the pointer met the button,
/// no frame in the next 600 ms draws a popup, the reason or the button's idle sentence, and
/// a hover on a neighbour then waits out the whole show delay; and in another write, the
/// pointer meeting the button in the answer's first frame and leaving it, the show coming
/// due while the answer stands draws nothing, and a hover on a neighbour still waits out
/// the whole delay. The neighbours are the wrapped full header's Settings at 13 pt, twice,
/// and the compact form's Changes and then History glyph toggles at 18 pt. The show the
/// pointer asked for was still waiting as the answer ended, and once its delay was up drew
/// the button's idle tooltip at a button the pointer had left; built as nothing and kept in
/// the kit's overlay, it let the next hover elsewhere take its tooltip at once.
#[gpui::test]
async fn an_answer_ending_within_the_show_delay_leaves_no_tooltip_at_pull_requests(
    cx: &mut TestAppContext,
) {
    use crate::tags::tests::{TOOLTIP_DELAY, draw};
    let (_fixture, app, opener, cx) = refused_by_tab(cx);
    cx.update(|_, cx| {
        appearance::ThemeChoice::Midnight.apply(None, cx);
        cx.set_reduce_motion(true);
    });
    let away = point(px(1.), px(1.));
    let tick = |cx: &mut VisualTestContext, by: Duration| {
        cx.executor().advance_clock(by);
        cx.run_until_parked();
        one_frame(cx);
    };
    for (form, lay_out, [first, second]) in header_forms() {
        rearm_in_form(&app, &opener, lay_out, cx);
        let (button, first, second) = (
            cx.debug_bounds("pull-requests").expect("the button"),
            cx.debug_bounds(first).expect("the first neighbour"),
            cx.debug_bounds(second).expect("the second neighbour"),
        );

        // The pointer meets the button in the answer's first frame and leaves it in the
        // next.
        meet_in_the_answers_first_frame(cx, button.center());
        assert!(answer_drawn(cx), "{form}: the answer stands");
        cx.simulate_mouse_move(away, None, Modifiers::default());
        one_frame(cx);
        tick(cx, Duration::from_millis(200));
        assert!(answer_drawn(cx), "{form}: the answer stands");

        // The write ends within the show delay of the pointer meeting the button.
        app.update(cx, |app, cx| {
            app.operation_busy = None;
            cx.notify();
        });
        one_frame(cx);
        for step in 0..=12 {
            let at = format!("{form}, {} ms after the write", step * 50);
            assert!(!answer_drawn(cx), "{at}: the answer has gone");
            assert_no_tooltip(cx, &[], &at);
            tick(cx, Duration::from_millis(50));
        }

        // A hover on the first neighbour waits out the show delay.
        cx.simulate_mouse_move(first.center(), None, Modifiers::default());
        draw(cx);
        tick(cx, TOOLTIP_DELAY - Duration::from_millis(50));
        let popups = kit_tooltip_popups(cx);
        assert!(
            popups.is_empty(),
            "{form}: the neighbour's tooltip waits its show delay: {popups:?}"
        );
        tick(cx, Duration::from_millis(100));
        draw(cx);
        assert_eq!(
            kit_tooltip_popups(cx).len(),
            1,
            "{form}: then the neighbour's tooltip shows"
        );

        // Another write, the pointer meeting the button in the answer's first frame and
        // leaving, and the show it asked for coming due while the answer stands: built as
        // nothing, it is hidden at once, so a hover on the second neighbour still waits out
        // the whole show delay.
        cx.simulate_mouse_move(away, None, Modifiers::default());
        tick(cx, TOOLTIP_DELAY * 2);
        app.update(cx, |app, cx| {
            app.operation_busy = Some("Fetching…");
            cx.notify();
        });
        draw(cx);
        meet_in_the_answers_first_frame(cx, button.center());
        assert!(answer_drawn(cx), "{form}: the second answer stands");
        cx.simulate_mouse_move(away, None, Modifiers::default());
        one_frame(cx);
        tick(cx, TOOLTIP_DELAY + Duration::from_millis(150));
        assert_eq!(
            tooltip_popups(cx).len(),
            1,
            "{form}: the answer alone says why"
        );
        cx.simulate_mouse_move(second.center(), None, Modifiers::default());
        draw(cx);
        tick(cx, TOOLTIP_DELAY - Duration::from_millis(50));
        let beside = neighbour_popups(cx);
        assert!(
            beside.is_empty(),
            "{form}: the second neighbour's tooltip waits its show delay: {beside:?}"
        );
        tick(cx, Duration::from_millis(100));
        assert_eq!(
            neighbour_popups(cx).len(),
            1,
            "{form}: then the second neighbour's tooltip shows"
        );
        app.update(cx, |app, cx| {
            app.operation_busy = None;
            cx.notify();
        });
        draw(cx);
    }
}

/// The empty tooltip the kit's overlay builds for Pull requests beside a keyboard press's
/// answer never counts as a tooltip shown, in both of the header's forms at 461 × 490
/// ([`header_forms`]): Return on the focused button, the pointer meeting it in the answer's
/// first frame and resting there past the kit's show delay, then moving on to a neighbour,
/// the wrapped full header's Settings at 13 pt or the compact form's History glyph toggle at
/// 18 pt, the neighbour's tooltip waits out its whole show delay and then shows. Counted as
/// shown, the empty view let the neighbour's tooltip appear at once, sliding from Pull
/// requests.
#[gpui::test]
async fn a_neighbour_waits_its_delay_after_a_pointer_rested_on_the_answer(cx: &mut TestAppContext) {
    use crate::tags::tests::{TOOLTIP_DELAY, draw};
    let (_fixture, app, opener, cx) = refused_by_tab(cx);
    cx.update(|_, cx| {
        appearance::ThemeChoice::Midnight.apply(None, cx);
        cx.set_reduce_motion(true);
    });
    let tick = |cx: &mut VisualTestContext, by: Duration| {
        cx.executor().advance_clock(by);
        cx.run_until_parked();
        draw(cx);
    };
    for (form, lay_out, [_, neighbour]) in header_forms() {
        rearm_in_form(&app, &opener, lay_out, cx);
        let (button, neighbour) = (
            cx.debug_bounds("pull-requests").expect("the button"),
            cx.debug_bounds(neighbour).expect("the neighbour"),
        );
        meet_in_the_answers_first_frame(cx, button.center());
        draw(cx);
        assert!(answer_drawn(cx), "{form}: the answer stands");
        tick(cx, TOOLTIP_DELAY + Duration::from_millis(150));
        assert_eq!(
            tooltip_popups(cx).len(),
            1,
            "{form}: the answer alone says why"
        );
        assert!(
            neighbour_popups(cx).is_empty(),
            "{form}: nothing stands beside the answer"
        );
        cx.simulate_mouse_move(neighbour.center(), None, Modifiers::default());
        draw(cx);
        tick(cx, TOOLTIP_DELAY - Duration::from_millis(50));
        let beside = neighbour_popups(cx);
        assert!(
            beside.is_empty(),
            "{form}: the neighbour's tooltip waits its show delay: {beside:?}"
        );
        tick(cx, Duration::from_millis(100));
        assert_eq!(
            neighbour_popups(cx).len(),
            1,
            "{form}: then the neighbour's tooltip shows"
        );
        app.update(cx, |app, cx| {
            app.operation_busy = None;
            cx.notify();
        });
        draw(cx);
    }
}

/// The pointer resting on Pull requests through the end of the write a keyboard press's
/// answer stood for keeps the button's own tooltip: the pointer meeting the button in the
/// answer's first frame and resting there past the kit's show delay, the write ending
/// draws the button's idle tooltip there, still drawn 400 ms on. The answer's end once hid
/// the kit's overlay, and the resting pointer was left with no tooltip.
#[gpui::test]
async fn a_pointer_resting_on_pull_requests_keeps_its_tooltip_as_the_write_ends(
    cx: &mut TestAppContext,
) {
    use crate::tags::tests::{TOOLTIP_DELAY, draw};
    let (_fixture, app, _opener, cx) = refused_by_tab(cx);
    cx.update(|_, cx| {
        appearance::ThemeChoice::Midnight.apply(None, cx);
        cx.set_reduce_motion(true);
    });
    cx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::default());
    draw(cx);
    let button = cx.debug_bounds("pull-requests").expect("the button");
    const IDLE: &str = "pull-requests/tooltip/Discover pull requests and review captured changes";
    meet_in_the_answers_first_frame(cx, button.center());
    draw(cx);
    cx.executor()
        .advance_clock(TOOLTIP_DELAY + Duration::from_millis(150));
    cx.run_until_parked();
    draw(cx);
    assert!(
        answer_drawn(cx),
        "the answer stands under the resting pointer"
    );
    assert_eq!(kit_tooltip_popups(cx).len(), 1, "the answer alone");

    app.update(cx, |app, cx| {
        app.operation_busy = None;
        cx.notify();
    });
    draw(cx);
    assert!(!answer_drawn(cx), "the answer goes with the write");
    for step in 0..=4 {
        let at = format!("{} ms after the write", step * 100);
        assert!(
            cx.debug_bounds(IDLE).is_some(),
            "{at}: the button's own tooltip is drawn under the resting pointer"
        );
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        draw(cx);
    }
}

/// A pointer that rested on Pull requests beside a keyboard press's answer and then left it
/// for blank space leaves no tooltip there as the write ends: Return on the focused button,
/// the pointer meeting it in the answer's first frame and resting there past the kit's
/// 500 ms show delay, so the kit's overlay holds the button's request, built as nothing,
/// then leaving for blank space, the overlay builds that request no more from the frame the
/// pointer's leaving draws, and where the write ends before the window draws again, the
/// overlay's last build of it draws nothing and hides it; either way no frame in the 600 ms
/// after the write's end draws a popup, the reason or the button's idle sentence, and a
/// hover on Changes, then on History, the compact form's glyph toggles beside the button at
/// 18 pt in a 461 × 490 window, waits out the whole show delay. A pointer that left and came
/// back to rest on the button before the write ends is one that came to it later: no frame
/// in the 600 ms after the write's end draws the button's idle tooltip under it, and a hover
/// on Changes then waits out the whole delay. A tooltip shows only for what the pointer
/// rests on: the request left standing would build the button's idle tooltip as the overlay
/// was built again at the write's end, but for the answer it was asked during, and under a
/// pointer back on the button drew it at once, without the show delay. Whether the overlay
/// still held the request after the pointer left, which only the pointer back on the button
/// shows, is checked once every pass has run, so what a person sees fails first.
#[gpui::test]
async fn a_pointer_that_left_the_answer_for_blank_space_draws_no_tooltip_as_the_write_ends(
    cx: &mut TestAppContext,
) {
    use crate::tags::tests::{TOOLTIP_DELAY, draw};
    let (_fixture, app, opener, cx) = refused_by_tab(cx);
    cx.update(|_, cx| {
        appearance::ThemeChoice::Midnight.apply(None, cx);
        cx.set_reduce_motion(true);
    });
    let away = point(px(1.), px(1.));
    cx.simulate_mouse_move(away, None, Modifiers::default());
    compact_form_header(cx);
    cx.update(|window, cx| window.focus(&opener, cx));
    draw(cx);
    let button = cx.debug_bounds("pull-requests").expect("the button");
    let tick = |cx: &mut VisualTestContext, by: Duration| {
        cx.executor().advance_clock(by);
        cx.run_until_parked();
        one_frame(cx);
    };
    // Each pass that draws frames after the pointer left, and whether the overlay still held
    // the button's request, built as nothing, 100 ms after it left.
    let mut held_after_leaving = Vec::new();
    for (pass, neighbour) in [
        ("frames drawn after the pointer left", "changes-tab"),
        ("no frame drawn after the pointer left", "history-tab"),
        ("the pointer back on the button", "changes-tab"),
    ] {
        let frames_after_leaving = pass != "no frame drawn after the pointer left";
        let back = pass == "the pointer back on the button";
        let neighbour = cx.debug_bounds(neighbour).expect("the neighbour");
        meet_in_the_answers_first_frame(cx, button.center());
        draw(cx);
        tick(cx, TOOLTIP_DELAY + Duration::from_millis(150));
        assert!(answer_drawn(cx), "{pass}: the answer stands");
        assert_eq!(kit_tooltip_popups(cx).len(), 1, "{pass}: the answer alone");
        assert!(
            app.read_with(cx, |app, _| app.github_refusal.built_empty.get()),
            "{pass}: the overlay built the button's request as nothing"
        );

        // The pointer leaves for blank space, and the write ends: later, or before the
        // window draws again, the move and the write's end handled in one pass.
        let leave = gpui::MouseMoveEvent {
            position: away,
            modifiers: Modifiers::default(),
            pressed_button: None,
        };
        if frames_after_leaving {
            cx.simulate_event(leave);
            draw(cx);
            tick(cx, Duration::from_millis(100));
            held_after_leaving.push((
                pass,
                app.read_with(cx, |app, _| app.github_refusal.built_empty.get()),
            ));
            if back {
                cx.simulate_mouse_move(
                    button.center() + point(px(2.), px(0.)),
                    None,
                    Modifiers::default(),
                );
                draw(cx);
                tick(cx, Duration::from_millis(100));
                assert!(answer_drawn(cx), "{pass}: the answer stands");
            }
            app.update(cx, |app, cx| {
                app.operation_busy = None;
                cx.notify();
            });
        } else {
            cx.update(|window, cx| {
                window.dispatch_event(gpui::PlatformInput::MouseMove(leave), cx);
                app.update(cx, |app, cx| {
                    app.operation_busy = None;
                    cx.notify();
                });
            });
        }
        one_frame(cx);
        for step in 0..=12 {
            let at = format!("{pass}, {} ms after the write", step * 50);
            assert!(!answer_drawn(cx), "{at}: the answer has gone");
            let popups = kit_tooltip_popups(cx);
            assert!(popups.is_empty(), "{at}: no popup: {popups:?}");
            for idle in [
                "pull-requests/tooltip/Discover pull requests and review captured changes",
                "pull-requests/tooltip/Pull requests · Discover pull requests and review \
                 captured changes",
            ] {
                assert!(
                    cx.debug_bounds(idle).is_none(),
                    "{at}: no idle tooltip at Pull requests"
                );
            }
            tick(cx, Duration::from_millis(50));
        }

        // A hover on the neighbour waits out the show delay.
        cx.simulate_mouse_move(neighbour.center(), None, Modifiers::default());
        draw(cx);
        tick(cx, TOOLTIP_DELAY - Duration::from_millis(50));
        let popups = kit_tooltip_popups(cx);
        assert!(
            popups.is_empty(),
            "{pass}: the neighbour's tooltip waits its show delay: {popups:?}"
        );
        tick(cx, Duration::from_millis(100));
        assert_eq!(
            kit_tooltip_popups(cx).len(),
            1,
            "{pass}: then the neighbour's tooltip shows"
        );

        // The next write.
        cx.simulate_mouse_move(away, None, Modifiers::default());
        tick(cx, TOOLTIP_DELAY * 2);
        app.update(cx, |app, cx| {
            app.operation_busy = Some("Fetching…");
            cx.notify();
        });
        draw(cx);
    }
    app.update(cx, |app, _| app.operation_busy = None);
    assert!(
        held_after_leaving.iter().all(|(_, held)| !held),
        "the overlay holds the button's request no more once the pointer has left: \
         {held_after_leaving:?}"
    );
}

/// Asserts that the last frame drew no tooltip popup, none besides `own`, the popups the
/// page draws of its own ([`own_popups`]), and none of Pull requests' sentences: the reason
/// it is refused for or its idle sentence in either header form.
fn assert_no_tooltip(cx: &mut VisualTestContext, own: &[Bounds<Pixels>], at: &str) {
    let popups: Vec<_> = kit_tooltip_popups(cx)
        .into_iter()
        .filter(|popup| !own.contains(popup))
        .collect();
    assert!(popups.is_empty(), "{at}: no popup: {popups:?}");
    for sentence in [
        REFUSED_TOOLTIP,
        "pull-requests/tooltip/Discover pull requests and review captured changes",
        "pull-requests/tooltip/Pull requests · Discover pull requests and review captured \
         changes",
    ] {
        assert!(
            cx.debug_bounds(sentence).is_none(),
            "{at}: {sentence} is not drawn"
        );
    }
}

/// The popups `page` draws of its own in the kit's popover fill with rounded corners, as a
/// tooltip's popup is drawn ([`kit_tooltip_popups`]), such as Settings' cards: the page
/// opened from the repository with the pointer away from every control and no tooltip
/// shown or waiting, then left for the repository again.
fn own_popups(
    app: &Entity<GitTurtle>,
    page: AppPage,
    cx: &mut VisualTestContext,
) -> Vec<Bounds<Pixels>> {
    use crate::tags::tests::{TOOLTIP_DELAY, draw};
    cx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::default());
    cx.executor().advance_clock(TOOLTIP_DELAY * 2);
    cx.run_until_parked();
    cx.update(|window, cx| {
        app.update(cx, |app, cx| match page {
            AppPage::Settings => app.show_settings(window, cx),
            AppPage::Projects => app.show_projects(window, cx),
            AppPage::Repository => unreachable!("the repository is the page left"),
        })
    });
    draw(cx);
    let own = kit_tooltip_popups(cx);
    cx.update(|window, cx| app.update(cx, |app, cx| app.return_from_page(window, cx)));
    draw(cx);
    assert_eq!(
        app.read_with(cx, |app, _| app.page),
        AppPage::Repository,
        "back on the repository"
    );
    own
}

/// A tooltip Pull requests asked for draws nothing on another page, though the page changes
/// while it still waits out the kit's 500 ms show delay: the pointer meeting the button in
/// the answer's first frame, Settings opened by its shortcut 200 ms later, and the pointer
/// moving 1 px inside the place the button stood, no frame on Settings draws a popup besides
/// Settings' own, the reason or the button's idle sentence, while the write runs, the show
/// coming due 300 ms after the move among them, or in the 600 ms after it ends. The
/// shortcut's key goes down on the Repository page and draws a frame there first, but the
/// button's prepaint, which hands back a request built as nothing, finds none built yet:
/// left waiting across the page change, the show came due on Settings, and the builder,
/// deciding from the last Repository frame, drew the reason over Settings, and the button's
/// idle tooltip once the write had ended. A shortcut pressed after the delay meets a request
/// already built, which that prepaint hands back, so that route drew nothing even without
/// the builder's page check and the page change's hide.
#[gpui::test]
async fn a_tooltip_pull_requests_asked_for_within_its_delay_draws_nothing_on_settings(
    cx: &mut TestAppContext,
) {
    use crate::tags::tests::{TOOLTIP_DELAY, draw};
    let (_fixture, app, opener, cx) = refused_by_tab(cx);
    cx.update(|_, cx| {
        crate::shortcuts::bind_keys(cx);
        appearance::ThemeChoice::Midnight.apply(None, cx);
        cx.set_reduce_motion(true);
    });
    // Settings' own popups while the write runs and once it has ended, which changes a
    // card's height.
    let settings = own_popups(&app, AppPage::Settings, cx);
    app.update(cx, |app, cx| {
        app.operation_busy = None;
        cx.notify();
    });
    let settings_after = own_popups(&app, AppPage::Settings, cx);
    app.update(cx, |app, cx| {
        app.operation_busy = Some("Fetching…");
        cx.notify();
    });
    cx.update(|window, cx| window.focus(&opener, cx));
    draw(cx);
    let button = cx.debug_bounds("pull-requests").expect("the button");
    let tick = |cx: &mut VisualTestContext, by: Duration| {
        cx.executor().advance_clock(by);
        cx.run_until_parked();
        one_frame(cx);
    };
    meet_in_the_answers_first_frame(cx, button.center());
    draw(cx);
    // 200 ms on, 300 ms before the button's show comes due.
    tick(cx, TOOLTIP_DELAY - Duration::from_millis(300));
    assert!(
        answer_drawn(cx),
        "the answer stands under the resting pointer"
    );
    assert_eq!(
        kit_tooltip_popups(cx).len(),
        1,
        "the answer alone, the button's tooltip still waiting out its delay"
    );

    // Settings by its shortcut within the delay, and the pointer moving 1 px where the
    // button stood.
    cx.simulate_keystrokes("secondary-,");
    one_frame(cx);
    assert_eq!(
        app.read_with(cx, |app, _| app.page),
        AppPage::Settings,
        "the shortcut opens Settings"
    );
    assert_no_tooltip(cx, &settings, "Settings' first frame");
    cx.simulate_mouse_move(
        button.center() + point(px(1.), px(0.)),
        None,
        Modifiers::default(),
    );
    one_frame(cx);
    for step in 0..=6 {
        assert_no_tooltip(cx, &settings, &format!("{} ms after the move", step * 100));
        tick(cx, Duration::from_millis(100));
    }

    // The write ends.
    app.update(cx, |app, cx| {
        app.operation_busy = None;
        cx.notify();
    });
    one_frame(cx);
    for step in 0..=12 {
        assert_no_tooltip(
            cx,
            &settings_after,
            &format!("{} ms after the write", step * 50),
        );
        tick(cx, Duration::from_millis(50));
    }
}

/// A page change hides the tooltip the window shows or waits to show, whatever control asked
/// for it and whatever changed the page, and a hover on the new page waits out its own
/// delay, in both of the header's forms at 461 × 490 ([`header_forms`]): the pointer resting
/// past the kit's 500 ms show delay on the wrapped full header's Settings at 13 pt or the
/// compact form's History at 18 pt, its tooltip drawn, Settings opened by its shortcut draws
/// no popup besides its own in its first frame or in the 600 ms after; back on the
/// repository, the pointer meeting the full header's Projects or the compact form's Changes
/// and Projects opened by its shortcut 200 ms later, the show coming due draws nothing over
/// Projects; and the pointer resting past the delay on a theme card of Settings', scrolled
/// into view, its tooltip drawn, Back's shortcut draws no popup on the repository in its
/// first frame, and the pointer meeting the repository's Back to Projects 150 ms later,
/// within the kit's 300 ms grace after a tooltip goes, draws nothing until that control's
/// own delay has passed, and then its own tooltip. The kit's overlay forgets a tooltip only
/// as its trigger's hover ends, which a control the page no longer draws never ends:
/// History's tooltip stood over Settings, Changes' showed over Projects once its delay was
/// up, and the theme card's stood over the repository.
#[gpui::test]
async fn a_page_change_hides_the_tooltip_shown_or_waiting(cx: &mut TestAppContext) {
    use crate::tags::tests::{TOOLTIP_DELAY, draw};
    let (_fixture, app, cx) = repository_window(cx);
    cx.update(|window, cx| {
        window.activate_window();
        crate::shortcuts::bind_keys(cx);
        appearance::ThemeChoice::Midnight.apply(None, cx);
        cx.set_reduce_motion(true);
    });
    let tick = |cx: &mut VisualTestContext, by: Duration| {
        cx.executor().advance_clock(by);
        cx.run_until_parked();
        one_frame(cx);
    };
    let away = point(px(1.), px(1.));
    let back_to_projects = format!(
        "page-back/tooltip/Back to Projects · {}[",
        crate::primary_label()
    );
    // The controls hovered in each form, in `header_forms`' order: one whose tooltip is
    // drawn as Settings opens, and one whose tooltip still waits as Projects opens; the
    // full header's Projects is its labelled return action.
    let hovered = [["settings", "page-back"], ["history-tab", "changes-tab"]];
    for ((form, lay_out, _), [shown, waiting]) in header_forms().into_iter().zip(hovered) {
        cx.simulate_mouse_move(away, None, Modifiers::default());
        tick(cx, TOOLTIP_DELAY * 2);
        lay_out(cx);
        let (settings, projects) = (
            own_popups(&app, AppPage::Settings, cx),
            own_popups(&app, AppPage::Projects, cx),
        );
        let (shown, waiting) = (
            cx.debug_bounds(shown).expect("the control shown"),
            cx.debug_bounds(waiting).expect("the control waiting"),
        );

        // A tooltip shown, and Settings by its shortcut.
        cx.simulate_mouse_move(shown.center(), None, Modifiers::default());
        draw(cx);
        tick(cx, TOOLTIP_DELAY + Duration::from_millis(150));
        assert_eq!(
            kit_tooltip_popups(cx).len(),
            1,
            "{form}: the tooltip is drawn"
        );
        cx.simulate_keystrokes("secondary-,");
        one_frame(cx);
        assert_eq!(
            app.read_with(cx, |app, _| app.page),
            AppPage::Settings,
            "{form}: the shortcut opens Settings"
        );
        for step in 0..=6 {
            assert_no_tooltip(
                cx,
                &settings,
                &format!("{form}: Settings, {} ms after it opened", step * 100),
            );
            tick(cx, Duration::from_millis(100));
        }

        // A tooltip waiting out its delay, and Projects by its shortcut.
        cx.simulate_mouse_move(away, None, Modifiers::default());
        cx.update(|window, cx| app.update(cx, |app, cx| app.return_from_page(window, cx)));
        draw(cx);
        assert_eq!(
            app.read_with(cx, |app, _| app.page),
            AppPage::Repository,
            "{form}: back on the repository"
        );
        tick(cx, TOOLTIP_DELAY * 2);
        cx.simulate_mouse_move(waiting.center(), None, Modifiers::default());
        draw(cx);
        tick(cx, Duration::from_millis(200));
        assert!(
            kit_tooltip_popups(cx).is_empty(),
            "{form}: the tooltip waits out its delay"
        );
        cx.simulate_keystrokes("secondary-shift-o");
        one_frame(cx);
        assert_eq!(
            app.read_with(cx, |app, _| app.page),
            AppPage::Projects,
            "{form}: the shortcut opens Projects"
        );
        for step in 0..=8 {
            assert_no_tooltip(
                cx,
                &projects,
                &format!("{form}: Projects, {} ms after it opened", step * 100),
            );
            tick(cx, Duration::from_millis(100));
        }

        // Back on the repository.
        cx.simulate_mouse_move(away, None, Modifiers::default());
        cx.update(|window, cx| app.update(cx, |app, cx| app.return_from_page(window, cx)));
        draw(cx);

        // A tooltip shown on Settings, and the repository by Back's shortcut.
        tick(cx, TOOLTIP_DELAY * 2);
        cx.simulate_keystrokes("secondary-,");
        draw(cx);
        assert_eq!(
            app.read_with(cx, |app, _| app.page),
            AppPage::Settings,
            "{form}: the shortcut opens Settings again"
        );
        // Settings' first theme card, the page scrolled to put it 160 px down the window.
        let card =
            crate::settings::shown(cx, "settings-theme-0").expect("Settings' first theme card");
        app.update(cx, |app, cx| {
            let page = app.theme_editor.page_scroll();
            let offset = page.offset();
            page.set_offset(point(offset.x, offset.y - (card.top() - px(160.))));
            app.notify_settings_page(cx);
        });
        draw(cx);
        let card =
            crate::settings::shown(cx, "settings-theme-0").expect("Settings' first theme card");
        assert!(
            card.top() > px(100.) && card.bottom() < px(490.),
            "{form}: the card {card:?} stands in the window"
        );
        // What the page draws of its own scrolled so, the pointer away from every control.
        let scrolled = kit_tooltip_popups(cx);
        cx.simulate_mouse_move(card.center(), None, Modifiers::default());
        draw(cx);
        tick(cx, TOOLTIP_DELAY + Duration::from_millis(150));
        let drawn: Vec<_> = kit_tooltip_popups(cx)
            .into_iter()
            .filter(|popup| !scrolled.contains(popup))
            .collect();
        assert_eq!(drawn.len(), 1, "{form}: the theme card's tooltip is drawn");
        cx.simulate_keystrokes("secondary-[");
        one_frame(cx);
        assert_eq!(
            app.read_with(cx, |app, _| app.page),
            AppPage::Repository,
            "{form}: Back's shortcut returns to the repository"
        );
        // The pointer meets the repository's Back to Projects 150 ms after Back's keystroke,
        // within the kit's 300 ms grace after a tooltip goes, in which a hover shows its
        // tooltip at once: nothing is drawn from Back's first frame until that control's own
        // delay has passed, which a hide that left the grace set would not wait out.
        let projects_back = cx
            .debug_bounds("page-back")
            .expect("the repository's Back to Projects");
        let met = Duration::from_millis(150);
        let step = Duration::from_millis(50);
        let mut since_back = Duration::ZERO;
        while since_back < met + TOOLTIP_DELAY {
            if since_back == met {
                cx.simulate_mouse_move(projects_back.center(), None, Modifiers::default());
                one_frame(cx);
            }
            assert_no_tooltip(
                cx,
                &[],
                &format!(
                    "{form}: the repository, {} ms after Back",
                    since_back.as_millis()
                ),
            );
            tick(cx, step);
            since_back += step;
        }
        tick(cx, step);
        assert_eq!(
            kit_tooltip_popups(cx).len(),
            1,
            "{form}: then Back to Projects' tooltip is drawn"
        );
        assert!(
            cx.debug_bounds(back_to_projects.clone().leak()).is_some(),
            "{form}: the tooltip drawn is Back to Projects' own"
        );
    }
}

/// Forgets the side the reason's popup at Pull requests last took and how many times it was
/// laid out to choose one, so a test counts from a frame that chooses it afresh.
fn forget_answer_side(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) {
    app.update(cx, |app, _| app.github_refusal.placed.borrow_mut().take());
    ANSWER_SIDE_LAYOUTS.with(|layouts| layouts.set(0));
}

/// How many times the reason's popup at Pull requests was laid out to choose its side since
/// the count was last taken, which this starts again.
fn answer_side_layouts() -> usize {
    ANSWER_SIDE_LAYOUTS.with(|layouts| layouts.replace(0))
}

/// The side of Pull requests the reason's popup takes chosen afresh, as a keyboard press's
/// answer draws it: with the side remembered forgotten, Return on the focused button draws
/// the answer, laid out as the kit lays the pointer's tooltip out, and Escape then takes it
/// away again.
fn fresh_answer_side(
    app: &Entity<GitTurtle>,
    opener: &FocusHandle,
    cx: &mut VisualTestContext,
) -> gpui_kit::base::Placement {
    use crate::tags::tests::draw;
    forget_answer_side(app, cx);
    cx.update(|window, cx| window.focus(opener, cx));
    key_down(cx, "enter", false);
    key_up(cx, "enter");
    draw(cx);
    assert!(answer_drawn(cx), "the answer stands");
    let side = app
        .read_with(cx, |app, _| app.github_refusal.side.get())
        .expect("the answer takes a side");
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(!answer_drawn(cx), "Escape ends the answer");
    side
}

/// The side of Pull requests the reason's popup takes is chosen again only as what it is
/// chosen from changes: at 13 pt in a 461 × 490 window with a write running, the frame after
/// the side was forgotten lays the popup out to choose it, and the next 20 frames lay out
/// none, with no answer kept, where the popup is never drawn, and with one kept; then
/// another repository tab, another reason, a larger interface size, another scale, a wider
/// window, one repository tab, a 1,480 × 973 window and four repository tabs each lay it
/// out again, the side it then remembers, with no answer drawn, is the side a keyboard
/// press's answer takes chosen afresh, above the button and below it among them, and the 20
/// frames after each lay out none. Chosen in every frame, each of a write's steady frames
/// laid out a tooltip view never drawn; a side remembered from inputs that no longer held
/// would leave the pointer's tooltip over controls the fresh side keeps clear.
#[gpui::test]
async fn the_pull_requests_answer_side_is_chosen_only_as_its_inputs_change(
    cx: &mut TestAppContext,
) {
    use crate::tags::tests::draw;
    let (fixture, app, opener, cx) = refused_by_tab(cx);
    cx.update(|_, cx| {
        cx.bind_keys([gpui::KeyBinding::new(
            "escape",
            crate::ClearSearch,
            Some("GitTurtle"),
        )])
    });
    cx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::default());
    wrapped_full_header(cx);
    forget_answer_side(&app, cx);
    one_frame(cx);
    assert_eq!(answer_side_layouts(), 1, "the first frame chooses the side");
    let steady = |cx: &mut VisualTestContext, at: &str| {
        for _ in 0..20 {
            one_frame(cx);
        }
        assert_eq!(
            answer_side_layouts(),
            0,
            "{at}: 20 steady frames lay out none"
        );
    };
    steady(cx, "no answer kept");

    cx.update(|window, cx| window.focus(&opener, cx));
    key_down(cx, "enter", false);
    key_up(cx, "enter");
    draw(cx);
    assert!(answer_drawn(cx), "the answer stands");
    answer_side_layouts();
    steady(cx, "an answer kept");
    cx.simulate_keystrokes("escape");
    draw(cx);
    answer_side_layouts();

    /// A change of one input to the side, named.
    type Change<'a> = (&'a str, Box<dyn Fn(&mut VisualTestContext) + 'a>);
    let changes: [Change; 8] = [
        (
            "another repository tab",
            Box::new(|cx| hold_tabs(&app, fixture.path(), 2, cx)),
        ),
        (
            "another reason",
            Box::new(|cx| {
                app.update(cx, |app, cx| {
                    app.operation_busy = Some(RequestKind::Send.label());
                    cx.notify();
                })
            }),
        ),
        (
            "a larger interface size",
            Box::new(|cx| crate::focus_ring::sweep::interface_size(cx, 15)),
        ),
        (
            "another scale",
            Box::new(|cx| {
                cx.update(|window, _| {
                    let scale = if window.scale_factor() == 2. { 1.5 } else { 2. };
                    window.set_scale_factor(scale)
                })
            }),
        ),
        (
            "a wider window",
            Box::new(|cx| cx.simulate_resize(size(px(520.), px(490.)))),
        ),
        (
            "one repository tab",
            Box::new(|cx| hold_tabs(&app, fixture.path(), 1, cx)),
        ),
        (
            "a 1,480 × 973 window",
            Box::new(|cx| cx.simulate_resize(size(px(1480.), px(973.)))),
        ),
        (
            "four repository tabs",
            Box::new(|cx| hold_tabs(&app, fixture.path(), 4, cx)),
        ),
    ];
    let mut sides = Vec::new();
    for (at, change) in changes {
        change(cx);
        draw(cx);
        assert!(answer_side_layouts() >= 1, "{at}: lays the popup out again");
        assert!(!answer_drawn(cx), "{at}: no answer drawn");
        let remembered = app.read_with(cx, |app, _| app.github_refusal.side.get());
        let fresh = fresh_answer_side(&app, &opener, cx);
        assert_eq!(
            remembered,
            Some(fresh),
            "{at}: the side remembered is the side chosen afresh"
        );
        sides.push(fresh);
        answer_side_layouts();
        steady(cx, at);
    }
    use gpui_kit::base::Placement;
    assert!(
        sides.contains(&Placement::Top) && sides.contains(&Placement::Bottom),
        "the changes take the popup above the button and below it: {sides:?}"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    app.update(cx, |app, _| app.operation_busy = None);
}

/// The reason's popup at Pull requests, which the status bar holds among its parts, takes no
/// room there, laid out to choose the pointer's side or drawn as a keyboard press's answer:
/// Pull requests focused by Tab, the status line keeps the bounds it had before a write
/// began in the write's first frame and its steady frames, and with the reason standing at
/// the button once the status line's note has lapsed; and at 13 pt in a 639 × 980 window,
/// where a write's status stands in the status bar in the line's place, its progress label
/// and the line holding it keep the room they had in a frame that chose the popup's side
/// afresh, through the answer's frames and past the note. Left in the bar's flow wherever
/// its side held or it was drawn, the popup's empty node took one of the bar's gaps from the
/// status line in each of those frames, and a write's status the bar carried lost its label.
#[gpui::test]
async fn the_pull_requests_answer_takes_no_room_in_the_status_bar(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let (_fixture, app, cx) = repository_window(cx);
    cx.update(|window, _| window.activate_window());
    draw(cx);
    let opener = app.read_with(cx, |app, _| app.pull_requests_focus.clone());
    cx.update(|window, cx| window.focus(&opener, cx));
    draw(cx);
    cx.simulate_keystrokes("shift-tab");
    draw(cx);
    cx.simulate_keystrokes("tab");
    draw(cx);
    let line = |cx: &mut VisualTestContext| cx.debug_bounds("status-line").expect("the line");
    let rest = line(cx);
    app.update(cx, |app, cx| {
        app.operation_busy = Some("Fetching…");
        cx.notify();
    });
    for frame in 0..4 {
        one_frame(cx);
        assert_eq!(
            line(cx),
            rest,
            "the write's frame {frame}: the line keeps its room"
        );
    }
    key_down(cx, "enter", false);
    key_up(cx, "enter");
    draw(cx);
    assert!(answer_drawn(cx), "the reason stands at the button");
    cx.executor()
        .advance_clock(crate::copy_feedback::RESTORE_AFTER + Duration::from_millis(50));
    draw(cx);
    assert!(
        answer_drawn(cx) && app.read_with(cx, |app, _| app.github_refusal_line().is_none()),
        "the reason stays at the button past the status line's note"
    );
    assert_eq!(line(cx), rest, "beside the reason the line keeps its room");

    // At 13 pt in a 639 × 980 window the write's status stands in the status bar, in the
    // line's place: the line holding it and its label keep the bounds they had before
    // Return, in the answer's frames and once the status line's note has lapsed.
    app.update(cx, |app, cx| {
        app.operation_busy = None;
        cx.notify();
    });
    crate::focus_ring::sweep::interface_size(cx, 13);
    cx.simulate_resize(size(px(639.), px(980.)));
    draw(cx);
    cx.update(|window, cx| window.focus(&opener, cx));
    app.update(cx, |app, cx| {
        app.operation_busy = Some("Fetching…");
        cx.notify();
    });
    draw(cx);
    cx.executor()
        .advance_clock(crate::workspace::BUSY_LOOK_DELAY + Duration::from_millis(50));
    draw(cx);
    // A frame that chooses the side afresh lays the popup out with the frame, out of the
    // flow by the kit's positioner: the label's room with no node of the popup's in the bar.
    forget_answer_side(&app, cx);
    one_frame(cx);
    let bar = cx.debug_bounds("status-bar").expect("the status bar");
    let label = |cx: &mut VisualTestContext| {
        cx.debug_bounds("operation-progress")
            .expect("the write's progress label")
    };
    let (before, holding) = (label(cx), line(cx));
    assert!(
        bar.contains(&before.center()) && before.size.width > px(0.),
        "the write's status {before:?} stands in the status bar {bar:?}"
    );
    assert!(
        holding.contains(&before.center()),
        "the line {holding:?} holds the write's status {before:?}"
    );
    key_down(cx, "enter", false);
    key_up(cx, "enter");
    for frame in 0..4 {
        one_frame(cx);
        assert!(
            answer_drawn(cx),
            "frame {frame}: the reason stands at the button"
        );
        assert_eq!(
            (label(cx), line(cx)),
            (before, holding),
            "frame {frame} of the answer: the progress label and its line keep their room"
        );
    }
    cx.executor()
        .advance_clock(crate::copy_feedback::RESTORE_AFTER + Duration::from_millis(50));
    draw(cx);
    assert!(
        answer_drawn(cx) && app.read_with(cx, |app, _| app.github_refusal_line().is_none()),
        "the reason stays at the button past the status line's note"
    );
    assert_eq!(
        (label(cx), line(cx)),
        (before, holding),
        "past the note the progress label and its line keep their room"
    );
    app.update(cx, |app, _| app.operation_busy = None);
}

/// The answer a keyboard press of Pull requests stands at the button lasts the busy spell
/// while the button keeps focus, and ends with whichever comes first: the write ending,
/// focus leaving by Tab or by a click elsewhere, or the window turning inactive. Each
/// ending takes it away for good: a write that starts later, focus coming back or the
/// window turning active again brings back nothing no key asked for.
#[gpui::test]
async fn a_keyboard_answer_at_pull_requests_lasts_the_spell_on_the_button(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let (_fixture, app, opener, cx) = refused_by_tab(cx);
    let focused = |cx: &mut VisualTestContext| cx.update(|window, _| opener.is_focused(window));
    let busy = |cx: &mut VisualTestContext, busy: Option<&'static str>| {
        app.update(cx, |app, cx| {
            app.operation_busy = busy;
            cx.notify();
        });
        draw(cx);
    };
    let answer = |cx: &mut VisualTestContext, at: &str| {
        assert!(focused(cx), "{at}: Pull requests holds focus");
        key_down(cx, "enter", false);
        key_up(cx, "enter");
        draw(cx);
        cx.executor()
            .advance_clock(crate::copy_feedback::RESTORE_AFTER + Duration::from_millis(50));
        draw(cx);
        assert!(answer_drawn(cx), "{at}: the reason stands at the button");
    };

    answer(cx, "the write ending");
    busy(cx, None);
    assert!(!answer_drawn(cx), "the reason goes as the write ends");
    busy(cx, Some("Pushing…"));
    assert!(focused(cx), "focus stays on the button");
    assert!(
        !answer_drawn(cx),
        "a later write brings it back to no press"
    );

    answer(cx, "Tab");
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert!(!focused(cx), "Tab moves on");
    // The button's blur, which the frame that moves focus reports as it ends, takes it in
    // the next, as the pointer's tooltip outlasts the pointer by its grace period.
    draw(cx);
    assert!(!answer_drawn(cx), "the reason goes with focus");
    cx.simulate_keystrokes("shift-tab");
    draw(cx);
    assert!(focused(cx), "Shift+Tab comes back");
    assert!(!answer_drawn(cx), "focus coming back brings nothing back");

    answer(cx, "a click elsewhere");
    let pane = cx.debug_bounds("history-pane").expect("History's pane");
    cx.simulate_click(pane.center(), Modifiers::default());
    draw(cx);
    draw(cx);
    assert!(!focused(cx), "the click takes focus to History");
    assert!(!answer_drawn(cx), "the reason goes with focus");
    cx.update(|window, cx| window.focus(&opener, cx));
    draw(cx);

    answer(cx, "the window turning inactive");
    cx.deactivate_window();
    draw(cx);
    draw(cx);
    assert!(
        !answer_drawn(cx),
        "the reason goes as the window turns inactive"
    );
    cx.update(|window, _| window.activate_window());
    draw(cx);
    draw(cx);
    assert!(focused(cx), "focus comes back with the window");
    assert!(!answer_drawn(cx), "and brings nothing back");
    busy(cx, None);
}

/// The popups the last frame drew, in the window's logical pixels: surfaces in the kit's
/// popover fill that lie inside the window clear of its sides and are no taller than a few
/// lines, as a tooltip's is. The window's raised surfaces, the header's and its panes',
/// share the fill, laid against a side of the window or taller.
fn popover_popups(cx: &mut VisualTestContext) -> Vec<Bounds<Pixels>> {
    let popover = cx.read(|cx| {
        gpui_kit::Background::from(gpui_kit::component::Theme::global(cx).tokens.popover)
    });
    cx.update(|window, _| {
        let (scale, width) = (window.scale_factor(), window.viewport_size().width);
        let logical = |value: gpui::ScaledPixels| px(value.as_f32() / scale);
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| quad.background == popover)
            .map(|quad| {
                Bounds::from_corners(
                    point(logical(quad.bounds.left()), logical(quad.bounds.top())),
                    point(logical(quad.bounds.right()), logical(quad.bounds.bottom())),
                )
            })
            .filter(|popup| {
                popup.left() > px(0.5)
                    && popup.right() < width - px(0.5)
                    && popup.size.height < px(160.)
            })
            .collect()
    })
}

/// Draws one frame, as the window draws after an event, where [`crate::tags::tests::draw`]
/// draws three.
fn one_frame(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
}

/// A keyboard press's answer at Pull requests stays drawn wherever the pointer goes, and
/// the button offers no tooltip of its own meanwhile, which would say the same sentence:
/// the pointer meeting the button before the frame that answers the press, crossing the
/// button a frame at each step, resting on it past the kit's 500 ms show delay and its
/// 150 ms slide, and leaving it, every frame draws the answer and one popup that says why.
/// The pointer resting there once took the answer away and drew the button's tooltip in
/// its place only after that delay and slide, so for up to 0.65 s nothing said why.
#[gpui::test]
async fn a_keyboard_answer_at_pull_requests_stays_drawn_under_the_pointer(cx: &mut TestAppContext) {
    use crate::tags::tests::{TOOLTIP_DELAY, draw};
    let (_fixture, app, opener, cx) = refused_by_tab(cx);
    cx.update(|_, cx| {
        appearance::ThemeChoice::Midnight.apply(None, cx);
        cx.set_reduce_motion(true);
    });
    cx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::default());
    draw(cx);
    let button = cx.debug_bounds("pull-requests").expect("the button");
    let says_why = |cx: &mut VisualTestContext, at: &str| {
        assert!(answer_drawn(cx), "{at}: the answer is drawn");
        assert_eq!(
            tooltip_popups(cx).len(),
            1,
            "{at}: one popup says why, among {:?}",
            popover_popups(cx)
        );
    };

    // The pointer meets the button as the key goes down, before any frame answers it.
    key_down(cx, "enter", false);
    cx.simulate_mouse_move(button.center(), None, Modifiers::default());
    key_up(cx, "enter");
    one_frame(cx);
    says_why(cx, "the frame that answers the press");
    draw(cx);
    cx.executor()
        .advance_clock(TOOLTIP_DELAY + Duration::from_millis(150));
    draw(cx);
    says_why(
        cx,
        "past the show delay of a pointer that met the button first",
    );

    // Across the button, a frame at each step, from outside its left edge to past its right.
    cx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::default());
    draw(cx);
    let steps = 8;
    for step in 0..=steps {
        let x =
            button.left() - px(8.) + (button.size.width + px(16.)) * (step as f32 / steps as f32);
        cx.simulate_mouse_move(point(x, button.center().y), None, Modifiers::default());
        one_frame(cx);
        says_why(cx, &format!("crossing it at {x:?}"));
    }

    // Resting on it, a frame every 50 ms past the show delay and the slide.
    cx.simulate_mouse_move(button.center(), None, Modifiers::default());
    one_frame(cx);
    says_why(cx, "coming to rest on it");
    for tick in 1..=16 {
        cx.executor().advance_clock(Duration::from_millis(50));
        cx.executor().run_until_parked();
        one_frame(cx);
        says_why(cx, &format!("resting on it for {} ms", tick * 50));
    }

    // Leaving it.
    cx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::default());
    one_frame(cx);
    says_why(cx, "leaving it");
    cx.executor()
        .advance_clock(TOOLTIP_DELAY + Duration::from_millis(150));
    draw(cx);
    says_why(cx, "once it has left");
    assert!(
        cx.update(|window, _| opener.is_focused(window)),
        "focus stays on the button"
    );
    app.update(cx, |app, _| app.operation_busy = None);
}

/// The answer a keyboard press stands at Pull requests says the reason that refuses the
/// panel now: a write giving way to an outbound action mid-spell builds it again in the
/// action's words, the status line dropping the write's sentence rather than go on saying
/// it for up to 1.5 s, and it goes once nothing refuses the panel. It once kept the words of
/// the spell it began in.
#[gpui::test]
async fn a_keyboard_answer_at_pull_requests_follows_a_changed_reason(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let (_fixture, app, opener, cx) = refused_by_tab(cx);
    key_down(cx, "enter", false);
    key_up(cx, "enter");
    draw(cx);
    assert!(
        cx.debug_bounds(REFUSED_TOOLTIP).is_some(),
        "the answer says to wait for the write"
    );
    app.update(cx, |app, cx| {
        app.operation_busy = Some(RequestKind::Send.label());
        cx.notify();
    });
    draw(cx);
    let sending: &'static str = format!(
        "pull-requests/tooltip/{}",
        open_refused_sentence(RequestKind::Send.reason())
    )
    .leak();
    assert!(answer_drawn(cx), "the answer stays as the reason changes");
    assert!(
        app.read_with(cx, |app, _| app.github_refusal_line().is_none())
            && refusals_heard().is_empty(),
        "the status line and its live region drop the write's sentence"
    );
    assert!(
        cx.debug_bounds(sending).is_some() && cx.debug_bounds(REFUSED_TOOLTIP).is_none(),
        "it says the outbound action's reason alone"
    );
    assert!(
        cx.update(|window, _| opener.is_focused(window)),
        "focus stays on the button"
    );
    // The write's reason coming back within the note's 1.5 s brings back no sentence.
    app.update(cx, |app, cx| {
        app.operation_busy = Some("Fetching…");
        cx.notify();
    });
    draw(cx);
    assert!(
        app.read_with(cx, |app, _| app.github_refusal_line().is_none())
            && refusals_heard().is_empty(),
        "the status line and its live region keep the write's sentence dropped"
    );
    app.update(cx, |app, cx| {
        app.operation_busy = None;
        cx.notify();
    });
    draw(cx);
    assert!(
        !answer_drawn(cx) && cx.debug_bounds(sending).is_none(),
        "it goes once nothing refuses the panel"
    );
}

/// Escape on Pull requests with the pointer resting on it ends the answer a keyboard press
/// stands there, which is drawn there, and does nothing else; the next Escape is the
/// window's. Kept but not drawn under the pointer, the answer once took an Escape that
/// changed nothing visible.
#[gpui::test]
async fn escape_ends_the_answer_at_pull_requests_under_a_resting_pointer(cx: &mut TestAppContext) {
    use crate::tags::tests::{TOOLTIP_DELAY, draw};
    let (_fixture, app, opener, cx) = refused_by_tab(cx);
    cx.update(|_, cx| {
        cx.bind_keys([gpui::KeyBinding::new(
            "escape",
            crate::ClearSearch,
            Some("GitTurtle"),
        )])
    });
    let focused = |cx: &mut VisualTestContext| cx.update(|window, _| opener.is_focused(window));
    let button = cx.debug_bounds("pull-requests").expect("the button");
    key_down(cx, "enter", false);
    key_up(cx, "enter");
    draw(cx);
    cx.simulate_mouse_move(button.center(), None, Modifiers::default());
    draw(cx);
    cx.executor()
        .advance_clock(TOOLTIP_DELAY + Duration::from_millis(150));
    draw(cx);
    assert!(
        answer_drawn(cx),
        "the answer stands under the resting pointer"
    );

    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(!answer_drawn(cx), "Escape ends it");
    assert!(focused(cx), "and does nothing else");
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(!focused(cx), "the next Escape is the window's");
    app.update(cx, |app, _| app.operation_busy = None);
}

/// A keyboard press's answer at Pull requests is said once, by the status line and its
/// live region: the tooltip drawn at the button, the kit's tooltip node with it, is out
/// of the accessibility tree, so the sentence reaches an assistive technology in the
/// status line's text and the live region only. Drawn in the tree, the tooltip node, a
/// third with the sentence, could be read again as it appeared.
#[gpui::test]
async fn a_keyboard_answer_at_pull_requests_is_spoken_by_the_live_region_alone(
    cx: &mut TestAppContext,
) {
    use crate::native_accessibility::{reachable, written};
    use crate::tags::tests::draw;
    let (_fixture, app, _opener, cx) = refused_by_tab(cx);
    key_down(cx, "enter", false);
    key_up(cx, "enter");
    draw(cx);
    assert!(answer_drawn(cx), "the reason stands at the button");
    written::forget();
    draw(cx);
    let size = cx.update(|window, _| window.viewport_size());
    let window = physical_rect(cx, Bounds::new(point(px(0.), px(0.)), size));
    // The kit's tooltip writes a node of its own, named by its text, inside the element
    // that holds it, as GPUI writes it: only the app's own wrappers record theirs.
    let mut popup = gpui::accesskit::Node::new(Role::Tooltip);
    popup.set_label(REFUSED_SENTENCE);
    let holder = written::get("pull-requests-answer").map(|_| "pull-requests-answer");
    let tree = written::Assembly::default()
        .everything(None)
        .node("tooltip-popup", popup, holder)
        .tree(window, None);
    let saying: Vec<Role> = reachable(tree)
        .into_iter()
        .filter(|node| node.name.as_deref() == Some(REFUSED_SENTENCE))
        .map(|node| node.role)
        .collect();
    assert_eq!(
        saying,
        [Role::Label, Role::Status],
        "the sentence reaches assistive technology in the status line and its live region"
    );
    app.update(cx, |app, _| app.operation_busy = None);
}

/// A held Return or Space on a refused Pull requests answers once and opens nothing as the
/// write ends: its repeats, marked held as Wayland and macOS send them or sent as fresh
/// presses with no key-up between them as X11 sends them, before and after the write ends,
/// say nothing more, and its key-up once the write has ended opens no panel; the next press
/// opens it at once. GPUI arms a Button's press on any Enter or Space key-down and makes it
/// as the key comes up, so that key-up opened the panel the press had been refused.
#[gpui::test]
async fn a_held_refused_press_of_pull_requests_answers_once_and_opens_nothing(
    cx: &mut TestAppContext,
) {
    use crate::tags::tests::draw;
    let (_fixture, app, cx) = repository_window(cx);
    let panel = closed_panel(&app, cx);
    draw(cx);
    let opener = app.read_with(cx, |app, _| app.pull_requests_focus.clone());
    let open = |cx: &mut VisualTestContext| cx.update(|window, cx| window.has_active_dialog(cx));
    for key in ["enter", "space"] {
        cx.update(|window, cx| window.focus(&opener, cx));
        app.update(cx, |app, _| app.operation_busy = Some("Fetching…"));
        draw(cx);
        key_down(cx, key, false);
        draw(cx);
        let said = refusals_heard();
        assert_eq!(said.len(), 1, "{key}: answered as it goes down");
        for is_held in [true, true, false, false] {
            key_down(cx, key, is_held);
            draw(cx);
        }
        assert_eq!(
            refusals_heard(),
            said,
            "{key}: its repeats say nothing more"
        );

        app.update(cx, |app, _| app.operation_busy = None);
        draw(cx);
        for is_held in [true, false] {
            key_down(cx, key, is_held);
            draw(cx);
        }
        key_up(cx, key);
        draw(cx);
        cx.run_until_parked();
        assert!(!open(cx), "{key}: its key-up after the write opens nothing");
        assert_eq!(refusals_heard(), said, "{key}: nor says anything more");
        assert!(
            cx.update(|window, _| opener.is_focused(window)),
            "{key}: focus stays on the button"
        );

        key_down(cx, key, false);
        key_up(cx, key);
        draw(cx);
        assert!(open(cx), "{key}: the next press opens the panel at once");
        cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
        settle_panel(&app, cx).await;
        draw(cx);
        assert!(!open(cx), "{key}: closed again");
    }
}

/// A refused Return held on Pull requests while Space is pressed and released, the write
/// ending before Return comes up, opens nothing: the refused key-downs never arm the
/// button's press, which GPUI arms on any Enter or Space key-down and makes as the key
/// comes up, and Space took the latch that would have caught Return's key-up. Armed by
/// Return going down, that key-up opened the panel the press had been refused. The next
/// press opens it at once.
#[gpui::test]
async fn a_refused_return_held_across_a_space_opens_nothing(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let (_fixture, app, cx) = repository_window(cx);
    let panel = closed_panel(&app, cx);
    draw(cx);
    let opener = app.read_with(cx, |app, _| app.pull_requests_focus.clone());
    let open = |cx: &mut VisualTestContext| cx.update(|window, cx| window.has_active_dialog(cx));
    cx.update(|window, cx| window.focus(&opener, cx));
    app.update(cx, |app, _| app.operation_busy = Some("Fetching…"));
    draw(cx);
    key_down(cx, "enter", false);
    draw(cx);
    key_down(cx, "space", false);
    draw(cx);
    key_up(cx, "space");
    draw(cx);
    assert_eq!(refusals_heard().len(), 1, "each press is answered");
    app.update(cx, |app, _| app.operation_busy = None);
    draw(cx);
    key_up(cx, "enter");
    draw(cx);
    cx.run_until_parked();
    assert!(!open(cx), "Return's key-up after the write opens nothing");
    assert!(
        cx.update(|window, _| opener.is_focused(window)),
        "focus stays on the button"
    );

    key_down(cx, "enter", false);
    key_up(cx, "enter");
    draw(cx);
    assert!(open(cx), "the next press opens the panel at once");
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
    settle_panel(&app, cx).await;
}

/// Return that goes down on Pull requests while the panel can open and comes up once a write
/// has started is a press the write refuses: it opens nothing and is answered at the button
/// and in the status line, as one refused as it goes down is, focus staying on the button.
/// The button's press, armed as the key went down, would otherwise open the panel over
/// the write that refuses it.
#[gpui::test]
async fn a_return_released_after_a_write_starts_answers_at_the_button(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let (_fixture, app, cx) = repository_window(cx);
    let _panel = closed_panel(&app, cx);
    cx.update(|window, _| window.activate_window());
    draw(cx);
    let opener = app.read_with(cx, |app, _| app.pull_requests_focus.clone());
    cx.update(|window, cx| window.focus(&opener, cx));
    draw(cx);
    key_down(cx, "enter", false);
    draw(cx);
    assert!(
        refusals_heard().is_empty(),
        "nothing refuses it as it goes down"
    );
    app.update(cx, |app, cx| {
        app.operation_busy = Some("Fetching…");
        cx.notify();
    });
    draw(cx);
    key_up(cx, "enter");
    draw(cx);
    cx.run_until_parked();
    assert!(
        !cx.update(|window, cx| window.has_active_dialog(cx)),
        "the press opens nothing"
    );
    assert!(answer_drawn(cx), "the reason stands at the button");
    assert_eq!(refusals_heard().len(), 1, "and is spoken once");
    assert!(
        cx.update(|window, _| opener.is_focused(window)),
        "focus stays on the button"
    );
    app.update(cx, |app, _| app.operation_busy = None);
}

/// A real cancelled read under a reopened panel: the read is submitted, the close cancels
/// it, the panel reopens over its drain, and a Send refused by that drain stays to be sent.
/// The reopened panel, the refused confirmation and the drain's own `operation_busy` all
/// survive the drain's end; the tests beside this one set the busy spell by hand.
#[gpui::test]
async fn a_refused_send_under_a_reopened_panel_survives_the_drain(cx: &mut TestAppContext) {
    use crate::views::tests::draw;
    let (_fixture, app, panel, cx) = busy_fixture_panel(cx).await;
    // Opened at rest, so a click lands where the last frame drew its button.
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
    settle_panel(&app, cx).await;
    let pull = local_pull(&app, cx);
    cx.update(|_, cx| {
        cx.set_reduce_motion(true);
        panel.update(cx, |panel, _| panel.pull = Some(pull.clone()));
    });
    open_notice_panel(&app, &panel, (13, 1480., 980.), cx).await;

    // Changes, held as a large comparison holds it.
    let held = app.update(cx, |app, _| app.operations.hold());
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.changes(window, cx)));
    draw(cx);
    let running = RequestKind::Compare.label();
    let busy = |cx: &mut VisualTestContext| app.read_with(cx, |app, _| app.operation_busy);
    assert_eq!(busy(cx), Some(running), "the read runs");

    // Closing cancels it, and its drain still holds the busy spell.
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
    draw(cx);
    assert_eq!(busy(cx), Some(running), "the cancelled read still drains");
    assert!(
        !cx.update(|window, cx| window.has_active_dialog(cx)),
        "the panel is closed"
    );

    // Pull requests opens the panel again at once, over that drain.
    crate::copy_feedback::tests::click(cx, "pull-requests");
    draw(cx);
    assert!(
        cx.update(|window, cx| window.has_active_dialog(cx)),
        "the panel reopens at once"
    );

    // A Send the drain refuses says why and stays to be sent.
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.confirm = Some(confirmed_comment());
            panel.submit(window, cx);
        })
    });
    draw(cx);
    panel.read_with(cx, |panel, _| {
        assert!(!panel.pending, "nothing is sent");
        assert!(panel.confirm.is_some(), "the confirmation stays");
        assert_eq!(
            panel.error.as_deref(),
            Some("Wait for the pull request comparison to finish, then try again.")
        );
    });
    assert_eq!(busy(cx), Some(running), "nothing clobbers the drain");

    // The drain ends: the panel survives, its refusal with it.
    drop(held);
    app.read_with(cx, |app, _| app.operations.drain());
    settle_panel(&app, cx).await;
    draw(cx);
    assert_eq!(busy(cx), None, "the drain has ended");
    assert!(
        cx.update(|window, cx| window.has_active_dialog(cx)),
        "the reopened panel survives"
    );
    panel.read_with(cx, |panel, _| {
        assert!(!panel.closed, "still open");
        assert!(panel.confirm.is_some(), "the refused confirmation stays");
    });
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
    settle_panel(&app, cx).await;
}

/// Pressing Pull requests at rest opens the panel and takes its tooltip with it. Kept
/// through every press, "Discover pull requests…" could stay over the opened panel: only
/// a refused press, which opens nothing, answers in the tooltip.
#[gpui::test]
async fn the_idle_pull_requests_tooltip_goes_as_the_panel_opens(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let (_fixture, app, cx) = repository_window(cx);
    let _panel = closed_panel(&app, cx);
    draw(cx);
    const TOOLTIP: &str =
        "pull-requests/tooltip/Discover pull requests and review captured changes";
    let button = cx.debug_bounds("pull-requests").expect("the button");
    cx.simulate_mouse_move(button.center(), None, Modifiers::default());
    cx.executor().advance_clock(Duration::from_millis(500));
    draw(cx);
    assert!(cx.debug_bounds(TOOLTIP).is_some(), "shown on hover");

    cx.simulate_click(button.center(), Modifiers::default());
    draw(cx);
    assert!(
        cx.update(|window, cx| window.has_active_dialog(cx)),
        "the panel opens"
    );
    assert!(
        cx.debug_bounds(TOOLTIP).is_none(),
        "its tooltip goes in the frame the panel opens"
    );
    cx.executor().advance_clock(Duration::from_millis(500));
    draw(cx);
    assert!(
        cx.debug_bounds(TOOLTIP).is_none(),
        "and does not come back over it"
    );
    settle_panel(&app, cx).await;
}

/// The status strip names the keys of the panel's control that holds focus where it has
/// its own, Escape by the panel's footer button, and nothing for a control with none,
/// such as a field. The panel registered no control, so the strip stayed empty on its
/// lists as on everything else.
#[gpui::test]
async fn the_status_strip_names_only_the_focused_controls_own_keys(cx: &mut TestAppContext) {
    use crate::shortcuts::DialogKeys;
    let (_fixture, app, cx) = repository_window(cx);
    let panel = cx.update(|window, cx| {
        let repo = app.read(cx).repository.clone().unwrap();
        let panel = cx.new(|cx| {
            Panel::new(
                std::rc::Rc::new(crate::github_view::AppGithubHost::new(&app, cx)),
                repo,
                "main".into(),
                window,
                cx,
            )
        });
        panel.update(cx, |panel, cx| panel.close(window, cx));
        panel
    });
    crate::tags::tests::draw(cx);
    open_panel(&app, cx).await;
    let hints = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| app.update(cx, |app, cx| app.status_hints(window, cx)))
    };
    let (files, lines, confirmation, field) = panel.read_with(cx, |panel, cx| {
        (
            panel.review.file_focus.clone(),
            panel.review.line_focus.clone(),
            panel.conversations.confirm_focus.clone(),
            panel.destination.read(cx).focus_handle(cx),
        )
    });
    for (focus, keys, name) in [
        (files, DialogKeys::GithubFiles, "the changed files"),
        (lines, DialogKeys::GithubPatch, "the patch"),
        (
            confirmation,
            DialogKeys::GithubConfirmation,
            "the confirmation",
        ),
    ] {
        cx.update(|window, cx| window.focus(&focus, cx));
        let named = hints(cx).unwrap_or_else(|| panic!("{name} name their keys"));
        assert_eq!(named, keys.key_hints().whole(), "{name}");
        assert!(named.contains("Esc Back to repository"), "{name}: {named}");
    }
    cx.update(|window, cx| window.focus(&field, cx));
    assert_eq!(hints(cx), None, "a field has no keys of its own to name");
}
