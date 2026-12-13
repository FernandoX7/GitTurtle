use super::super::*;
use super::helpers::*;
use core::prelude::v1::test;
#[cfg(target_os = "linux")]
use gpui_kit::component::Root;
#[cfg(target_os = "linux")]
use std::cell::RefCell;
#[cfg(target_os = "linux")]
use std::rc::Rc;

/// The lines `text` takes at the panel's 12 pt wrapped in `width`.
fn lines_wrapped(cx: &mut VisualTestContext, text: &str, width: Pixels) -> usize {
    cx.update(|window, _| {
        let style = window.text_style();
        window
            .text_system()
            .shape_text(
                SharedString::from(text.to_owned()),
                appearance::ui_text(12.),
                &[style.to_run(text.len())],
                Some(width),
                None,
            )
            .map_or(1, |lines| {
                lines
                    .iter()
                    .map(|line| line.wrap_boundaries.len() + 1)
                    .sum()
            })
    })
}

/// What is wrong with how the last frame shows a send's failure, `said`, under the one
/// rule for a failure whose line offers no remedy: the line whole in the body's view, and
/// the line itself the stop that holds focus, around its words, whole in that view, with
/// its ring, 1 px of the accent, whole on all four sides on the stop's own edge. Nothing
/// where all of that holds; then the line's height with the lines its words take in its
/// width.
fn failure_shown(
    said: &str,
    name: &str,
    cx: &mut VisualTestContext,
) -> (Vec<String>, (Pixels, usize)) {
    let mut wrong = Vec::new();
    let body = cx.debug_bounds("github-panel").expect("the body");
    let within = |drawn: Bounds<Pixels>| {
        drawn.size.height > px(0.)
            && drawn.top() >= body.top()
            && drawn.bottom() <= body.bottom()
            && drawn.left() >= body.left()
            && drawn.right() <= body.right()
    };
    let line = cx.debug_bounds("github-error").expect("the failure's line");
    if !within(line) {
        wrong.push(format!(
            "{name}: the line {line:?} is not whole in the body's view {body:?}"
        ));
    }
    match cx.debug_bounds("github-part-failure") {
        None => wrong.push(format!("{name}: the failure's line is no stop")),
        Some(stop) => {
            let around = stop.top() <= line.top()
                && stop.bottom() >= line.bottom()
                && stop.left() <= line.left()
                && stop.right() >= line.right();
            if !within(stop) || !around {
                wrong.push(format!(
                    "{name}: the stop {stop:?} is not whole in the body's view {body:?} \
                     around the line {line:?}"
                ));
            }
            let rings = rings_on(cx, stop);
            if !matches!(rings[..], [ring] if ring.drawn && ring.whole && ring.width == px(1.)) {
                wrong.push(format!(
                    "{name}: the line holds focus, its ring whole on its own edge {stop:?}: \
                     {rings:?}"
                ));
            }
        }
    }
    let lines = lines_wrapped(cx, said, line.size.width);
    (wrong, (line.size.height, lines))
}

/// What is wrong with the stop Tab goes on to from the failure's line: focus inside the
/// body, off the line, on a control below it that the frame draws with an accent ring whole
/// in the body's view.
fn next_stop_shown(name: &str, cx: &mut VisualTestContext) -> Vec<String> {
    let mut wrong = Vec::new();
    let inside = cx.update(|window, _| {
        window
            .context_stack()
            .iter()
            .any(|context| context.contains(review::BODY))
    });
    if !inside || on_failure_line(cx) {
        wrong.push(format!(
            "{name}: Tab goes on from the line to a control inside the body"
        ));
    }
    let body = cx.debug_bounds("github-panel").expect("the body");
    let line = cx.debug_bounds("github-part-failure");
    let accent: gpui::Hsla = cx.read(|cx| rgb(palette(cx).accent).into());
    let rings: Vec<_> = crate::focus_ring::painted_outlines(cx, accent)
        .into_iter()
        .filter(|ring| ring.drawn && ring.whole)
        .filter(|ring| {
            ring.bounds.top() >= body.top()
                && ring.bounds.bottom() <= body.bottom()
                && ring.bounds.left() >= body.left()
                && ring.bounds.right() <= body.right()
        })
        .collect();
    let below = rings
        .iter()
        .any(|ring| line.is_none_or(|line| ring.bounds.center().y > line.bottom()));
    if !below {
        wrong.push(format!(
            "{name}: the next stop draws its ring whole in the body's view {body:?} below \
             the line {line:?}: {rings:?}"
        ));
    }
    wrong
}

/// A creation that fails for any reason says why in view, at `at`: each failure's sentence,
/// word for word, on the panel's top line, wrapped whole inside the body's view though
/// Send stood at the form's foot, with the form open below it, what was typed kept and
/// its draft kept; focus on the line itself, a stop with its ring whole on its own edge;
/// Tab going on to Pull requests, the control below it, drawn whole with its ring, and
/// Shift+Tab coming back; and no request after the failure. Each failure is sent from the
/// form the one before left, as a person tries again. Focus once stayed on the form's
/// title field, and at 18 pt in a 461 × 490 window went to Pull requests, whose press
/// leaves the form.
async fn assert_failed_creations_are_shown(cx: &mut TestAppContext, at: (u8, f32, f32)) {
    use crate::tags::tests::draw;
    let (_fixture, app, panel, script, cx) = creation_panel(cx, Vec::new(), "feature");
    crate::focus_ring::sweep::prepare(&app, cx);
    open_creation(&app, at, cx).await;
    let mut wrong = Vec::new();
    let mut drawn = Vec::new();
    for (round, (kind, status, said)) in FAILED_CREATIONS.into_iter().enumerate() {
        let name = format!("{kind} at {} pt in {} × {}", at.0, at.1, at.2);
        let send = review_failing_creation(&app, &panel, &script, status, cx).await;
        cx.update(|window, cx| send.focus(window, cx));
        draw(cx);
        press_return(cx);
        settle_panel(&app, cx).await;
        draw(cx);
        draw(cx);
        panel.read_with(cx, |panel, cx| {
            assert_eq!(panel.error.as_deref(), Some(said), "{name}");
            assert!(
                panel.create
                    && panel.confirm.is_none()
                    && !panel.pending
                    && panel.existing.is_none(),
                "{name}: the form stays open"
            );
            assert_eq!(
                panel.title.read(cx).value().as_ref(),
                "Keep the review's place",
                "{name}"
            );
            assert_eq!(
                panel.body.read(cx).value().as_ref(),
                "Typed description",
                "{name}"
            );
            assert!(
                panel
                    .saved
                    .iter()
                    .any(|draft| matches!(draft, Draft::Pull(pull) if pull.head == "feature")),
                "{name}: the draft is kept"
            );
        });
        assert_eq!(
            script.asked("POST", "/pulls"),
            round + 1,
            "{name}: sent once"
        );
        assert_eq!(
            script.requests.lock().unwrap().len(),
            5 * (round + 1),
            "{name}: no request follows the failure"
        );
        let (shown, line) = failure_shown(said, &name, cx);
        wrong.extend(shown);
        // Tab goes on to the control below the line, and Shift+Tab comes back to it.
        cx.simulate_keystrokes("tab");
        draw(cx);
        draw(cx);
        let back = panel
            .read_with(cx, |panel, _| {
                panel.review.buttons.kept("github-create-back")
            })
            .expect("Pull requests");
        if cx.update(|window, _| back.is_focused(window)) {
            let back = whole_in_body(cx, "github-create-back", &name);
            assert_ringed_whole(cx, back, &name);
        } else {
            wrong.push(format!(
                "{name}: Tab from the line goes to Pull requests, below it"
            ));
        }
        wrong.extend(next_stop_shown(&name, cx));
        cx.simulate_keystrokes("shift-tab");
        draw(cx);
        draw(cx);
        wrong.extend(failure_shown(said, &format!("{name}, back by Shift+Tab"), cx).0);
        assert_eq!(
            script.requests.lock().unwrap().len(),
            5 * (round + 1),
            "{name}: the keys ask nothing"
        );
        drawn.push((name, line));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    // Every line its words wrap to is drawn: the lines' one height, whatever the sentence.
    let size = appearance::ui_text(12.);
    for (name, (height, lines)) in &drawn {
        let each = *height / *lines as f32;
        let (_, (first, of)) = &drawn[0];
        assert!(
            (each - *first / *of as f32).abs() < px(0.01) && each >= size,
            "{name}: {lines} lines of the {size:?} text in {height:?}, where {}'s {of} take \
             {first:?}",
            drawn[0].0
        );
    }
}

#[gpui::test]
async fn a_failed_creation_says_why_in_view_at_13_pt_in_a_half_tile(cx: &mut TestAppContext) {
    assert_failed_creations_are_shown(cx, (13, 461., 490.)).await;
}

#[gpui::test]
async fn a_failed_creation_says_why_in_view_at_18_pt_in_a_half_tile(cx: &mut TestAppContext) {
    assert_failed_creations_are_shown(cx, (18, 461., 490.)).await;
}

#[gpui::test]
async fn a_failed_creation_says_why_in_view_at_13_pt_in_a_wide_window(cx: &mut TestAppContext) {
    assert_failed_creations_are_shown(cx, (13, 1480., 973.)).await;
}

#[gpui::test]
async fn a_failed_creation_says_why_in_view_at_18_pt_in_a_wide_window(cx: &mut TestAppContext) {
    assert_failed_creations_are_shown(cx, (18, 1480., 973.)).await;
}

/// A creation cancelled from the busy row's Cancel says so in view wherever the body has
/// scrolled since, at 13 pt in a 461 × 490 window: the person wheels up to Cancel, on the
/// panel's top line, presses it and wheels back down to the form while the request winds
/// down, and the sentence it ends with is drawn whole in the body's view, the form open
/// below it, with focus on the line itself, its ring whole. Nothing was sent, and nothing
/// follows.
#[gpui::test]
async fn a_cancelled_creation_says_so_in_view_at_13_pt_in_a_half_tile(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let (_fixture, app, panel, script, cx) = creation_panel(cx, Vec::new(), "feature");
    crate::focus_ring::sweep::prepare(&app, cx);
    open_creation(&app, (13, 461., 490.), cx).await;
    let send = review_failing_creation(&app, &panel, &script, Some(201), cx).await;
    cx.update(|window, cx| send.focus(window, cx));
    draw(cx);
    let sending = app.read_with(cx, |app, _| app.operations.hold());
    press_return(cx);
    draw(cx);
    assert!(panel.read_with(cx, |panel, _| panel.pending), "sent");
    let wheel = |cx: &mut VisualTestContext, by: Pixels| {
        let body = cx.debug_bounds("github-panel").expect("the body");
        cx.simulate_event(ScrollEvent {
            position: body.center(),
            delta: ScrollDelta::Pixels(point(px(0.), by)),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
            source: Default::default(),
        });
        draw(cx);
    };
    wheel(cx, px(4000.));
    let cancel = whole_in_body(cx, "github-cancel", "the busy row's Cancel");
    cx.simulate_click(cancel.center(), Modifiers::none());
    draw(cx);
    wheel(cx, px(-4000.));
    let body = cx.debug_bounds("github-panel").expect("the body");
    let row = cx.debug_bounds("github-busy-row").expect("the busy row");
    assert!(
        row.bottom() <= body.top(),
        "back at the form's foot, the busy row {row:?} lies above the body's view {body:?}"
    );
    drop(sending);
    app.read_with(cx, |app, _| app.operations.drain());
    settle_panel(&app, cx).await;
    draw(cx);
    draw(cx);
    const SAID: &str = "GitHub action cancelled before submission";
    panel.read_with(cx, |panel, cx| {
        assert_eq!(panel.error.as_deref(), Some(SAID));
        assert!(panel.create && panel.confirm.is_none() && !panel.pending);
        assert_eq!(
            panel.title.read(cx).value().as_ref(),
            "Keep the review's place"
        );
    });
    assert_eq!(script.asked("POST", "/pulls"), 0, "nothing was sent");
    assert_eq!(script.requests.lock().unwrap().len(), 2, "nothing follows");
    let (wrong, _) = failure_shown(SAID, "a cancel", cx);
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A key held on Send to GitHub across a creation that fails presses nothing and types
/// nothing, at `interface` pt in a 461 × 490 window, where the failure's line is brought
/// into view with focus on it: the held Return's repeats, as each platform delivers them
/// and as X11's release and press pairs, while the creation is sent and once it has
/// failed, leave the form open, byte for byte, review nothing again and send nothing
/// again, with the line whole in view and ringed all the while. The line takes no press:
/// once the key has come up, a fresh Return and a fresh Space there do nothing either.
async fn assert_a_key_held_on_send_across_a_failed_creation_presses_nothing(
    cx: &mut TestAppContext,
    interface: u8,
) {
    use crate::branch_actions::tests::enter;
    use crate::tags::tests::draw;
    let (_fixture, app, panel, script, cx) = creation_panel(cx, Vec::new(), "feature");
    crate::focus_ring::sweep::prepare(&app, cx);
    let (kind, status, said) = FAILED_CREATIONS[0];
    open_creation(&app, (interface, 461., 490.), cx).await;
    let send = review_failing_creation(&app, &panel, &script, status, cx).await;
    cx.update(|window, cx| {
        window.activate_window();
        send.focus(window, cx)
    });
    draw(cx);
    let form = |cx: &mut VisualTestContext| {
        panel.read_with(cx, |panel, cx| {
            let fields = [&panel.title, &panel.head, &panel.base]
                .map(|input| input.read(cx).value().to_string());
            (fields, panel.body.read(cx).value().to_string())
        })
    };
    let typed = form(cx);
    let sending = app.read_with(cx, |app, _| app.operations.hold());
    enter(cx, Some(false));
    draw(cx);
    assert!(panel.read_with(cx, |panel, _| panel.pending), "sent");
    let unchanged = |cx: &mut VisualTestContext, when: &str| {
        assert_eq!(form(cx), typed, "{when}");
        assert!(
            panel.read_with(cx, |panel, _| panel.create && panel.confirm.is_none()),
            "{when}: the form stays open, and nothing is reviewed again"
        );
        assert!(script.asked("POST", "/pulls") <= 1, "{when}: sent once");
    };
    hold_return(cx, "while it is sent", unchanged);
    drop(sending);
    app.read_with(cx, |app, _| app.operations.drain());
    settle_panel(&app, cx).await;
    draw(cx);
    draw(cx);
    assert_eq!(
        panel
            .read_with(cx, |panel, _| panel.error.clone())
            .as_deref(),
        Some(said),
        "{kind}"
    );
    let shown = |cx: &mut VisualTestContext, when: &str| {
        let (wrong, _) = failure_shown(said, when, cx);
        assert!(wrong.is_empty(), "{wrong:#?}");
    };
    shown(cx, "as the failure lands");
    hold_return(cx, "once it has failed", unchanged);
    for _ in 0..3 {
        x11_repeat(cx, "enter");
        unchanged(cx, "a release and its press, in two batches");
    }
    shown(cx, "through the held key's repeats");
    enter(cx, None);
    draw(cx);
    unchanged(cx, "as the key comes up");
    enter(cx, Some(false));
    enter(cx, None);
    settle_panel(&app, cx).await;
    draw(cx);
    unchanged(cx, "a fresh Return on the line");
    key_goes_down(cx, "space", false);
    key_comes_up(cx, "space");
    settle_panel(&app, cx).await;
    draw(cx);
    unchanged(cx, "a fresh Space on the line");
    shown(cx, "after the fresh presses");
    assert_eq!(script.requests.lock().unwrap().len(), 5, "nothing follows");
    assert_eq!(script.asked("POST", "/pulls"), 1, "one creation was sent");
    assert!(panel.read_with(cx, |panel, _| !panel.pending));
}

#[gpui::test]
async fn a_key_held_on_send_across_a_failed_creation_presses_nothing_at_13_pt(
    cx: &mut TestAppContext,
) {
    assert_a_key_held_on_send_across_a_failed_creation_presses_nothing(cx, 13).await;
}

#[gpui::test]
async fn a_key_held_on_send_across_a_failed_creation_presses_nothing_at_18_pt(
    cx: &mut TestAppContext,
) {
    assert_a_key_held_on_send_across_a_failed_creation_presses_nothing(cx, 18).await;
}

/// A creation sent by a pointer's click that fails rests focus on its line with the ring
/// drawn, at 13 pt in a 461 × 490 window: a click leaves the window's keyboard ring
/// unmarked, and a line that drew none would hold a focus nobody sees.
#[gpui::test]
async fn a_clicked_creation_that_fails_rings_its_line_at_13_pt_in_a_half_tile(
    cx: &mut TestAppContext,
) {
    use crate::tags::tests::draw;
    let (_fixture, app, panel, script, cx) = creation_panel(cx, Vec::new(), "feature");
    crate::focus_ring::sweep::prepare(&app, cx);
    let (kind, status, said) = FAILED_CREATIONS[0];
    open_creation(&app, (13, 461., 490.), cx).await;
    review_failing_creation(&app, &panel, &script, status, cx).await;
    let send = whole_in_body(cx, "github-confirm-send", "Send to GitHub");
    cx.simulate_click(send.center(), Modifiers::none());
    settle_panel(&app, cx).await;
    draw(cx);
    draw(cx);
    assert_eq!(
        panel
            .read_with(cx, |panel, _| panel.error.clone())
            .as_deref(),
        Some(said),
        "{kind}"
    );
    let (wrong, _) = failure_shown(said, "after a click on Send", cx);
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert_eq!(script.requests.lock().unwrap().len(), 5, "nothing follows");
}

/// A failure whose line takes focus is read once, from the line: the line is the node that
/// holds focus, a status named by its whole sentence, which a screen reader reads as it
/// follows focus there, and the window's alert, which says every other failure of the
/// panel, leaves this one to it. Said by both, the sentence was read twice.
#[gpui::test]
async fn a_failure_that_takes_focus_is_read_from_its_line_alone(cx: &mut TestAppContext) {
    use crate::copy_feedback::tests::alerted;
    use crate::native_accessibility::written;
    use crate::tags::tests::draw;
    let (_fixture, app, panel, script, cx) = creation_panel(cx, Vec::new(), "feature");
    crate::focus_ring::sweep::prepare(&app, cx);
    let (kind, status, said) = FAILED_CREATIONS[0];
    open_creation(&app, (13, 461., 490.), cx).await;
    let send = review_failing_creation(&app, &panel, &script, status, cx).await;
    cx.update(|window, cx| send.focus(window, cx));
    draw(cx);
    assert_eq!(alerted(cx), None, "nothing is alerted before the send");
    press_return(cx);
    settle_panel(&app, cx).await;
    draw(cx);
    draw(cx);
    assert_eq!(
        panel
            .read_with(cx, |panel, _| panel.error.clone())
            .as_deref(),
        Some(said),
        "{kind}"
    );
    let (wrong, _) = failure_shown(said, kind, cx);
    assert!(wrong.is_empty(), "{wrong:#?}");
    let line = written::get("github-error")
        .expect("the failure's line")
        .node;
    assert_eq!(line.role(), Role::Status, "the line stays a status");
    assert_eq!(line.label(), Some(said), "named by its whole sentence");
    assert!(
        line.supports_action(gpui::accesskit::Action::Focus),
        "the line is the node that takes focus"
    );
    assert_eq!(
        written::announced("github-error"),
        None,
        "the line is no live region: focus reads it"
    );
    assert_eq!(
        alerted(cx),
        None,
        "the window's alert leaves the failure to the line that holds focus"
    );
}

/// A failure's line that goes while it holds focus hands the focus to the content the
/// panel shows, the form's title field, drawn with its ring: left on a line no frame
/// draws, focus was on nothing, Tab started again from the window's first stop and Escape
/// reached nothing of the panel.
#[gpui::test]
async fn a_failures_line_that_goes_hands_its_focus_to_the_form(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let (_fixture, app, panel, script, cx) = creation_panel(cx, Vec::new(), "feature");
    crate::focus_ring::sweep::prepare(&app, cx);
    let (kind, status, said) = FAILED_CREATIONS[0];
    open_creation(&app, (13, 461., 490.), cx).await;
    let send = review_failing_creation(&app, &panel, &script, status, cx).await;
    cx.update(|window, cx| send.focus(window, cx));
    draw(cx);
    press_return(cx);
    settle_panel(&app, cx).await;
    draw(cx);
    draw(cx);
    let (wrong, _) = failure_shown(said, kind, cx);
    assert!(wrong.is_empty(), "{wrong:#?}");
    let in_title = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let title = panel.read(cx).title.read(cx).focus_handle(cx);
            title.is_focused(window)
        })
    };
    assert!(!in_title(cx), "the line holds focus, not the title");
    // The line clears, as it does when the next request starts.
    cx.update(|_, cx| {
        panel.update(cx, |panel, cx| {
            panel.error = None;
            cx.notify();
        })
    });
    draw(cx);
    draw(cx);
    assert!(
        cx.debug_bounds("github-error").is_none()
            && cx.debug_bounds("github-part-failure").is_none(),
        "the line has gone"
    );
    assert!(
        in_title(cx),
        "the title field takes the focus the line held"
    );
    let title = whole_in_body(cx, "github-create-title", "the title field");
    crate::focus_ring::assert_input_ringed(cx, title, "the title field");
    escape(cx);
    assert!(
        !cx.update(|window, cx| window.has_active_dialog(cx)),
        "Escape closes the panel"
    );
    assert_eq!(script.requests.lock().unwrap().len(), 5, "nothing follows");
}

/// A send whose failure answers on the panel's top line with no reply open: a review, a
/// comment on the pull request, or a conversation's Resolve or Reopen.
#[derive(Clone, Copy, Debug, PartialEq)]
enum TopLineSend {
    Review,
    Comment,
    Resolve,
    Reopen,
}

/// A review, a comment, a Resolve or a Reopen that fails says why in view, at `at`: its
/// failure answers on the panel's top line, which stood above the body's top as Send was
/// pressed at the foot of what it sends, and the body brings the line into view whole
/// with focus on the line itself, its ring whole on its own edge. Tab goes on to the
/// control below it, drawn with its ring whole in view, and Shift+Tab comes back; Return
/// and Space on the line do nothing. The draft is kept and nothing is sent again. Focus
/// once stayed where sending left it, on the kept draft or the section, which the line's
/// reveal could leave out of view. (A reply's failure is drawn in its composer.)
async fn assert_a_failed_send_says_why_in_view(
    cx: &mut TestAppContext,
    sent: TopLineSend,
    at: (u8, f32, f32),
) {
    use crate::tags::tests::draw;
    let name = format!("{sent:?} at {} pt in {} × {}", at.0, at.1, at.2);
    let (_fixture, app, cx) = repository_window(cx);
    crate::focus_ring::sweep::prepare(&app, cx);
    let script = github::Scripted::default();
    let scripted = script.clone();
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let pull = github::review::fixture_pull(false);
    let repository = Repository::parse("gitturtle-fixture/native-review").unwrap();
    let mut threads = Client(UiTransport::Fixture { moved: false })
        .review_threads(
            &pull.capture(repository),
            None,
            &OperationControl::default(),
        )
        .unwrap();
    for thread in &mut threads.items {
        thread.target.account = github::Scripted::LOGIN.into();
    }
    let target = threads.items[0].target.clone();
    let conversation = matches!(sent, TopLineSend::Resolve | TopLineSend::Reopen);
    // The pull request read again before the write, then the write refused; a Resolve's
    // or a Reopen's first read finds the script empty, as a lost connection answers
    // nothing.
    if !conversation {
        script.answer(200, serde_json::to_string(&pull).unwrap());
        script.answer(422, r#"{"message":"Validation Failed"}"#);
    }
    let panel = cx.update(|window, cx| {
        let repo = app.read(cx).repository.clone().unwrap();
        let panel = cx.new(|cx| Panel::new(app.downgrade(), repo, "main".into(), window, cx));
        panel.update(cx, |panel, cx| {
            panel.scripted = Some(scripted);
            panel.account = Some(github::Scripted::LOGIN.into());
            panel.notice = None;
            panel.destination.update(cx, |input, cx| {
                input.set_value("gitturtle-fixture/native-review", window, cx)
            });
            panel.pull = Some(pull);
            panel.review.show_list = false;
            panel.review.section = if conversation {
                Section::Overview
            } else {
                Section::Review
            };
            panel.discussion = sent == TopLineSend::Comment;
            panel.receive_threads(threads, None);
            panel.close(window, cx);
        });
        panel
    });
    cx.simulate_resize(size(px(at.1), px(at.2)));
    cx.update(|window, cx| appearance::apply_text_sizes(at.0, 12, window, cx));
    draw(cx);
    cx.update(|window, cx| {
        assert_eq!(window.scale_factor(), 2., "the test window's scale");
        assert_eq!(window.viewport_size(), size(px(at.1), px(at.2)));
        window.activate_window();
        app.update(cx, |app, cx| app.open_github(window, cx))
    });
    settle_panel(&app, cx).await;
    draw(cx);
    // What is sent is reviewed as its own press reviews it, at the foot of what it sends.
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            if conversation {
                panel.confirm = Some(Confirmation {
                    account: target.account.clone(),
                    action: Action::SetThreadResolved {
                        target: target.clone(),
                        resolved: sent == TopLineSend::Resolve,
                    },
                });
                panel.focus_confirmation(window, cx);
            } else {
                panel
                    .body
                    .update(cx, |input, cx| input.set_value(TYPED, window, cx));
                panel.review_submission(window, cx);
            }
        })
    });
    draw(cx);
    assert!(
        panel.read_with(cx, |panel, _| panel.confirm.is_some()),
        "{name}: the submission is reviewed: {:?}",
        panel.read_with(cx, |panel, _| panel.error.clone())
    );
    let send = panel
        .read_with(cx, |panel, _| {
            panel.review.buttons.kept("github-confirm-send")
        })
        .expect("Send to GitHub");
    cx.update(|window, cx| send.focus(window, cx));
    draw(cx);
    whole_in_body(
        cx,
        "github-confirm-send",
        "Send to GitHub, where it is pressed",
    );
    press_return(cx);
    settle_panel(&app, cx).await;
    draw(cx);
    draw(cx);
    let kept = |cx: &mut VisualTestContext, when: &str| {
        panel.read_with(cx, |panel, cx| {
            assert!(
                !panel.pending && panel.confirm.is_none() && panel.error.is_some(),
                "{name}, {when}: the send fails and says so: {:?}",
                panel.error
            );
            if !conversation {
                assert_eq!(
                    panel.body.read(cx).value().as_ref(),
                    TYPED,
                    "{name}, {when}"
                );
            }
        });
        assert_eq!(
            script.requests.lock().unwrap().len(),
            if conversation { 1 } else { 2 },
            "{name}, {when}: sent once, and nothing follows the failure"
        );
    };
    kept(cx, "as it lands");
    let said = panel
        .read_with(cx, |panel, _| panel.error.clone())
        .expect("the failure");
    let (wrong, _) = failure_shown(&said, &name, cx);
    assert!(wrong.is_empty(), "{wrong:#?}");

    cx.simulate_keystrokes("tab");
    draw(cx);
    draw(cx);
    let wrong = next_stop_shown(&name, cx);
    assert!(wrong.is_empty(), "{wrong:#?}");
    cx.simulate_keystrokes("shift-tab");
    draw(cx);
    draw(cx);
    let (wrong, _) = failure_shown(&said, &format!("{name}, back by Shift+Tab"), cx);
    assert!(wrong.is_empty(), "{wrong:#?}");

    // The line takes no press.
    press_return(cx);
    key_goes_down(cx, "space", false);
    key_comes_up(cx, "space");
    settle_panel(&app, cx).await;
    draw(cx);
    kept(cx, "after Return and Space on the line");
    let (wrong, _) = failure_shown(&said, &format!("{name}, after its presses"), cx);
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[gpui::test]
async fn a_failed_review_says_why_in_view_at_13_pt_in_a_half_tile(cx: &mut TestAppContext) {
    assert_a_failed_send_says_why_in_view(cx, TopLineSend::Review, (13, 461., 490.)).await;
}

#[gpui::test]
async fn a_failed_review_says_why_in_view_at_18_pt_in_a_half_tile(cx: &mut TestAppContext) {
    assert_a_failed_send_says_why_in_view(cx, TopLineSend::Review, (18, 461., 490.)).await;
}

#[gpui::test]
async fn a_failed_review_says_why_in_view_at_13_pt_in_a_wide_window(cx: &mut TestAppContext) {
    assert_a_failed_send_says_why_in_view(cx, TopLineSend::Review, (13, 1480., 973.)).await;
}

#[gpui::test]
async fn a_failed_comment_says_why_in_view_at_13_pt_in_a_half_tile(cx: &mut TestAppContext) {
    assert_a_failed_send_says_why_in_view(cx, TopLineSend::Comment, (13, 461., 490.)).await;
}

#[gpui::test]
async fn a_failed_comment_says_why_in_view_at_18_pt_in_a_half_tile(cx: &mut TestAppContext) {
    assert_a_failed_send_says_why_in_view(cx, TopLineSend::Comment, (18, 461., 490.)).await;
}

#[gpui::test]
async fn a_failed_resolve_says_why_in_view_at_13_pt_in_a_half_tile(cx: &mut TestAppContext) {
    assert_a_failed_send_says_why_in_view(cx, TopLineSend::Resolve, (13, 461., 490.)).await;
}

#[gpui::test]
async fn a_failed_resolve_says_why_in_view_at_18_pt_in_a_half_tile(cx: &mut TestAppContext) {
    assert_a_failed_send_says_why_in_view(cx, TopLineSend::Resolve, (18, 461., 490.)).await;
}

#[gpui::test]
async fn a_failed_reopen_says_why_in_view_at_13_pt_in_a_half_tile(cx: &mut TestAppContext) {
    assert_a_failed_send_says_why_in_view(cx, TopLineSend::Reopen, (13, 461., 490.)).await;
}

#[gpui::test]
async fn a_failed_reopen_says_why_in_view_at_18_pt_in_a_wide_window(cx: &mut TestAppContext) {
    assert_a_failed_send_says_why_in_view(cx, TopLineSend::Reopen, (18, 1480., 973.)).await;
}

/// A Resolve that fails beside an open reply rests focus on its line above the body, at
/// 13 pt in a 461 × 490 window: the panel's top line stands above the body while a reply is
/// open, in view, and the failure's line there is the stop that takes focus, its ring
/// whole on its own edge, where focus once went back to the reply's draft, away from the
/// answer. The reply stays open with nothing sent again.
#[gpui::test]
async fn a_failed_resolve_beside_an_open_reply_rests_focus_on_the_line_above_the_body(
    cx: &mut TestAppContext,
) {
    use crate::tags::tests::draw;
    let (_fixture, app, cx) = repository_window(cx);
    crate::focus_ring::sweep::prepare(&app, cx);
    let script = github::Scripted::default();
    let scripted = script.clone();
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let pull = github::review::fixture_pull(false);
    let repository = Repository::parse("gitturtle-fixture/native-review").unwrap();
    let mut threads = Client(UiTransport::Fixture { moved: false })
        .review_threads(
            &pull.capture(repository),
            None,
            &OperationControl::default(),
        )
        .unwrap();
    for thread in &mut threads.items {
        thread.target.account = github::Scripted::LOGIN.into();
    }
    let target = threads.items[0].target.clone();
    let panel = cx.update(|window, cx| {
        let repo = app.read(cx).repository.clone().unwrap();
        let panel = cx.new(|cx| Panel::new(app.downgrade(), repo, "main".into(), window, cx));
        panel.update(cx, |panel, cx| {
            panel.scripted = Some(scripted);
            panel.account = Some(github::Scripted::LOGIN.into());
            panel.notice = None;
            panel.destination.update(cx, |input, cx| {
                input.set_value("gitturtle-fixture/native-review", window, cx)
            });
            panel.pull = Some(pull);
            panel.review.show_list = false;
            panel.review.section = Section::Overview;
            panel.receive_threads(threads, None);
            panel.close(window, cx);
        });
        panel
    });
    cx.simulate_resize(size(px(461.), px(490.)));
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    draw(cx);
    cx.update(|window, cx| {
        assert_eq!(window.scale_factor(), 2., "the test window's scale");
        window.activate_window();
        app.update(cx, |app, cx| app.open_github(window, cx))
    });
    settle_panel(&app, cx).await;
    draw(cx);
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.begin_reply(target.clone(), window, cx)
        })
    });
    draw(cx);
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.confirm = Some(Confirmation {
                account: target.account.clone(),
                action: Action::SetThreadResolved {
                    target: target.clone(),
                    resolved: true,
                },
            });
            panel.focus_confirmation(window, cx);
        })
    });
    draw(cx);
    let send = panel
        .read_with(cx, |panel, _| {
            panel.review.buttons.kept("github-confirm-send")
        })
        .expect("Send to GitHub");
    cx.update(|window, cx| send.focus(window, cx));
    draw(cx);
    press_return(cx);
    settle_panel(&app, cx).await;
    draw(cx);
    draw(cx);
    panel.read_with(cx, |panel, _| {
        assert!(
            !panel.pending && panel.confirm.is_none() && panel.error.is_some(),
            "the Resolve fails and says so: {:?}",
            panel.error
        );
        assert!(panel.conversations.active.is_some(), "the reply stays open");
    });
    assert_eq!(script.requests.lock().unwrap().len(), 1, "sent once");
    let top = cx
        .debug_bounds("github-top-line")
        .expect("the line above the body");
    let body = cx.debug_bounds("github-panel").expect("the body");
    let line = cx.debug_bounds("github-error").expect("the failure's line");
    let stop = cx
        .debug_bounds("github-part-failure")
        .expect("the failure's line is a stop");
    assert!(
        stop.top() >= top.top()
            && stop.bottom() <= body.top()
            && stop.top() <= line.top()
            && stop.bottom() >= line.bottom(),
        "the stop {stop:?} stands around the line {line:?}, in the top line {top:?} above \
         the body {body:?}"
    );
    let rings = rings_on(cx, stop);
    assert!(
        matches!(rings[..], [ring] if ring.drawn && ring.whole && ring.width == px(1.)),
        "the line holds focus, its ring whole on its own edge {stop:?}: {rings:?}"
    );
}

/// What a send ends in on the panel's top line, for the frames it lands in: a creation's
/// failure, whose line takes focus, or its refusal for an existing pull request, whose
/// remedy does, Open #7 beside the line or Refresh PRs above it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum FailedLanding {
    Failure,
    Open,
    Refresh,
}

/// A send's failure lands in one frame, at `interface` pt in a 461 × 490 window: the first
/// frame the body draws once the answer is in shows what holds focus, the failure's line
/// or the refusal's remedy, whole in the body's view with the focus the landing gave, and
/// every frame after it draws the body's view and each part of the body where that first
/// frame did; the last frame draws the line whole and the focused control's ring whole.
/// The reveal once ran after the landing's frame had painted: that frame drew the line
/// above the view, the form below it moved down by the line's height, and the next frame
/// jumped to the line.
async fn assert_a_failure_lands_in_one_frame(
    cx: &mut TestAppContext,
    interface: u8,
    landing: FailedLanding,
) {
    use crate::tags::tests::draw;
    let name = format!("{landing:?} at {interface} pt in 461 × 490");
    let rows = match landing {
        FailedLanding::Open => rows_holding_seven(),
        FailedLanding::Failure | FailedLanding::Refresh => Vec::new(),
    };
    let (_fixture, app, panel, script, cx) = creation_panel(cx, rows, "feature");
    crate::focus_ring::sweep::prepare(&app, cx);
    let at = (interface, 461., 490.);
    let (_, status, said) = FAILED_CREATIONS[0];
    let send = match landing {
        FailedLanding::Failure => {
            open_creation(&app, at, cx).await;
            review_failing_creation(&app, &panel, &script, status, cx).await
        }
        FailedLanding::Open | FailedLanding::Refresh => {
            review_creation(&app, &panel, &script, at, (422, github::EXISTS), false, cx).await
        }
    };
    cx.update(|window, cx| send.focus(window, cx));
    draw(cx);
    let sending = app.read_with(cx, |app, _| app.operations.hold());
    press_return(cx);
    draw(cx);
    assert!(
        panel.read_with(cx, |panel, _| panel.pending),
        "{name}: sent"
    );

    // The window's frames, one for each layout of the repository page under the panel.
    let window_frames = || {
        crate::in_frame::probe::take()
            .iter()
            .filter(|frame| frame.region == "repository-columns")
            .count()
    };
    crate::in_frame::probe::watch();
    review::BODY_FRAMES.set(Some(Vec::new()));
    drop(sending);
    app.read_with(cx, |app, _| app.operations.drain());
    settle_panel(&app, cx).await;
    let asked = window_frames();
    for _ in 0..4 {
        crate::width_walk::frame(cx);
    }
    let later = window_frames();
    crate::in_frame::probe::stop();
    let drawn = review::BODY_FRAMES.take().expect("watched");
    assert!(
        panel.read_with(cx, |panel, _| panel.error.is_some() && !panel.pending),
        "{name}: the send failed"
    );
    // The frames since the answer: the busy row, a part of the body while the send is in
    // flight, has gone.
    let part = |frame: &review::BodyFrame, name: &str| {
        frame
            .parts
            .iter()
            .find(|(part, _)| part == name)
            .map(|(_, bounds)| *bounds)
    };
    let landed: Vec<_> = drawn
        .iter()
        .filter(|frame| part(frame, "busy").is_none())
        .collect();
    assert!(
        asked >= 1 && later == 4 && landed.len() > later,
        "{name}: the landing drew {asked} frames of the window by itself and the display \
         {later} more, {} of them the body's since the answer",
        landed.len()
    );
    // One settled frame: every frame since the answer draws the body's view and each part
    // where the first of them did.
    let focused = match landing {
        FailedLanding::Failure => "failure",
        FailedLanding::Open => "open-existing",
        FailedLanding::Refresh => "refresh",
    };
    let mut settled: Vec<&review::BodyFrame> = Vec::new();
    for frame in landed.iter().copied() {
        let seen = |seen: &&review::BodyFrame| {
            seen.view == frame.view && seen.parts == frame.parts && seen.focused == frame.focused
        };
        if !settled.iter().any(seen) {
            settled.push(frame);
        }
    }
    assert_eq!(
        settled.len(),
        1,
        "{name}: the {} frames since the answer, {asked} of the window's drawn by the \
         landing itself, draw the body in one place: {focused} at {:?}",
        landed.len(),
        settled
            .iter()
            .map(|frame| part(frame, focused))
            .collect::<Vec<_>>()
    );
    let first = landed[0];
    let room = cx.update(|_, cx| appearance::button_ring_room(cx));
    let shown = part(first, focused).unwrap_or_else(|| panic!("{name}: {focused} is drawn"));
    assert!(
        first.focused.is_some() && revealed_whole(shown, first.view, room),
        "{name}: the first frame draws {focused} {shown:?} whole in the body {:?}, focus \
         given",
        first.view
    );
    whole_in_body(cx, "github-error", &name);
    match landing {
        FailedLanding::Failure => {
            let (wrong, _) = failure_shown(said, &name, cx);
            assert!(wrong.is_empty(), "{wrong:#?}");
        }
        FailedLanding::Open | FailedLanding::Refresh => {
            let remedy = if landing == FailedLanding::Open {
                Landed::Open
            } else {
                Landed::Refresh
            };
            assert_eq!(
                first.focused.as_ref(),
                Some(&remedy.focus(&panel, cx)),
                "{name}: the remedy's focus"
            );
            let control = whole_in_body(cx, remedy.selector(), &name);
            assert_ringed_whole(cx, control, &name);
        }
    }
    assert_eq!(script.requests.lock().unwrap().len(), 5, "{name}");
}

#[gpui::test]
async fn a_failed_creation_lands_in_one_frame_at_13_pt_in_a_half_tile(cx: &mut TestAppContext) {
    assert_a_failure_lands_in_one_frame(cx, 13, FailedLanding::Failure).await;
}

#[gpui::test]
async fn a_failed_creation_lands_in_one_frame_at_18_pt_in_a_half_tile(cx: &mut TestAppContext) {
    assert_a_failure_lands_in_one_frame(cx, 18, FailedLanding::Failure).await;
}

#[gpui::test]
async fn a_refusal_with_its_action_lands_in_one_frame_at_13_pt_in_a_half_tile(
    cx: &mut TestAppContext,
) {
    assert_a_failure_lands_in_one_frame(cx, 13, FailedLanding::Open).await;
}

#[gpui::test]
async fn a_refusal_with_its_action_lands_in_one_frame_at_18_pt_in_a_half_tile(
    cx: &mut TestAppContext,
) {
    assert_a_failure_lands_in_one_frame(cx, 18, FailedLanding::Open).await;
}

#[gpui::test]
async fn a_refusal_naming_refresh_lands_in_one_frame_at_13_pt_in_a_half_tile(
    cx: &mut TestAppContext,
) {
    assert_a_failure_lands_in_one_frame(cx, 13, FailedLanding::Refresh).await;
}

#[gpui::test]
async fn a_refusal_naming_refresh_lands_in_one_frame_at_18_pt_in_a_half_tile(
    cx: &mut TestAppContext,
) {
    assert_a_failure_lands_in_one_frame(cx, 18, FailedLanding::Refresh).await;
}

/// Send to GitHub pressed while the window is busy says why in view, at `at`: the refusal
/// answers on the panel's top line, which stood above the body's top as Send was pressed at
/// the form's foot, and the body brings the line into view whole with focus on it, its
/// ring whole, under the rule a failed send follows. Nothing is sent, the confirmation
/// stays for Send once the window is free, and Return on the line refuses nothing again.
/// The line once stayed out of view, and Send seemed to do nothing.
async fn assert_a_send_a_busy_window_refuses_says_why_in_view(
    cx: &mut TestAppContext,
    at: (u8, f32, f32),
) {
    use crate::tags::tests::draw;
    let name = format!("busy at {} pt in {} × {}", at.0, at.1, at.2);
    let (_fixture, app, panel, script, cx) = creation_panel(cx, Vec::new(), "feature");
    crate::focus_ring::sweep::prepare(&app, cx);
    open_creation(&app, at, cx).await;
    let send = review_failing_creation(&app, &panel, &script, None, cx).await;
    cx.update(|window, cx| {
        window.activate_window();
        send.focus(window, cx)
    });
    draw(cx);
    whole_in_body(
        cx,
        "github-confirm-send",
        "Send to GitHub, where it is pressed",
    );
    app.update(cx, |app, _| app.operation_busy = Some("Fetching…"));
    draw(cx);
    press_return(cx);
    settle_panel(&app, cx).await;
    draw(cx);
    draw(cx);
    let said = format!("{}, then try again.", crate::workspace::BUSY_REASON);
    let refused = |cx: &mut VisualTestContext, when: &str| {
        panel.read_with(cx, |panel, _| {
            assert_eq!(
                panel.error.as_deref(),
                Some(said.as_str()),
                "{name}, {when}"
            );
            assert!(
                panel.confirm.is_some() && !panel.pending && panel.create,
                "{name}, {when}: the confirmation stays for Send once the window is free"
            );
            panel.presses.error
        })
    };
    let presses = refused(cx, "as it is refused");
    assert_eq!(
        script.requests.lock().unwrap().len(),
        2,
        "{name}: nothing was sent"
    );
    let (wrong, _) = failure_shown(&said, &name, cx);
    assert!(wrong.is_empty(), "{wrong:#?}");
    press_return(cx);
    key_goes_down(cx, "space", false);
    key_comes_up(cx, "space");
    settle_panel(&app, cx).await;
    draw(cx);
    assert_eq!(
        refused(cx, "after Return and Space on the line"),
        presses,
        "{name}: the line takes no press, so nothing is refused again"
    );
    assert_eq!(script.requests.lock().unwrap().len(), 2, "{name}");
}

#[gpui::test]
async fn a_send_a_busy_window_refuses_says_why_in_view_at_13_pt_in_a_half_tile(
    cx: &mut TestAppContext,
) {
    assert_a_send_a_busy_window_refuses_says_why_in_view(cx, (13, 461., 490.)).await;
}

#[gpui::test]
async fn a_send_a_busy_window_refuses_says_why_in_view_at_18_pt_in_a_half_tile(
    cx: &mut TestAppContext,
) {
    assert_a_send_a_busy_window_refuses_says_why_in_view(cx, (18, 461., 490.)).await;
}

#[gpui::test]
async fn a_send_a_busy_window_refuses_says_why_in_view_at_13_pt_in_a_wide_window(
    cx: &mut TestAppContext,
) {
    assert_a_send_a_busy_window_refuses_says_why_in_view(cx, (13, 1480., 973.)).await;
}

/// Escape while a send is in flight says why in view, at `at`: the panel stays open, the
/// refusal answers on the panel's top line, and the body brings that line into view whole
/// with focus on it, its ring whole, read from the line as focus comes to it. Refused
/// again with focus on the line already, where nothing moves for a screen reader to
/// follow, the window's alert says it. The send then ends in its own failure, on the same
/// line, which keeps focus. The refusal once answered above the body's top, and Escape
/// seemed to do nothing.
async fn assert_escape_during_a_send_says_why_in_view(cx: &mut TestAppContext, at: (u8, f32, f32)) {
    use crate::copy_feedback::tests::alerted;
    use crate::tags::tests::draw;
    const SAID: &str = "A GitHub action is in progress for this captured destination. Wait for the result, or choose Cancel and inspect GitHub before resubmitting.";
    let name = format!("Escape at {} pt in {} × {}", at.0, at.1, at.2);
    let (_fixture, app, panel, script, cx) = creation_panel(cx, Vec::new(), "feature");
    crate::focus_ring::sweep::prepare(&app, cx);
    let (_, status, failed) = FAILED_CREATIONS[0];
    open_creation(&app, at, cx).await;
    let send = review_failing_creation(&app, &panel, &script, status, cx).await;
    cx.update(|window, cx| {
        window.activate_window();
        send.focus(window, cx)
    });
    draw(cx);
    let sending = app.read_with(cx, |app, _| app.operations.hold());
    press_return(cx);
    draw(cx);
    assert!(
        panel.read_with(cx, |panel, _| panel.pending),
        "{name}: sent"
    );
    let refused = |cx: &mut VisualTestContext, when: &str| {
        assert!(
            cx.update(|window, cx| window.has_active_dialog(cx)),
            "{name}, {when}: the panel stays open"
        );
        panel.read_with(cx, |panel, _| {
            assert_eq!(panel.error.as_deref(), Some(SAID), "{name}, {when}");
            assert!(panel.pending && panel.create, "{name}, {when}");
        });
        let (wrong, _) = failure_shown(SAID, &format!("{name}, {when}"), cx);
        assert!(wrong.is_empty(), "{wrong:#?}");
    };
    cx.simulate_keystrokes("escape");
    draw(cx);
    draw(cx);
    refused(cx, "refused");
    assert_eq!(
        alerted(cx),
        None,
        "{name}: the refusal is read from the line that took focus"
    );
    cx.simulate_keystrokes("escape");
    draw(cx);
    draw(cx);
    refused(cx, "refused again");
    assert_eq!(
        alerted(cx).map(|(_, text)| text).as_deref(),
        Some(SAID),
        "{name}: refused again with focus on the line already, the alert says it"
    );
    drop(sending);
    app.read_with(cx, |app, _| app.operations.drain());
    settle_panel(&app, cx).await;
    draw(cx);
    draw(cx);
    panel.read_with(cx, |panel, _| {
        assert_eq!(panel.error.as_deref(), Some(failed), "{name}");
        assert!(!panel.pending && panel.create, "{name}");
    });
    let (wrong, _) = failure_shown(failed, &format!("{name}, the send's own failure"), cx);
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert_eq!(script.asked("POST", "/pulls"), 1, "{name}: sent once");
    assert_eq!(script.requests.lock().unwrap().len(), 5, "{name}");
}

/// Send to GitHub pressed by Return on `send` with the request held in flight, then Escape
/// going down: the refusal answers on the panel's top line, which takes focus and is read
/// from there, so the window's alert says nothing. Returns the hold on the request;
/// Escape is still down.
fn escape_goes_down_during_the_send(
    app: &Entity<GitTurtle>,
    panel: &Entity<Panel>,
    send: &FocusHandle,
    cx: &mut VisualTestContext,
) -> crate::operations::Held {
    use crate::copy_feedback::tests::alerted;
    use crate::tags::tests::draw;
    cx.update(|window, cx| {
        window.activate_window();
        send.focus(window, cx)
    });
    draw(cx);
    let sending = app.read_with(cx, |app, _| app.operations.hold());
    press_return(cx);
    draw(cx);
    assert!(panel.read_with(cx, |panel, _| panel.pending), "sent");
    key_goes_down(cx, "escape", false);
    draw(cx);
    draw(cx);
    assert_eq!(
        panel
            .read_with(cx, |panel, _| panel.error.clone())
            .as_deref(),
        Some(SEND_IN_FLIGHT),
        "Escape is refused while the send is in flight"
    );
    assert!(on_failure_stop(panel, cx), "the refusal's line takes focus");
    assert_eq!(alerted(cx), None, "the refusal is read from its line");
    sending
}

/// Lets the send that `sending` holds land, and returns the frames of the body since its
/// answer, those drawn without the busy row: the landing's own, then four of the display's.
async fn frames_since_the_send_landed(
    app: &Entity<GitTurtle>,
    sending: crate::operations::Held,
    cx: &mut VisualTestContext,
) -> Vec<review::BodyFrame> {
    review::BODY_FRAMES.set(Some(Vec::new()));
    drop(sending);
    app.read_with(cx, |app, _| app.operations.drain());
    settle_panel(app, cx).await;
    for _ in 0..4 {
        crate::width_walk::frame(cx);
    }
    let landed: Vec<_> = review::BODY_FRAMES
        .take()
        .expect("watched")
        .into_iter()
        .filter(|frame| !frame.parts.iter().any(|(part, _)| part == "busy"))
        .collect();
    assert!(
        landed.len() > 4,
        "the landing draws a frame of the body by itself, before the display's four: {}",
        landed.len()
    );
    landed
}

/// One settled frame: every one of `frames` draws the body's view, the PR list's and each
/// part of the body where the first did, with the focus the first drew.
fn assert_one_settled_frame(frames: &[review::BodyFrame], name: &str) {
    let first = &frames[0];
    for (drawn, frame) in frames.iter().enumerate() {
        assert!(
            frame.view == first.view
                && frame.pulls == first.pulls
                && frame.parts == first.parts
                && frame.focused == first.focused,
            "{name}: frame {drawn} since the answer draws the body as the first did:\n\
             {frame:?}\nthe first:\n{first:?}"
        );
    }
}

/// What a review that landed after an Escape refusal leaves: its own notice alone on the
/// top line, said politely once, no failure's line under it, nothing alerted, and the
/// draft as it was written (`typed`).
fn assert_the_sent_review_stands_alone(
    panel: &Entity<Panel>,
    handed: Handed,
    typed: &str,
    cx: &mut VisualTestContext,
) {
    use crate::copy_feedback::tests::{alerted, announced};
    let notice = panel.read_with(cx, |panel, _| {
        assert_eq!(panel.error, None, "the refusal went with the send");
        assert!(!panel.pending && !panel.closed);
        panel.notice.clone().expect("the review's notice")
    });
    assert!(
        notice.contains("The local draft remains available"),
        "the review's own notice: {notice:?}"
    );
    assert!(
        cx.debug_bounds("github-error").is_none(),
        "no failure's line is drawn under the notice"
    );
    assert_eq!(
        alerted(cx),
        None,
        "nothing is alerted once the review has landed"
    );
    assert_eq!(
        announced(cx).map(|(_, said)| said),
        Some(notice),
        "the notice is said, politely"
    );
    assert_eq!(
        handed.text(panel, cx),
        typed,
        "the draft is as it was written"
    );
}

/// An Escape refusal does not outlive the send it refused during. Escape while a creation
/// is sent answers "…is in progress… Wait for the result…" on the top line, read from the
/// line as focus comes to it; the creation then lands, at 13 pt in a 461 × 490 window,
/// and the panel shows the notice that names the pull request and no failure's line, says
/// the notice once and alerts nothing, and the new row takes the focus the line held, in
/// one settled frame. The refusal's line once stayed under "Pull request #N created." and
/// was said again, as an alert, as the creation landed: it read as a send that had not
/// worked.
#[gpui::test]
async fn an_escape_refusal_goes_as_the_creation_it_refused_during_lands(cx: &mut TestAppContext) {
    use crate::copy_feedback::tests::{alerted, announced};
    use crate::tags::tests::draw;
    const NOTICE: &str = "Draft pull request #203 created.";
    let (_fixture, app, panel, script, cx) = creation_panel(cx, Vec::new(), "feature");
    let answer = made(true).to_string();
    let at = (13, 461., 490.);
    let send = review_creation(&app, &panel, &script, at, (201, &answer), false, cx).await;
    let sending = escape_goes_down_during_the_send(&app, &panel, &send, cx);
    key_comes_up(cx, "escape");
    draw(cx);
    let landed = frames_since_the_send_landed(&app, sending, cx).await;
    panel.read_with(cx, |panel, _| {
        assert_eq!(panel.error, None, "the refusal went with the send");
        assert_eq!(panel.notice.as_deref(), Some(NOTICE));
        assert!(!panel.pending && !panel.create && !panel.closed);
    });
    assert!(
        cx.debug_bounds("github-error").is_none(),
        "no failure's line is drawn under the notice"
    );
    whole_in_body(cx, "github-notice", "the creation's notice");
    assert_eq!(
        alerted(cx),
        None,
        "nothing is alerted once the creation has landed"
    );
    assert_eq!(
        announced(cx).map(|(_, said)| said).as_deref(),
        Some(NOTICE),
        "the notice is said, politely"
    );
    let row = panel
        .read_with(cx, |panel, _| {
            panel.review.buttons.kept(("github-pr", 203_u64))
        })
        .expect("the new row");
    assert_eq!(
        landed[0].focused.as_ref(),
        Some(&row),
        "the first frame since the answer draws the new row with focus"
    );
    assert_one_settled_frame(&landed, "a creation after an Escape refusal");
    assert_eq!(script.asked("POST", "/pulls"), 1, "sent once");
}

/// The same for a review, where the person has gone back to the draft meanwhile: the
/// refusal's line goes as the review lands, the review's notice stands alone, nothing is
/// alerted, and focus stays in the review body, where the person put it, in one settled
/// frame.
#[gpui::test]
async fn an_escape_refusal_goes_as_the_review_it_refused_during_lands(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let handed = Handed::Wrote(Composed::Review, true);
    let (_fixture, app, panel, cx) = handing_panel(cx, handed).await;
    let field = handed.focus(&panel, cx);
    let typed = handed.text(&panel, cx);
    let send = cx.update(|window, cx| window.focused(cx).expect("Send to GitHub"));
    let sending = escape_goes_down_during_the_send(&app, &panel, &send, cx);
    key_comes_up(cx, "escape");
    draw(cx);
    // Back to the draft, as a click in it brings focus there.
    cx.update(|window, cx| field.focus(window, cx));
    draw(cx);
    assert!(
        cx.debug_bounds("github-error").is_some() && field_holds(&field, cx),
        "the refusal's line stands while the review is sent, focus back in the draft"
    );
    let landed = frames_since_the_send_landed(&app, sending, cx).await;
    assert_the_sent_review_stands_alone(&panel, handed, &typed, cx);
    assert_eq!(
        landed[0].focused.as_ref(),
        Some(&field),
        "focus stays in the review body"
    );
    assert_one_settled_frame(&landed, "a review after an Escape refusal");
}

/// The refusal's line holds focus as it goes with the review it refused during, at 13 pt
/// in a 461 × 490 window: the first frame since the answer draws the body with focus in
/// the review body, the content the panel shows, and no later frame moves the body or the
/// focus; a Space pressed on the line and still down as the review lands types nothing
/// there until it has come up, and then types once. Focus once stayed on the line no frame
/// drew until the panel's guard moved it a frame later, with nothing held, and the Space's
/// next repeat typed into the draft just sent.
#[gpui::test]
async fn focus_on_an_escape_refusals_line_goes_to_the_review_body_as_the_review_lands(
    cx: &mut TestAppContext,
) {
    use crate::tags::tests::draw;
    let handed = Handed::Wrote(Composed::Review, true);
    let (_fixture, app, panel, cx) = handing_panel(cx, handed).await;
    let field = handed.focus(&panel, cx);
    let typed = handed.text(&panel, cx);
    let send = cx.update(|window, cx| window.focused(cx).expect("Send to GitHub"));
    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
    cx.update(|window, _| {
        assert_eq!(window.scale_factor(), 2., "the test window's scale");
        assert_eq!(window.viewport_size(), size(px(461.), px(490.)));
    });
    let sending = escape_goes_down_during_the_send(&app, &panel, &send, cx);
    key_comes_up(cx, "escape");
    draw(cx);
    x11_key_down(cx, "space");
    draw(cx);
    assert!(
        on_failure_stop(&panel, cx) && panel.read_with(cx, |panel, _| panel.pending),
        "Space on the refusal's line presses nothing"
    );
    let landed = frames_since_the_send_landed(&app, sending, cx).await;
    assert_the_sent_review_stands_alone(&panel, handed, &typed, cx);
    assert_eq!(
        landed[0].focused.as_ref(),
        Some(&field),
        "the first frame since the answer draws focus in the review body"
    );
    assert_one_settled_frame(&landed, "focus on the refusal's line as the review lands");
    for split in [false, true, false, true] {
        if split {
            x11_split_repeat(cx, "space");
        } else {
            x11_key_down(cx, "space");
            draw(cx);
        }
        assert_eq!(
            handed.text(&panel, cx),
            typed,
            "the Space still down types nothing into the review body"
        );
    }
    key_comes_up(cx, "space");
    draw(cx);
    x11_key_down(cx, "space");
    key_comes_up(cx, "space");
    draw(cx);
    assert_eq!(
        handed.text(&panel, cx).len(),
        typed.len() + 1,
        "a fresh Space types once"
    );
}

/// Escape still held as the review it was refused during lands closes nothing and types
/// nothing: its repeats, marked held as Wayland and macOS mark them and as X11 hands them
/// on, in one batch and in two, leave the panel open on the review's notice with focus in
/// the review body and the draft as it was; once it has come up, a fresh Escape closes
/// the panel. The refusal said to wait for the result, and the next repeat of the same
/// press closed the panel on it.
#[gpui::test]
async fn escape_held_as_the_review_it_was_refused_during_lands_closes_nothing(
    cx: &mut TestAppContext,
) {
    use crate::tags::tests::draw;
    let handed = Handed::Wrote(Composed::Review, true);
    let (_fixture, app, panel, cx) = handing_panel(cx, handed).await;
    let field = handed.focus(&panel, cx);
    let typed = handed.text(&panel, cx);
    let send = cx.update(|window, cx| window.focused(cx).expect("Send to GitHub"));
    let sending = escape_goes_down_during_the_send(&app, &panel, &send, cx);
    let landed = frames_since_the_send_landed(&app, sending, cx).await;
    assert_eq!(
        landed[0].focused.as_ref(),
        Some(&field),
        "the first frame since the answer draws focus in the review body"
    );
    let open = |cx: &mut VisualTestContext, when: &str| {
        assert!(
            cx.update(|window, cx| window.has_active_dialog(cx)),
            "{when}: the panel stays open"
        );
        assert_the_sent_review_stands_alone(&panel, handed, &typed, cx);
        assert!(field_holds(&field, cx), "{when}: focus stays in the draft");
    };
    open(cx, "as the review lands");
    key_goes_down(cx, "escape", true);
    draw(cx);
    open(cx, "a repeat marked held");
    key_goes_down(cx, "escape", false);
    draw(cx);
    open(cx, "an X11 repeat in one batch");
    x11_repeat(cx, "escape");
    open(cx, "an X11 repeat in two batches");
    key_comes_up(cx, "escape");
    draw(cx);
    open(cx, "come up");
    key_goes_down(cx, "escape", false);
    draw(cx);
    assert!(
        !cx.update(|window, cx| window.has_active_dialog(cx))
            && panel.read_with(cx, |panel, _| panel.closed),
        "a fresh Escape closes the panel"
    );
}

/// An Escape refusal gives way to the failure of the send it refused during, at 13 pt in
/// a 461 × 490 window: the top line then reads that failure alone, in one settled frame,
/// focus staying on the line, which is said once, by the window's alert, since focus
/// moved nowhere for a screen reader to follow; the creation was sent once. Escape, still
/// held as the send fails, closes nothing at its repeats, so the failure stays to be
/// read, and a fresh Escape closes the panel.
#[gpui::test]
async fn an_escape_refusal_gives_way_to_the_failure_of_the_send_it_refused_during(
    cx: &mut TestAppContext,
) {
    use crate::copy_feedback::tests::alerted;
    use crate::tags::tests::draw;
    let (_fixture, app, panel, script, cx) = creation_panel(cx, Vec::new(), "feature");
    crate::focus_ring::sweep::prepare(&app, cx);
    let (_, status, failed) = FAILED_CREATIONS[0];
    open_creation(&app, (13, 461., 490.), cx).await;
    let send = review_failing_creation(&app, &panel, &script, status, cx).await;
    let sending = escape_goes_down_during_the_send(&app, &panel, &send, cx);
    let landed = frames_since_the_send_landed(&app, sending, cx).await;
    let stands = |cx: &mut VisualTestContext, when: &str| {
        assert!(
            cx.update(|window, cx| window.has_active_dialog(cx)),
            "{when}: the panel stays open"
        );
        panel.read_with(cx, |panel, _| {
            assert_eq!(panel.error.as_deref(), Some(failed), "{when}");
            assert!(!panel.pending && panel.create && !panel.closed, "{when}");
        });
        let (wrong, _) = failure_shown(failed, when, cx);
        assert!(wrong.is_empty(), "{wrong:#?}");
        assert!(
            on_failure_stop(&panel, cx),
            "{when}: focus stays on the line"
        );
    };
    stands(cx, "as the send fails");
    let line = panel.read_with(cx, |panel, _| panel.review.failure_focus.clone());
    assert_eq!(
        landed[0].focused.as_ref(),
        Some(&line),
        "the first frame since the answer draws the failure's line with focus"
    );
    assert_one_settled_frame(&landed, "a failure after an Escape refusal");
    let said = alerted(cx).expect("the failure is alerted, focus being on its line already");
    assert_eq!(said.1, failed, "the alert says the failure");
    key_goes_down(cx, "escape", true);
    draw(cx);
    stands(cx, "a repeat marked held");
    key_goes_down(cx, "escape", false);
    draw(cx);
    stands(cx, "an X11 repeat in one batch");
    x11_repeat(cx, "escape");
    stands(cx, "an X11 repeat in two batches");
    assert_eq!(
        alerted(cx).map(|(id, _)| id),
        Some(said.0),
        "the failure is said once: no later frame draws another alert"
    );
    key_comes_up(cx, "escape");
    draw(cx);
    key_goes_down(cx, "escape", false);
    draw(cx);
    assert!(
        !cx.update(|window, cx| window.has_active_dialog(cx))
            && panel.read_with(cx, |panel, _| panel.closed),
        "a fresh Escape closes the panel"
    );
    assert_eq!(script.asked("POST", "/pulls"), 1, "sent once");
}

#[gpui::test]
async fn escape_during_a_send_says_why_in_view_at_13_pt_in_a_half_tile(cx: &mut TestAppContext) {
    assert_escape_during_a_send_says_why_in_view(cx, (13, 461., 490.)).await;
}

#[gpui::test]
async fn escape_during_a_send_says_why_in_view_at_18_pt_in_a_half_tile(cx: &mut TestAppContext) {
    assert_escape_during_a_send_says_why_in_view(cx, (18, 461., 490.)).await;
}

#[gpui::test]
async fn escape_during_a_send_says_why_in_view_at_13_pt_in_a_wide_window(cx: &mut TestAppContext) {
    assert_escape_during_a_send_says_why_in_view(cx, (13, 1480., 973.)).await;
}

/// A failure's line taller than the body's view can hold with its room shows from its top
/// with focus, at 18 pt in a 461 × 300 window: the stop's top edge and its first lines are
/// in the view's upper half, where the ring's top is drawn, and the rest is reached by
/// scrolling. It lands in one frame too: every frame since the answer draws the body's
/// view and its parts where the first did, where the line's own reveal, which keeps a
/// ring's room and not a line's, once moved it again in a later frame.
#[gpui::test]
async fn a_failure_taller_than_the_view_shows_from_its_top_with_focus_at_18_pt(
    cx: &mut TestAppContext,
) {
    use crate::tags::tests::draw;
    let (_fixture, app, panel, script, cx) = creation_panel(cx, Vec::new(), "feature");
    crate::focus_ring::sweep::prepare(&app, cx);
    let (kind, status, said) = FAILED_CREATIONS[2];
    open_creation(&app, (18, 461., 300.), cx).await;
    let send = review_failing_creation(&app, &panel, &script, status, cx).await;
    cx.update(|window, cx| send.focus(window, cx));
    draw(cx);
    let sending = app.read_with(cx, |app, _| app.operations.hold());
    press_return(cx);
    draw(cx);
    assert!(panel.read_with(cx, |panel, _| panel.pending), "sent");
    review::BODY_FRAMES.set(Some(Vec::new()));
    drop(sending);
    app.read_with(cx, |app, _| app.operations.drain());
    settle_panel(&app, cx).await;
    for _ in 0..4 {
        crate::width_walk::frame(cx);
    }
    let drawn = review::BODY_FRAMES.take().expect("watched");
    let landed: Vec<_> = drawn
        .iter()
        .filter(|frame| !frame.parts.iter().any(|(part, _)| part == "busy"))
        .collect();
    assert!(
        landed.len() > 4
            && landed
                .iter()
                .all(|frame| frame.view == landed[0].view && frame.parts == landed[0].parts),
        "the {} frames since the answer draw the body in one place: the line at {:?}",
        landed.len(),
        landed
            .iter()
            .map(|frame| frame.parts.iter().find(|(part, _)| part == "failure"))
            .collect::<Vec<_>>()
    );
    draw(cx);
    assert_eq!(
        panel
            .read_with(cx, |panel, _| panel.error.clone())
            .as_deref(),
        Some(said),
        "{kind}"
    );
    let body = cx.debug_bounds("github-panel").expect("the body");
    let line = cx.debug_bounds("github-error").expect("the failure's line");
    let stop = cx
        .debug_bounds("github-part-failure")
        .expect("the failure's line is a stop");
    let room = cx.update(|window, cx| review::reveal_room(window, cx));
    assert!(
        stop.size.height + room * 2. > body.size.height,
        "the line {stop:?} with its room is taller than the view {body:?} can hold"
    );
    assert!(
        stop.top() >= body.top() && line.top() >= body.top() && stop.top() < body.center().y,
        "the line {stop:?} shows from its top in the view {body:?}"
    );
    let rings = rings_on(cx, stop);
    assert!(
        matches!(rings[..], [ring] if ring.drawn && ring.width == px(1.)),
        "the line holds focus, its ring drawn on its own edge {stop:?}: {rings:?}"
    );
    assert_eq!(script.requests.lock().unwrap().len(), 5, "nothing follows");
}

/// A creation lands in one frame, at `interface` pt in a 461 × 490 window: the first frame
/// the body draws once the creation's answer is in shows the new row whole, with its
/// ring's room, in its list and in the body's view, the row holding focus, and every
/// frame after it draws the body's view, the list's and each part of the body where that
/// first frame did, so neither the notice above the row nor the row moves again; the
/// last frame draws the notice whole above the row and the row's ring whole. The notice
/// once came to the body's top four frames after the row, about 50 ms later, and at 18 pt
/// stood 33 px above the body's top until then.
async fn assert_a_creation_lands_in_one_frame(cx: &mut TestAppContext, interface: u8) {
    use crate::tags::tests::draw;
    let name = format!("{interface} pt in 461 × 490");
    let rows = vec![
        listed_pull(7, "fixture:other", "main"),
        listed_pull(6, "fixture:older", "main"),
    ];
    let (_fixture, app, panel, script, cx) = creation_panel(cx, rows, "feature");
    crate::focus_ring::sweep::prepare(&app, cx);
    let answer = (201, made(false).to_string());
    let at = (interface, 461., 490.);
    let send = review_creation(&app, &panel, &script, at, (answer.0, &answer.1), false, cx).await;
    cx.update(|window, cx| send.focus(window, cx));
    draw(cx);
    let sending = app.read_with(cx, |app, _| app.operations.hold());
    press_return(cx);
    draw(cx);
    assert!(
        panel.read_with(cx, |panel, _| panel.pending),
        "{name}: sent"
    );

    // The window's frames, one for each layout of the repository page under the panel.
    let window_frames = || {
        crate::in_frame::probe::take()
            .iter()
            .filter(|frame| frame.region == "repository-columns")
            .count()
    };
    crate::in_frame::probe::watch();
    review::BODY_FRAMES.set(Some(Vec::new()));
    drop(sending);
    app.read_with(cx, |app, _| app.operations.drain());
    settle_panel(&app, cx).await;
    let asked = window_frames();
    for _ in 0..4 {
        crate::width_walk::frame(cx);
    }
    let later = window_frames();
    crate::in_frame::probe::stop();
    let drawn = review::BODY_FRAMES.take().expect("watched");
    assert_eq!(
        panel
            .read_with(cx, |panel, _| panel.notice.clone())
            .as_deref(),
        Some("Pull request #203 created."),
        "{name}"
    );
    let landed: Vec<_> = drawn
        .iter()
        .filter(|frame| frame.parts.iter().any(|(part, _)| part == "pr-203"))
        .collect();
    assert!(
        asked >= 1 && later == 4 && landed.len() > later,
        "{name}: the landing drew {asked} frames of the window by itself and the display \
         {later} more, {} of them the body's with the row",
        landed.len()
    );
    // One settled frame: every frame with the row draws the body's view, the list's and
    // each part where the first of them did.
    let mut settled: Vec<&review::BodyFrame> = Vec::new();
    for frame in landed.iter().copied() {
        let seen = |seen: &&review::BodyFrame| {
            seen.view == frame.view && seen.pulls == frame.pulls && seen.parts == frame.parts
        };
        if !settled.iter().any(seen) {
            settled.push(frame);
        }
    }
    assert_eq!(
        settled.len(),
        1,
        "{name}: the {} frames with the row, {asked} of the window's drawn by the landing \
         itself, draw it in one place: its title at {:?}",
        landed.len(),
        settled
            .iter()
            .map(|frame| frame.parts.iter().find(|(part, _)| part == "pr-203"))
            .collect::<Vec<_>>()
    );
    let row = panel
        .read_with(cx, |panel, _| {
            panel.review.buttons.kept(("github-pr", 203u64))
        })
        .expect("the row's title");
    let room = cx.update(|_, cx| appearance::button_ring_room(cx));
    let first = landed[0];
    let part = |frame: &review::BodyFrame| {
        frame
            .parts
            .iter()
            .find(|(part, _)| part == "pr-203")
            .map(|(_, bounds)| *bounds)
            .expect("the row")
    };
    assert_eq!(
        first.focused.as_ref(),
        Some(&row),
        "{name}: the row's focus"
    );
    assert!(
        revealed_whole(part(first), first.view, room)
            && revealed_whole(part(first), first.pulls, room),
        "{name}: the first frame draws the row {:?} whole in the body {:?} and the list {:?}",
        part(first),
        first.view,
        first.pulls
    );
    let notice = whole_in_body(cx, "github-notice", &name);
    let card = whole_in_body(cx, "github-pr-card-203", &name);
    let title = whole_in_body(cx, "github-pr-203", &name);
    assert!(
        card.top() >= notice.bottom(),
        "{name}: the row {card:?} below the notice {notice:?}"
    );
    assert_ringed_whole(cx, title, &name);
    assert_eq!(script.requests.lock().unwrap().len(), 5, "{name}");
}

#[gpui::test]
async fn a_creation_lands_in_one_frame_at_13_pt_in_a_half_tile(cx: &mut TestAppContext) {
    assert_a_creation_lands_in_one_frame(cx, 13).await;
}

#[gpui::test]
async fn a_creation_lands_in_one_frame_at_18_pt_in_a_half_tile(cx: &mut TestAppContext) {
    assert_a_creation_lands_in_one_frame(cx, 18).await;
}

#[gpui::test]
async fn inspecting_pr_and_closing_panel_does_not_save_empty_review_draft(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = repository_window(cx);
    let panel = cx.update(|window, cx| {
        let repo = app.read(cx).repository.clone().unwrap();
        cx.new(|cx| Panel::new(app.downgrade(), repo, "main".into(), window, cx))
    });
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel
                .destination
                .update(cx, |input, cx| input.set_value("fixture/repo", window, cx));
            panel.pull = Some(PullRequest {
                number: 42,
                node_id: None,
                html_url: None,
                title: "Clean PR".into(),
                body: Some("A very long single-line description without hard line breaks.".into()),
                draft: false,
                state: "open".into(),
                user: github::User {
                    login: "octocat".into(),
                },
                labels: Vec::new(),
                requested_reviewers: Vec::new(),
                created_at: None,
                updated_at: None,
                merged_at: None,
                head: github::Revision {
                    branch: "feature".into(),
                    sha: "1111111111111111111111111111111111111111".into(),
                    label: "fixture:feature".into(),
                },
                base: github::Revision {
                    branch: "main".into(),
                    sha: "2222222222222222222222222222222222222222".into(),
                    label: "fixture:main".into(),
                },
            });
            panel.description = Some(text::wrapped_editor(
                "A very long single-line description without hard line breaks.",
                "markdown",
                window,
                cx,
            ));
            panel.review.show_list = false;
            // Closing without drafting any review text/comments/event must not queue a draft.
            assert!(panel.draft_to_save(cx).is_none());
            assert!(panel.saved.is_empty());
        });
    });
}

#[cfg(target_os = "linux")]
#[test]
fn linux_passwordless_keyring_note_wording_and_file_detection() {
    assert!(!misnames_the_linux_store(LINUX_PLAINTEXT_KEYRING_NOTE));

    let dir = tempfile::tempdir().unwrap();
    let plain = dir.path().join("Default_keyring.keyring");
    std::fs::write(&plain, "[keyring]\ndisplay-name=Default keyring\n").unwrap();
    assert!(is_passwordless_gnome_keyring_file(&plain));

    let encrypted = dir.path().join("Encrypted.keyring");
    std::fs::write(&encrypted, b"GnomeKeyring\n\r\0\n\x00\x00").unwrap();
    assert!(!is_passwordless_gnome_keyring_file(&encrypted));

    let subdir = dir.path().join("not-a-file");
    std::fs::create_dir(&subdir).unwrap();
    assert!(!is_passwordless_gnome_keyring_file(&subdir));
    assert!(!is_passwordless_gnome_keyring_file(
        &dir.path().join("missing.keyring")
    ));

    let link = dir.path().join("link.keyring");
    std::os::unix::fs::symlink(&plain, &link).unwrap();
    assert!(!is_passwordless_gnome_keyring_file(&link));
}

#[cfg(target_os = "linux")]
#[gpui::test]
async fn linux_primary_selection_copies_non_masked_and_middle_click_pastes(
    cx: &mut TestAppContext,
) {
    use gpui_kit::{
        Modifiers, MouseButton, ParentElement as _, Render, Styled as _,
        component::input::{Input, InputState},
        div, point, px,
    };

    struct PrimarySelectionHarness {
        plain: Entity<InputState>,
        secret: Entity<InputState>,
        target: Entity<InputState>,
    }

    impl Render for PrimarySelectionHarness {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .p(px(12.0))
                .child(
                    div()
                        .debug_selector(|| "plain-wrap".into())
                        .w(px(220.0))
                        .child(Input::new(&self.plain)),
                )
                .child(
                    div()
                        .debug_selector(|| "secret-wrap".into())
                        .w(px(220.0))
                        .child(Input::new(&self.secret)),
                )
                .child(
                    div()
                        .debug_selector(|| "target-wrap".into())
                        .w(px(220.0))
                        .child(Input::new(&self.target)),
                )
        }
    }

    crate::views::tests::init_app(cx);
    let harness: Rc<RefCell<Option<Entity<PrimarySelectionHarness>>>> = Default::default();
    let captured = harness.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let view = cx.new(|cx| PrimarySelectionHarness {
            plain: cx.new(|cx| InputState::new(window, cx).default_value("selected_token")),
            secret: cx.new(|cx| {
                InputState::new(window, cx)
                    .masked(true)
                    .default_value("super_secret_pw")
            }),
            target: cx.new(|cx| InputState::new(window, cx)),
        });
        *captured.borrow_mut() = Some(view.clone());
        Root::new(view, window, cx)
    });
    cx.run_until_parked();
    let view = harness.borrow().as_ref().unwrap().clone();

    let plain_bounds = cx
        .debug_bounds("plain-wrap")
        .expect("plain input bounds should be laid out");
    let secret_bounds = cx
        .debug_bounds("secret-wrap")
        .expect("secret input bounds should be laid out");
    let target_bounds = cx
        .debug_bounds("target-wrap")
        .expect("target input bounds should be laid out");

    // Drag-select plain input and release left mouse button -> writes PRIMARY selection.
    let plain_left = point(plain_bounds.origin.x + px(14.0), plain_bounds.center().y);
    let plain_right = point(
        plain_bounds.origin.x + plain_bounds.size.width - px(14.0),
        plain_bounds.center().y,
    );
    cx.simulate_mouse_down(plain_left, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(plain_right, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(plain_right, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    let plain_selected =
        cx.update(|_, cx| view.read(cx).plain.read(cx).selected_text().to_string());
    assert!(
        !plain_selected.is_empty(),
        "drag across plain input should select text"
    );
    let primary_text = cx.update(|_, cx| cx.read_from_primary().and_then(|item| item.text()));
    assert_eq!(primary_text.as_deref(), Some(plain_selected.as_str()));

    // Drag-select masked input -> PRIMARY must NEVER receive the secret password.
    let secret_left = point(secret_bounds.origin.x + px(14.0), secret_bounds.center().y);
    let secret_right = point(
        secret_bounds.origin.x + secret_bounds.size.width - px(14.0),
        secret_bounds.center().y,
    );
    cx.simulate_mouse_down(secret_left, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(secret_right, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(secret_right, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    let primary_after_secret =
        cx.update(|_, cx| cx.read_from_primary().and_then(|item| item.text()));
    assert_eq!(
        primary_after_secret.as_deref(),
        Some(plain_selected.as_str()),
        "masked inputs must never overwrite PRIMARY selection"
    );

    // Middle-click inside editable target input -> pastes PRIMARY selection.
    let target_pt = target_bounds.center();
    cx.simulate_mouse_down(target_pt, MouseButton::Middle, Modifiers::none());
    cx.simulate_mouse_up(target_pt, MouseButton::Middle, Modifiers::none());
    cx.run_until_parked();
    let target_value = cx.update(|_, cx| view.read(cx).target.read(cx).value().to_string());
    assert_eq!(target_value, plain_selected);
}

#[cfg(target_os = "linux")]
#[gpui::test]
async fn linux_plaintext_keyring_note_dismisses_persists_and_restores_focus(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, cx) = repository_window(cx);
    let panel = closed_panel(&app, cx);
    open_panel(&app, cx).await;
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.review.connection_open = true;
            panel.plaintext_keyring_note = true;
            cx.notify();
        });
        window.refresh();
    });
    cx.run_until_parked();

    assert!(
        cx.debug_bounds("github-plaintext-keyring-note").is_some(),
        "keyring note should render when connection pane is expanded"
    );
    let dismiss_bounds = cx
        .debug_bounds("github-plaintext-keyring-dismiss")
        .expect("dismiss button should be rendered");
    cx.simulate_click(dismiss_bounds.center(), gpui_kit::Modifiers::none());
    cx.run_until_parked();

    assert!(
        cx.debug_bounds("github-plaintext-keyring-note").is_none(),
        "keyring note should disappear after dismissal"
    );
    let (dismissed, note_flag, connection_focused) = cx.update(|window, cx| {
        (
            app.read(cx).settings.linux_plaintext_keyring_note_dismissed,
            panel.read(cx).plaintext_keyring_note,
            panel.read(cx).review.connection_focus.is_focused(window),
        )
    });
    assert!(dismissed, "dismissal must persist to AppSettings");
    assert!(!note_flag);
    assert!(
        connection_focused,
        "dismissing the keyring note must return focus to connection_focus"
    );
}
