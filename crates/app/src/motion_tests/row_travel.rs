use super::super::*;
use super::helpers::*;
use crate::views::tests::draw;
use crate::views::tests::fixture_git;
use core::prelude::v1::test;

fn settle_frame(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
    cx.executor().run_until_parked();
}

/// `actual` is `expected` to within the device pixel a row's origin
/// snaps to while it travels.
fn assert_near(at: &str, actual: Pixels, expected: Pixels) {
    assert!(
        (actual - expected).abs() < px(0.5),
        "{at}: {actual:?}, expected {expected:?}"
    );
}

/// Staging notes.txt moves its row from the foot of Unstaged to the foot
/// of Staged. Its first frame draws it where the user left it, though
/// the write's feedback may have moved the list; every other row is
/// already in its new place. Halfway through the 150 ms it has covered
/// the ease-out's 87.5%; a frame before the end it lies on its slot; and
/// at 150 ms it is drawn in the list itself, in exactly the slot below
/// beta, with no flight left. Unstaging alpha then sends its row the
/// other way, from the top of Staged to the foot of Unstaged.
#[gpui::test]
async fn a_staged_row_travels_to_its_new_place(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working(cx, false).await;
    let notes = row(cx, 4);
    toggle(&app, cx, 4).await;
    assert_eq!(flying(&app, cx), Some(3));
    draw(cx);
    // The list's layout is final: beta and the Unstaged heading keep
    // their slots, and the row is drawn where it stood, about to rise.
    let beta = row(cx, 2);
    let (height, slot) = (beta.size.height, beta.bottom());
    assert_near("the heading", row(cx, 4).top(), slot + height);
    let start = row(cx, 3);
    assert_slot(
        "the first frame",
        start,
        Bounds::new(point(beta.left(), notes.top()), beta.size),
    );
    assert_ne!(start.top(), slot);
    advance(cx, 75);
    assert_near(
        "halfway",
        row(cx, 3).top(),
        notes.top() + (slot - notes.top()) * ease_out(0.5),
    );
    // A drawn flight asks for the next frame.
    assert!(cx.update(|window, cx| window.simulate_next_frame(cx)) > 0);
    advance(cx, 74);
    assert_eq!(flying(&app, cx), Some(3));
    let landed = Bounds::new(point(beta.left(), slot), beta.size);
    let late = row(cx, 3);
    assert_near("a frame before the end", late.top(), slot);
    assert_slot("a frame before the end", late, landed);
    advance(cx, 1);
    assert_eq!(flying(&app, cx), None);
    assert_slot("landed", row(cx, 3), landed);
    // Landed, it asks for none.
    assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);

    // [Staged 3, alpha, beta, notes, Unstaged 0]: alpha leaves Staged
    // for the foot of Unstaged, three rows below.
    let alpha = row(cx, 1);
    toggle(&app, cx, 1).await;
    assert_eq!(flying(&app, cx), Some(4));
    draw(cx);
    // [Staged 2, beta, notes, Unstaged 1, alpha]
    let slot = row(cx, 3).bottom();
    assert_near("alpha's first frame", row(cx, 4).top(), alpha.top());
    advance(cx, 75);
    assert_near(
        "alpha halfway",
        row(cx, 4).top(),
        alpha.top() + (slot - alpha.top()) * ease_out(0.5),
    );
    advance(cx, 75);
    assert_eq!(flying(&app, cx), None);
    assert_slot(
        "alpha landed",
        row(cx, 4),
        Bounds::new(point(alpha.left(), slot), alpha.size),
    );
}

/// The travelling copy of a row in flight is no Tab stop: Tab from the
/// list through the window's stops while notes.txt's row travels to
/// Staged, halfway through its flight, where the copy shows most of its
/// height between beta's row and the Unstaged heading, never focuses
/// inside the copy: focus in the list is on the list itself or on a
/// handle the list keeps for its rows' controls, no ring is drawn inside
/// the copy's bounds, and focus never rests on nothing. The copy's
/// Stage, keeping the kit's own handle, was a stop, which took focus and
/// lost it as the row landed.
#[gpui::test]
async fn tab_during_a_flight_never_focuses_inside_the_travelling_row(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working(cx, false).await;
    cx.update(|_, cx| crate::appearance::ThemeChoice::Midnight.apply(None, cx));
    draw(cx);
    // [Staged 2, alpha, beta, Unstaged 1, notes]: notes.txt's Stage, the
    // write held across the press so the press is seen to start it.
    let stage = cx
        .debug_bounds("working-stage-4")
        .expect("notes.txt's Stage");
    let held = app.read_with(cx, |app, _| app.operations.hold());
    cx.simulate_click(stage.center(), Modifiers::default());
    let started = app.read_with(cx, |app, _| app.operation_busy.is_some());
    drop(held);
    assert!(started, "the press starts the write");
    let write = app
        .update(cx, |app, _| app.operation_task.take())
        .expect("the write");
    write.await;
    rows_arrived(&app, cx).await;
    draw(cx);
    // [Staged 3, alpha, beta, notes, Unstaged 0]: notes.txt travels to
    // row 3 on the test clock, which stands still below once the copy
    // has come halfway. In its first frame it lay wholly beneath the
    // Unstaged heading, which took its place, and drew nothing.
    assert_eq!(flying(&app, cx), Some(3));
    advance(cx, 75);
    let beta = row(cx, 2);
    let copy = row(cx, 3);
    let scale = cx.update(|window, _| window.scale_factor());
    assert!(
        row_shown(cx, copy) > 0.8 * f32::from(copy.size.height) * scale
            && copy.top() >= beta.bottom() - px(0.5),
        "halfway, the copy {copy:?} shows most of its height below beta {beta:?}: {}",
        row_shown(cx, copy)
    );
    let accent: Hsla = cx.read(|cx| rgb(crate::appearance::palette(cx).accent).into());
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            window.focus(&app.file_focus, cx);
            app.focus_ring.mark(window);
        })
    });
    draw(cx);
    let mut failures = Vec::new();
    for step in 1..=16 {
        cx.simulate_keystrokes("tab");
        settle_frame(cx);
        assert_eq!(
            flying(&app, cx),
            Some(3),
            "Tab {step}: the row still travels"
        );
        let copy = row(cx, 3);
        // Its control's ring, 2 px outside it, lies within 4 px of it.
        let inside = Bounds::from_corners(
            point(copy.left() - px(4.), copy.top() - px(4.)),
            point(copy.right() + px(4.), copy.bottom() + px(4.)),
        );
        let (in_list, kept) = cx.update(|window, cx| {
            let app = app.read(cx);
            (
                app.file_focus.contains_focused(window, cx),
                app.file_focus.is_focused(window) || app.row_control_focused(window, cx),
            )
        });
        if in_list && !kept {
            failures.push(format!(
                "Tab {step}: focus inside the travelling row, on a handle the list keeps for none of its rows"
            ));
        }
        let rings = crate::focus_ring::painted_outlines(cx, accent);
        if rings.is_empty() {
            failures.push(format!("Tab {step}: no ring"));
        }
        for ring in rings {
            if inside.contains(&ring.bounds.origin) && inside.contains(&ring.bounds.bottom_right())
            {
                failures.push(format!(
                    "Tab {step}: a ring {:?} inside the travelling row {copy:?}",
                    ring.bounds
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// The row landing from a flight draws an empty slot, so its control is
/// left out of the list's stops: selected, Tab from the list passes over
/// it to the first heading; reached by an arrow from another row's
/// control, focus returns to the list rather than rest on the control no
/// frame draws.
#[gpui::test]
async fn a_row_landing_from_a_flight_takes_no_stop(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working(cx, false).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    cx.update(|_, cx| crate::shortcuts::bind_keys(cx));
    draw(cx);
    // [Staged 2, alpha, beta, Unstaged 1, notes]: staged, notes.txt
    // travels to row 3 on a clock that stands still from here on.
    toggle(&app, cx, 4).await;
    draw(cx);
    assert_eq!(flying(&app, cx), Some(3));
    let select = |position: usize, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                let workspace::WorkingRow::File(index, area) = app.working_rows[position] else {
                    panic!("row {position} is a file's");
                };
                app.choose_working_selection(index, area, false, false, window, cx);
                window.focus(&app.file_focus, cx);
                app.focus_ring.mark(window);
            })
        });
        cx.executor().run_until_parked();
        draw(cx);
    };
    select(3, cx);
    assert_eq!(flying(&app, cx), Some(3), "the row still travels");
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert_eq!(
        crate::views::tests::working_stop(&app, cx),
        "unstage-all",
        "Tab from the list passes over the landing row's control"
    );
    select(2, cx);
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert_eq!(
        crate::views::tests::working_stop(&app, cx),
        "working-stage-2",
        "beta.txt's Unstage is a stop"
    );
    cx.simulate_keystrokes("down");
    draw(cx);
    assert_eq!(flying(&app, cx), Some(3), "the row still travels");
    assert_eq!(
        crate::views::tests::working_stop(&app, cx),
        "the list",
        "an arrow reaching the landing row leaves focus on the list"
    );
}

/// Stages epsilon from its row's Stage, so that its copy starts to
/// travel from where its row stood, over delta's, which took its place
/// under the pointer that pressed it; the clock stands still. Returns
/// that pointer.
async fn epsilon_in_flight(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) -> Point<Pixels> {
    // [Staged 2, alpha, beta, Unstaged 4, delta, epsilon, gamma, zeta]
    let pointer = cx
        .debug_bounds("working-stage-5")
        .expect("epsilon's Stage")
        .center();
    toggle(app, cx, 5).await;
    // [Staged 3, alpha, beta, epsilon, Unstaged 3, delta, gamma, zeta]
    assert_eq!(flying(app, cx), Some(3));
    pointer
}

/// The files staged in the fixture's index, as `git diff --cached
/// --name-only` lists them.
fn staged_files(fixture: &tempfile::TempDir) -> Vec<String> {
    let output = crate::views::tests::fixture_git_output(
        &fixture.path().join("narrow"),
        &["diff", "--cached", "--name-only"],
    );
    assert!(output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::to_owned)
        .collect()
}

/// A left press and release at `pointer`, click number `count` of a run,
/// in the frame as drawn. Returns whether the press started a write,
/// read with the operation executor held across the press; then that
/// write, its rows and its flight land ([`press_lands`]).
async fn press_writes(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    pointer: Point<Pixels>,
    count: usize,
) -> bool {
    settle_frame(cx);
    let held = app.read_with(cx, |app, _| app.operations.hold());
    counted_click(cx, pointer, count);
    let (started, idle) = app.read_with(cx, |app, _| {
        (
            app.operation_busy.is_some(),
            app.operation_busy.is_none()
                && app.operation_task.is_none()
                && matches!(app.working_travel, RowTravel::Idle),
        )
    });
    drop(held);
    if !started && idle {
        cx.executor().run_until_parked();
    } else {
        press_lands(app, cx).await;
    }
    started
}

/// The pointer moves 6 px to the left, past the 5 px within which it has
/// not moved, as a hand that was still does before it aims again. Returns
/// where it rests.
fn nudge(cx: &mut VisualTestContext, pointer: Point<Pixels>) -> Point<Pixels> {
    let moved = pointer - point(px(6.), px(0.));
    cx.simulate_mouse_move(moved, None, Modifiers::default());
    draw(cx);
    moved
}

/// The travelling copy of a row in flight is a picture of the row: it
/// takes no click and offers assistive technology nothing. A
/// double-click's second press, on epsilon's place, finds the copy of
/// the row its first press staged over delta's row, which took epsilon's
/// place: it writes nothing, neither to epsilon, which stays staged, nor
/// to delta, which nobody aimed at (DESIGN.md, "Motion"). The copy's
/// Unstage took that press and unstaged epsilon again, and while it flew
/// assistive technology found it beside the list's rows as an "Unstage
/// epsilon.txt" button; then, beneath the copy, delta's Stage took it
/// and staged delta.
#[gpui::test]
async fn a_click_during_a_flight_never_reaches_the_travelling_row(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = six_files(cx).await;
    let pointer = epsilon_in_flight(&app, cx).await;
    crate::native_accessibility::written::forget();
    draw(cx);
    let mut failures = Vec::new();
    let copy = row(cx, 3);
    assert!(
        copy.contains(&pointer),
        "the copy {copy:?} starts under the pointer {pointer:?}"
    );
    if cx.debug_bounds("working-stage-3").is_some() {
        failures.push("the copy draws a Stage control of its own".to_owned());
    }
    match crate::native_accessibility::written::get("working-travelling-row") {
        Some(copy) if copy.node.is_hidden() => {}
        copy => failures.push(format!("assistive technology finds the copy: {copy:?}")),
    }
    counted_click(cx, pointer, 2);
    press_lands(&app, cx).await;
    if staged_and_unstaged(&app, cx, "epsilon.txt") != Some((true, false)) {
        failures.push(format!(
            "the second press unstaged epsilon: {:?}",
            staged_and_unstaged(&app, cx, "epsilon.txt")
        ));
    }
    if staged_and_unstaged(&app, cx, "delta.txt") != Some((false, true)) {
        failures.push(format!(
            "the second press wrote delta, which nobody aimed at: {:?}",
            staged_and_unstaged(&app, cx, "delta.txt")
        ));
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// A lone click at the same place, not a double-click's second press,
/// writes nothing either: delta's Stage, beneath the copy, arrived under
/// a pointer that has not moved, and what the still pointer does not
/// light it does not press, whatever the click's count (DESIGN.md,
/// "Motion"). Once the pointer has moved, the same click stages delta.
/// A lone click there acted on delta, which nobody aimed at.
#[gpui::test]
async fn a_lone_click_under_a_still_pointer_writes_nothing_to_the_row_beneath(
    cx: &mut TestAppContext,
) {
    let (fixture, app, cx) = six_files(cx).await;
    let pointer = epsilon_in_flight(&app, cx).await;
    draw(cx);
    assert!(
        app.read_with(cx, |app, _| app.still_over_moved_rows()),
        "the rows moved under the still pointer"
    );
    assert!(
        !press_writes(&app, cx, pointer, 1).await,
        "the click under the still pointer started a write"
    );
    assert_eq!(
        staged_files(&fixture),
        ["alpha.txt", "beta.txt", "epsilon.txt"],
        "delta, beneath the copy, stays unstaged and epsilon staged"
    );
    let moved = nudge(cx, pointer);
    assert!(
        press_writes(&app, cx, moved, 1).await,
        "the moved pointer's click acts on the Stage it rests on"
    );
    assert_eq!(
        staged_files(&fixture),
        ["alpha.txt", "beta.txt", "delta.txt", "epsilon.txt"],
        "the moved pointer's click staged delta"
    );
}

/// A double-click on a row menu's item writes once. The first press
/// unstages alpha, and the Unstaged heading that write moves arrives
/// under the pointer, where the second press, with the pointer still,
/// pressed Stage all and staged every other file. The menu's item now
/// holds the pointer as the row's own control does.
#[gpui::test]
async fn a_double_click_on_a_row_menus_item_writes_once(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = six_files(cx).await;
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1480.), px(973.)));
    draw(cx);
    // [Staged 2, alpha, beta, Unstaged 4, delta, epsilon, gamma, zeta]
    let alpha = cx.debug_bounds("working-row-1").expect("alpha's row");
    let column = cx
        .debug_bounds("stage-all")
        .expect("the Unstaged heading's Stage all")
        .center()
        .x;
    // Low in the row, so the menu's first item reaches the heading's row.
    let pressed = point(column - px(24.), alpha.bottom() - px(3.));
    cx.simulate_mouse_move(pressed, None, Modifiers::default());
    cx.simulate_mouse_down(pressed, gpui::MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(pressed, gpui::MouseButton::Right, Modifiers::default());
    cx.executor().run_until_parked();
    next_frame(cx);
    next_frame(cx);
    let item = cx
        .debug_bounds("menu-item: Unstage · MenuItem")
        .expect("alpha's menu leads with Unstage");
    // The foot of the item, where the heading's control arrives.
    let pointer = point(column, item.bottom() - px(3.));
    assert!(item.contains(&pointer), "{pointer:?} on the item {item:?}");
    cx.simulate_mouse_move(pointer, None, Modifiers::default());
    next_frame(cx);
    counted_click(cx, pointer, 1);
    press_lands(&app, cx).await;
    assert_eq!(
        staged_and_unstaged(&app, cx, "alpha.txt"),
        Some((false, true)),
        "the first press unstaged alpha"
    );
    let arrived = cx.debug_bounds("stage-all").expect("Stage all");
    assert!(
        arrived.contains(&pointer),
        "Stage all {arrived:?} arrives under the pointer {pointer:?}"
    );
    counted_click(cx, pointer, 2);
    press_lands(&app, cx).await;
    for name in ["delta.txt", "epsilon.txt", "gamma.txt", "zeta.txt"] {
        assert_eq!(
            staged_and_unstaged(&app, cx, name),
            Some((false, true)),
            "the second press staged {name}, which nobody aimed at"
        );
    }
}

/// A double-click on delta's Stage: the Unstaged heading takes delta's
/// place, and the second press, on the Stage all it brought under the
/// pointer, writes nothing. It staged every remaining file, which
/// nobody aimed at (DESIGN.md, "Motion").
#[gpui::test]
async fn a_double_clicks_second_press_on_stage_all_writes_nothing(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = six_files(cx).await;
    // [Staged 2, alpha, beta, Unstaged 4, delta, epsilon, gamma, zeta]
    let pointer = heading_action_under_a_still_pointer(&app, cx, 4, "stage-all").await;
    // [Staged 3, alpha, beta, delta, Unstaged 3, epsilon, gamma, zeta]
    counted_click(cx, pointer, 2);
    press_lands(&app, cx).await;
    for file in ["epsilon.txt", "gamma.txt", "zeta.txt"] {
        assert_eq!(
            staged_and_unstaged(&app, cx, file),
            Some((false, true)),
            "the second press staged {file}, which nobody aimed at"
        );
    }
}

/// The last Staged row's Unstage, which the Unstaged heading replaces in
/// the list, reaches the same Stage all.
#[gpui::test]
async fn a_double_clicks_second_press_from_the_last_staged_row_writes_nothing(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, cx) = six_files(cx).await;
    // [Staged 2, alpha, beta, Unstaged 4, delta, epsilon, gamma, zeta]
    let pointer = heading_action_under_a_still_pointer(&app, cx, 2, "stage-all").await;
    // [Staged 1, alpha, Unstaged 5, beta, delta, epsilon, gamma, zeta]
    counted_click(cx, pointer, 2);
    press_lands(&app, cx).await;
    for file in [
        "beta.txt",
        "delta.txt",
        "epsilon.txt",
        "gamma.txt",
        "zeta.txt",
    ] {
        assert_eq!(
            staged_and_unstaged(&app, cx, file),
            Some((false, true)),
            "the second press staged {file}, which nobody aimed at"
        );
    }
}

/// The Staged heading is the list's first row, so its Unstage all
/// reaches a still pointer only as the list moves: the top row of a
/// scrolled list, the cursor's, lands above the view, the list centres
/// the cursor's row and comes to rest at its top. The second press
/// writes nothing.
#[gpui::test]
async fn a_double_clicks_second_press_on_unstage_all_writes_nothing(cx: &mut TestAppContext) {
    // [Staged 2, f00, f01, Unstaged 60, f02…f61]
    let (_fixture, app, cx) = long_list(cx, 2, 60).await;
    scroll_list(&app, cx, 4);
    let cursor_row = row(cx, 4).center();
    cx.simulate_click(cursor_row, Modifiers::default());
    rows_arrived(&app, cx).await;
    draw(cx);
    let pointer = heading_action_under_a_still_pointer(&app, cx, 4, "unstage-all").await;
    // [Staged 3, f00, f01, f02, Unstaged 59, f03…f61]
    counted_click(cx, pointer, 2);
    press_lands(&app, cx).await;
    for file in ["f00.txt", "f01.txt", "f02.txt"] {
        assert_eq!(
            staged_and_unstaged(&app, cx, file),
            Some((true, false)),
            "the second press unstaged {file}, which nobody aimed at"
        );
    }
}

/// A second click in place half a second after delta's Stage, past the
/// double-click interval and so a lone click, lands on the Stage all the
/// Unstaged heading brought under the pointer and writes nothing: the
/// pointer has not moved, so the person aimed at delta's Stage. It
/// staged every remaining file, any deliberate partial staging gone with
/// it. Once the pointer has moved, the same click stages them.
#[gpui::test]
async fn a_lone_click_on_stage_all_under_a_still_pointer_writes_nothing(cx: &mut TestAppContext) {
    let (fixture, app, cx) = six_files(cx).await;
    // [Staged 2, alpha, beta, Unstaged 4, delta, epsilon, gamma, zeta]
    let pointer = heading_action_under_a_still_pointer(&app, cx, 4, "stage-all").await;
    // [Staged 3, alpha, beta, delta, Unstaged 3, epsilon, gamma, zeta]
    assert!(
        !press_writes(&app, cx, pointer, 1).await,
        "the click on the Stage all that arrived started a write"
    );
    assert_eq!(
        staged_files(&fixture),
        ["alpha.txt", "beta.txt", "delta.txt"],
        "the click staged files nobody aimed at"
    );
    let moved = nudge(cx, pointer);
    assert_eq!(control_under(cx, moved).0, "stage-all");
    assert!(
        press_writes(&app, cx, moved, 1).await,
        "the moved pointer's click presses Stage all"
    );
    assert_eq!(
        staged_files(&fixture),
        [
            "alpha.txt",
            "beta.txt",
            "delta.txt",
            "epsilon.txt",
            "gamma.txt",
            "zeta.txt"
        ],
        "the moved pointer's click staged every file"
    );
}

/// The mirror of it: a lone click in place after Stage all lands on the
/// Unstage of the row that took the heading's place and writes nothing,
/// and once the pointer has moved the same click unstages that file.
#[gpui::test]
async fn a_lone_click_on_a_rows_unstage_under_a_still_pointer_writes_nothing(
    cx: &mut TestAppContext,
) {
    let (fixture, app, cx) = six_files(cx).await;
    cx.simulate_resize(size(px(1480.), px(1400.)));
    draw(cx);
    let stage_all = cx.debug_bounds("stage-all").expect("Stage all");
    let pointer = point(stage_all.right() - px(3.), stage_all.center().y);
    let file = unstage_under_a_still_pointer(&app, cx, pointer).await;
    let every = staged_files(&fixture);
    assert_eq!(every.len(), 6, "Stage all staged every file: {every:?}");
    assert!(
        !press_writes(&app, cx, pointer, 1).await,
        "the click on the Unstage that arrived started a write"
    );
    assert_eq!(
        staged_files(&fixture),
        every,
        "the click unstaged {file}, which nobody aimed at"
    );
    let moved = nudge(cx, pointer);
    assert!(
        press_writes(&app, cx, moved, 1).await,
        "the moved pointer's click presses the Unstage"
    );
    let rest: Vec<_> = every
        .iter()
        .filter(|name| **name != file)
        .cloned()
        .collect();
    assert_eq!(
        staged_files(&fixture),
        rest,
        "the moved pointer's click unstaged {file}"
    );
}

/// And of the heading's: Unstage all, which only a list that moves
/// brings under a still pointer
/// ([`a_double_clicks_second_press_on_unstage_all_writes_nothing`]),
/// takes no lone click there, and once the pointer has moved the same
/// click unstages every file.
#[gpui::test]
async fn a_lone_click_on_unstage_all_under_a_still_pointer_writes_nothing(cx: &mut TestAppContext) {
    // [Staged 2, f00, f01, Unstaged 60, f02…f61]
    let (fixture, app, cx) = long_list(cx, 2, 60).await;
    scroll_list(&app, cx, 4);
    let cursor_row = row(cx, 4).center();
    cx.simulate_click(cursor_row, Modifiers::default());
    rows_arrived(&app, cx).await;
    draw(cx);
    let pointer = heading_action_under_a_still_pointer(&app, cx, 4, "unstage-all").await;
    // [Staged 3, f00, f01, f02, Unstaged 59, f03…f61]
    assert!(
        !press_writes(&app, cx, pointer, 1).await,
        "the click on the Unstage all that arrived started a write"
    );
    assert_eq!(
        staged_files(&fixture),
        ["f00.txt", "f01.txt", "f02.txt"],
        "the click unstaged files nobody aimed at"
    );
    let moved = nudge(cx, pointer);
    assert_eq!(control_under(cx, moved).0, "unstage-all");
    assert!(
        press_writes(&app, cx, moved, 1).await,
        "the moved pointer's click presses Unstage all"
    );
    assert_eq!(
        staged_files(&fixture),
        Vec::<String>::new(),
        "the moved pointer's click unstaged every file"
    );
}

/// Whether the write control drawn under `pointer`, which is `selector`,
/// is lit: it draws a fill in the frame drawn now, as its hover does.
fn lit_under(cx: &mut VisualTestContext, pointer: Point<Pixels>, selector: &str, at: &str) -> bool {
    settle_frame(cx);
    let (under, control) = control_under(cx, pointer);
    assert_eq!(under, selector, "{at}: the control under {pointer:?}");
    !crate::appearance::painted_button(cx, control).0.is_empty()
}

/// The left button goes down, or comes up, at `position`, as click
/// number `count` of a run.
fn counted_button(cx: &mut VisualTestContext, position: Point<Pixels>, down: bool, count: usize) {
    cx.update(|window, cx| {
        let (button, modifiers) = (gpui::MouseButton::Left, Modifiers::default());
        let event = if down {
            PlatformInput::MouseDown(MouseDownEvent {
                position,
                modifiers,
                button,
                click_count: count,
                first_mouse: false,
            })
        } else {
            PlatformInput::MouseUp(MouseUpEvent {
                position,
                modifiers,
                button,
                click_count: count,
            })
        };
        window.dispatch_event(event, cx);
    });
}

/// How a hand makes a second press a little away from where its pointer
/// came to rest ([`press_away_writes`]).
#[derive(Clone, Copy, Debug)]
enum Way {
    /// The press alone at its place, no move seen before it.
    PressAlone,
    /// A move to its place, a frame, then the press.
    MoveThenPress,
    /// The button down where the pointer rests and up at its place, no
    /// move seen between.
    DownAtRestUpAway,
    /// The same, dragged there in four moves with the button down.
    DraggedThere,
}

/// A press, click number `count` of a run, made `(x, y)` px from `rest`
/// in the given `way`. Returns whether it started a write, read with the
/// operation executor held across it; then that write, its rows and its
/// flight land ([`press_lands`]).
async fn press_away_writes(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    rest: Point<Pixels>,
    (x, y): (f32, f32),
    way: Way,
    count: usize,
) -> bool {
    let away = rest + point(px(x), px(y));
    settle_frame(cx);
    let held = app.read_with(cx, |app, _| app.operations.hold());
    match way {
        Way::PressAlone => counted_click(cx, away, count),
        Way::MoveThenPress => {
            cx.simulate_mouse_move(away, None, Modifiers::default());
            settle_frame(cx);
            counted_click(cx, away, count);
        }
        Way::DownAtRestUpAway | Way::DraggedThere => {
            counted_button(cx, rest, true, count);
            if matches!(way, Way::DraggedThere) {
                for step in 1..=4 {
                    let part = step as f32 / 4.;
                    cx.simulate_mouse_move(
                        rest + point(px(x * part), px(y * part)),
                        Some(gpui::MouseButton::Left),
                        Modifiers::default(),
                    );
                }
            }
            counted_button(cx, away, false, count);
        }
    }
    let (started, idle) = app.read_with(cx, |app, _| {
        (
            app.operation_busy.is_some(),
            app.operation_busy.is_none() && app.operation_task.is_none(),
        )
    });
    drop(held);
    if !started && idle {
        cx.executor().run_until_parked();
        assert!(
            app.read_with(cx, |app, _| matches!(app.working_travel, RowTravel::Idle)),
            "no row flight started when no write started"
        );
    } else {
        press_lands(app, cx).await;
    }
    started
}

/// A second click in place is never on the first's pixel: a hand drifts
/// a pixel or so between two clicks, and Wayland reports fractions of
/// one. Up to 5 px along either axis from where the pointer came to rest,
/// the square in which the platform still counts it the same click, out
/// to its corners (4 px along and 4 px up, 5 px and 5 px), and at either
/// display scale, the click is still a click in place: what the rows
/// moved there is not lit and takes no press, however the hand makes it
/// ([`Way`]) and whatever its count. A press more than 5 px away along
/// an axis is a press somewhere else, and acts. Any change
/// of place at all counted as a move, so a second click 1 px, or a
/// quarter of one, from a row's Stage pressed the Stage all that had
/// taken the row's place and staged every file.
#[gpui::test]
async fn a_second_click_within_five_pixels_of_the_first_writes_nothing(cx: &mut TestAppContext) {
    for scale in [1., 2.] {
        for arrived in [
            Arrived::StageAll,
            Arrived::ARowsStage,
            Arrived::ARowsUnstage,
            Arrived::UnstageAll,
        ] {
            let (fixture, app, cx, pointer, selector) =
                arrived_under_a_still_pointer(cx, arrived, scale).await;
            let root = fixture.path().join("narrow");
            let index_snapshot =
                crate::test_support::git_fixture::read_index_entries(&root).unwrap();
            let staged = staged_files(&fixture);
            for (x, y, way, count) in [
                (0.25, 0., Way::PressAlone, 1),
                (1., 0., Way::PressAlone, 2),
                (0.25, 0., Way::MoveThenPress, 1),
                (3., 0., Way::MoveThenPress, 2),
                (0., -0.25, Way::DownAtRestUpAway, 1),
                (0., -3., Way::DownAtRestUpAway, 1),
                (-0.25, 0., Way::DraggedThere, 1),
                (3., 0., Way::DraggedThere, 1),
                (5., 0., Way::PressAlone, 1),
                (0., 5., Way::MoveThenPress, 1),
                (-5., 0., Way::DownAtRestUpAway, 1),
                (-3., 4., Way::DraggedThere, 1),
                (4., -4., Way::PressAlone, 2),
                (5., 5., Way::MoveThenPress, 1),
                (-5., 5., Way::DownAtRestUpAway, 2),
            ] {
                let at = format!(
                    "{arrived:?} at {scale}×, click {count} ({x}, {y}) px from the first, {way:?}"
                );
                let away = pointer + point(px(x), px(y));
                assert_eq!(control_under(cx, away).0, selector, "{at}");
                let wrote = press_away_writes(&app, cx, pointer, (x, y), way, count).await;
                let index_now =
                    crate::test_support::git_fixture::read_index_entries(&root).unwrap();
                assert_eq!(
                    (wrote, index_now),
                    (false, index_snapshot.clone()),
                    "{at}: whether the click started a write, and the index after it"
                );
                assert!(
                    !lit_under(cx, away, selector, &at),
                    "{at}: {selector} is lit after the click"
                );
            }
            let at = format!("{arrived:?} at {scale}×, a click 6 px from the first");
            let away = pointer + point(px(6.), px(0.));
            assert_eq!(control_under(cx, away).0, selector, "{at}");
            assert!(
                press_away_writes(&app, cx, pointer, (6., 0.), Way::PressAlone, 1).await,
                "{at}: a press somewhere else is taken"
            );
            assert_ne!(staged_files(&fixture), staged, "{at}: it wrote");
            app.update(cx, |app, _| app.automatic.reset());
            cx.update(|window, _| window.remove_window());
            cx.executor().run_until_parked();
        }
    }
}

/// A double-click's second press lands a pixel from its first, as a
/// hand's does, on the Stage all the first brought there: it writes
/// nothing, whether a move said where the pointer is before it or the
/// press is the first the list hears of it. With no move seen it was
/// passed over while only a double-click's second press was; with any
/// change of place counted as a move it staged every remaining file,
/// which nobody aimed at
/// ([`a_double_clicks_second_press_on_stage_all_writes_nothing`]).
#[gpui::test]
async fn a_double_clicks_second_press_a_pixel_away_writes_nothing(cx: &mut TestAppContext) {
    for way in [Way::PressAlone, Way::MoveThenPress] {
        let (fixture, app, cx) = six_files(cx).await;
        // [Staged 2, alpha, beta, Unstaged 4, delta, epsilon, gamma, zeta]
        let pointer = heading_action_under_a_still_pointer(&app, cx, 4, "stage-all").await;
        // [Staged 3, alpha, beta, delta, Unstaged 3, epsilon, gamma, zeta]
        let away = pointer + point(px(1.), px(0.));
        assert_eq!(control_under(cx, away).0, "stage-all", "{way:?}");
        let wrote = press_away_writes(&app, cx, pointer, (1., 0.), way, 2).await;
        assert_eq!(
            staged_files(&fixture),
            ["alpha.txt", "beta.txt", "delta.txt"],
            "{way:?}: the second press staged files nobody aimed at"
        );
        assert!(!wrote, "{way:?}: the second press started a write");
    }
}

/// A pointer that moves a quarter of a pixel, or one, or three, or five,
/// with no button pressed has not moved either: what arrived under it
/// stays unlit, a heading's control and a row's alike and at either
/// display scale. Back where it rested and then 6 px from there in one
/// event, it has moved: the control lights, and a click presses it.
#[gpui::test]
async fn a_pointer_lights_what_arrived_once_it_is_more_than_five_pixels_away(
    cx: &mut TestAppContext,
) {
    for scale in [1., 2.] {
        for arrived in [Arrived::StageAll, Arrived::ARowsStage] {
            let (fixture, app, cx, pointer, selector) =
                arrived_under_a_still_pointer(cx, arrived, scale).await;
            let staged = staged_files(&fixture);
            for (x, y) in [
                (0.25, 0.),
                (1., 0.),
                (3., 0.),
                (0., 3.),
                (-5., 0.),
                (4., -4.),
                (5., 5.),
                (0., 0.),
            ] {
                let at = format!("{arrived:?} at {scale}×, moved ({x}, {y}) px");
                let away = pointer + point(px(x), px(y));
                cx.simulate_mouse_move(away, None, Modifiers::default());
                assert!(
                    !lit_under(cx, away, selector, &at),
                    "{at}: {selector} is lit"
                );
            }
            let at = format!("{arrived:?} at {scale}×, moved 6 px");
            let away = pointer + point(px(6.), px(0.));
            cx.simulate_mouse_move(away, None, Modifiers::default());
            assert!(
                lit_under(cx, away, selector, &at),
                "{at}: {selector} is not lit"
            );
            assert!(
                press_writes(&app, cx, away, 1).await,
                "{at}: the click of a pointer that moved presses {selector}"
            );
            assert_ne!(staged_files(&fixture), staged, "{at}: it wrote");
            app.update(cx, |app, _| app.automatic.reset());
            cx.update(|window, _| window.remove_window());
            cx.executor().run_until_parked();
        }
    }
}

/// The distance is from where the pointer came to rest, not from where
/// the last event left it. A pointer that wanders within 5 px of its
/// resting place, 6 px and more from one event to the next, has not
/// moved; one that drifts 3 px and then 4 px more the same way, never
/// more than 4 px in one event, is 7 px from where it rested and has:
/// Stage all lights and a click presses it. At either display scale.
#[gpui::test]
async fn a_drift_counts_from_where_the_pointer_came_to_rest(cx: &mut TestAppContext) {
    for scale in [1., 2.] {
        let (fixture, app, cx, pointer, selector) =
            arrived_under_a_still_pointer(cx, Arrived::StageAll, scale).await;
        for (x, y) in [(3., 0.), (-3., 0.), (0., 4.5), (0., -4.5), (3., 0.)] {
            let at = format!("at {scale}×, wandered to ({x}, {y}) px");
            let away = pointer + point(px(x), px(y));
            cx.simulate_mouse_move(away, None, Modifiers::default());
            assert!(
                !lit_under(cx, away, selector, &at),
                "{at}: {selector} is lit"
            );
        }
        let at = format!("at {scale}×, drifted 3 px and 4 px more");
        let away = pointer + point(px(7.), px(0.));
        cx.simulate_mouse_move(away, None, Modifiers::default());
        assert!(
            lit_under(cx, away, selector, &at),
            "{at}: {selector} is not lit"
        );
        assert!(
            press_writes(&app, cx, away, 1).await,
            "{at}: the click presses Stage all"
        );
        assert_eq!(staged_files(&fixture).len(), 6, "{at}: every file staged");
        app.update(cx, |app, _| app.automatic.reset());
        cx.update(|window, _| window.remove_window());
        cx.executor().run_until_parked();
    }
}

/// A hand drifts between its press and the rows the write produces, too,
/// as the write runs or as its rows are prepared: a pointer up to 5 px
/// from where it pressed delta's Stage as the rows land has not moved, so
/// the Stage all they bring there is not lit and takes no press. One
/// that went 6 px meanwhile has moved, as one that left the list has,
/// and Stage all lights under it.
#[gpui::test]
async fn a_pointer_that_drifts_before_the_rows_land_has_not_moved(cx: &mut TestAppContext) {
    for (x, y, writing, still) in [
        (0.25, 0., true, true),
        (1., 0., false, true),
        (0., 3., true, true),
        (-5., 0., false, true),
        (6., 0., true, false),
        (6., 0., false, false),
    ] {
        let at = format!(
            "({x}, {y}) px from the press as {}",
            if writing {
                "the write runs"
            } else {
                "its rows are prepared"
            }
        );
        let (fixture, app, cx) = six_files(cx).await;
        let (_, palette) = crate::appearance::test_palettes().remove(0);
        cx.update(|window, cx| palette.apply(palette.is_light(), Some(window), cx));
        draw(cx);
        let away;
        if writing {
            // [Staged 2, alpha, beta, Unstaged 4, delta, epsilon, gamma, zeta]
            let pointer = cx
                .debug_bounds("working-stage-4")
                .expect("delta's Stage")
                .center();
            away = pointer + point(px(x), px(y));
            let held = app.read_with(cx, |app, _| app.operations.hold());
            counted_click(cx, pointer, 1);
            cx.simulate_mouse_move(away, None, Modifiers::default());
            settle_frame(cx);
            drop(held);
        } else {
            let (pointer, rows) = delta_staged_with_its_rows_held(&app, cx).await;
            away = pointer + point(px(x), px(y));
            cx.simulate_mouse_move(away, None, Modifiers::default());
            settle_frame(cx);
            drop(rows);
        }
        presses_land(&app, cx).await;
        // [Staged 3, alpha, beta, delta, Unstaged 3, epsilon, gamma, zeta]
        assert_eq!(
            app.read_with(cx, |app, _| app.still_over_moved_rows()),
            still,
            "{at}: whether the pointer is still over the rows that moved"
        );
        assert_eq!(lit_under(cx, away, "stage-all", &at), !still, "{at}");
        assert_eq!(
            press_writes(&app, cx, away, 1).await,
            !still,
            "{at}: Stage all takes a press exactly when it is lit"
        );
        assert_eq!(
            staged_files(&fixture).len(),
            if still { 3 } else { 6 },
            "{at}: the files staged"
        );
    }
}

/// The other presses a hand can make where its pointer rests, on what a
/// write's rows put there, write nothing either: a triple-click's third
/// press; the left button after the right or the middle one; a click
/// after the pointer left the window and came back to its place with no
/// move seen over the list; a press begun while the first write ran and
/// ended once its rows had landed, and the click after it; clicks on the
/// row's Stage that arrived, after the right button opened that row's
/// menu beside it; and a lone click after a row menu's Unstage brought
/// Stage all under the pointer
/// ([`a_double_click_on_a_row_menus_item_writes_once`], whose second
/// press is a double-click's).
#[gpui::test]
async fn no_other_press_in_place_reaches_the_stage_all_that_arrived(cx: &mut TestAppContext) {
    let mut failures = Vec::new();
    // [Staged 2, alpha, beta, Unstaged 4, delta, epsilon, gamma, zeta],
    // and once delta's Stage is pressed
    // [Staged 3, alpha, beta, delta, Unstaged 3, epsilon, gamma, zeta].
    let delta_staged = ["alpha.txt", "beta.txt", "delta.txt"];
    {
        let (fixture, app, cx) = six_files(cx).await;
        let pointer = heading_action_under_a_still_pointer(&app, cx, 4, "stage-all").await;
        for count in [3, 1] {
            if press_writes(&app, cx, pointer, count).await {
                failures.push(format!("click {count} of a triple-click started a write"));
            }
        }
        if staged_files(&fixture) != delta_staged {
            failures.push("a triple-click staged files nobody aimed at".to_owned());
        }
    }
    {
        let (fixture, app, cx) = six_files(cx).await;
        let pointer = heading_action_under_a_still_pointer(&app, cx, 4, "stage-all").await;
        for button in [gpui::MouseButton::Right, gpui::MouseButton::Middle] {
            cx.simulate_mouse_down(pointer, button, Modifiers::default());
            cx.simulate_mouse_up(pointer, button, Modifiers::default());
            presses_land(&app, cx).await;
        }
        if press_writes(&app, cx, pointer, 1).await || staged_files(&fixture) != delta_staged {
            failures.push("the left button after the right and the middle wrote".to_owned());
        }
    }
    {
        let (fixture, app, cx) = six_files(cx).await;
        let pointer = heading_action_under_a_still_pointer(&app, cx, 4, "stage-all").await;
        let outside = point(px(5.), px(5.));
        cx.simulate_mouse_move(outside, None, Modifiers::default());
        cx.simulate_event(gpui::MouseExitEvent {
            position: outside,
            pressed_button: None,
            modifiers: Modifiers::default(),
        });
        draw(cx);
        cx.simulate_mouse_move(pointer, None, Modifiers::default());
        draw(cx);
        if press_writes(&app, cx, pointer, 1).await || staged_files(&fixture) != delta_staged {
            failures
                .push("a click after the pointer left the window and came back wrote".to_owned());
        }
    }
    {
        let (fixture, app, cx) = six_files(cx).await;
        let pointer = cx
            .debug_bounds("working-stage-4")
            .expect("delta's Stage")
            .center();
        let held = app.read_with(cx, |app, _| app.operations.hold());
        counted_click(cx, pointer, 1);
        draw(cx);
        counted_click(cx, pointer, 1);
        draw(cx);
        counted_button(cx, pointer, true, 1);
        draw(cx);
        drop(held);
        presses_land(&app, cx).await;
        assert_eq!(control_under(cx, pointer).0, "stage-all");
        let held = app.read_with(cx, |app, _| app.operations.hold());
        counted_button(cx, pointer, false, 1);
        let started = app.read_with(cx, |app, _| app.operation_busy.is_some());
        drop(held);
        presses_land(&app, cx).await;
        if started || staged_files(&fixture) != delta_staged {
            failures.push("a press begun while the first write ran wrote as it ended".to_owned());
        }
        if press_writes(&app, cx, pointer, 1).await || staged_files(&fixture) != delta_staged {
            failures
                .push("the click after a press begun while the first write ran wrote".to_owned());
        }
    }
    {
        // [Staged 3, alpha, beta, epsilon, Unstaged 3, delta, gamma, zeta]
        let (fixture, app, cx) = six_files(cx).await;
        let pointer = cx
            .debug_bounds("working-stage-5")
            .expect("epsilon's Stage")
            .center();
        counted_click(cx, pointer, 1);
        presses_land(&app, cx).await;
        assert_eq!(control_under(cx, pointer).0, "working-stage-5");
        cx.simulate_mouse_down(pointer, gpui::MouseButton::Right, Modifiers::default());
        cx.simulate_mouse_up(pointer, gpui::MouseButton::Right, Modifiers::default());
        cx.executor().run_until_parked();
        next_frame(cx);
        next_frame(cx);
        for click in 1..=2 {
            let wrote = press_writes(&app, cx, pointer, 1).await;
            next_frame(cx);
            if wrote || staged_files(&fixture) != ["alpha.txt", "beta.txt", "epsilon.txt"] {
                failures.push(format!(
                    "click {click} in place after the right button on the row that arrived wrote"
                ));
            }
        }
    }
    {
        let (fixture, app, cx) = six_files(cx).await;
        cx.update(|_, cx| cx.set_reduce_motion(true));
        cx.simulate_resize(size(px(1480.), px(973.)));
        draw(cx);
        // [Staged 2, alpha, beta, Unstaged 4, delta, epsilon, gamma, zeta]
        let alpha = cx.debug_bounds("working-row-1").expect("alpha's row");
        let column = cx
            .debug_bounds("stage-all")
            .expect("the Unstaged heading's Stage all")
            .center()
            .x;
        // Low in the row, so the menu's first item reaches the heading's row.
        let pressed = point(column - px(24.), alpha.bottom() - px(3.));
        cx.simulate_mouse_move(pressed, None, Modifiers::default());
        cx.simulate_mouse_down(pressed, gpui::MouseButton::Right, Modifiers::default());
        cx.simulate_mouse_up(pressed, gpui::MouseButton::Right, Modifiers::default());
        cx.executor().run_until_parked();
        next_frame(cx);
        next_frame(cx);
        let item = cx
            .debug_bounds("menu-item: Unstage · MenuItem")
            .expect("alpha's menu leads with Unstage");
        // The foot of the item, where the heading's control arrives.
        let pointer = point(column, item.bottom() - px(3.));
        cx.simulate_mouse_move(pointer, None, Modifiers::default());
        next_frame(cx);
        counted_click(cx, pointer, 1);
        presses_land(&app, cx).await;
        assert_eq!(control_under(cx, pointer).0, "stage-all");
        assert_eq!(
            staged_files(&fixture),
            ["beta.txt"],
            "the menu's item unstaged alpha"
        );
        if press_writes(&app, cx, pointer, 1).await || staged_files(&fixture) != ["beta.txt"] {
            failures.push("a lone click in place after a row menu's Unstage wrote".to_owned());
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// Waits for the status read a write asked for; its rows are then
/// prepared on the path filter's thread.
async fn status_read(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.executor().run_until_parked();
        let tasks = app.update(cx, |app, _| {
            [app.task.take(), app.status_task.take()]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
        });
        if tasks.is_empty() {
            break;
        }
        for task in tasks {
            task.await;
        }
    }
    cx.executor().run_until_parked();
}

/// [`press_lands`] until nothing runs: a second write a press started,
/// and the reads and rows after each.
async fn presses_land(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) {
    for _ in 0..4 {
        press_lands(app, cx).await;
        let settled = app.read_with(cx, |app, _| {
            app.operation_busy.is_none() && app.status_task.is_none() && !app.working_paths.pending
        });
        if settled {
            draw(cx);
            return;
        }
    }
    panic!("the writes and their rows never settled");
}

/// Delta's Stage is pressed and its write ends with the rows it produces
/// held back, still being prepared: the list draws its rows as they
/// were, delta's Stage under the pointer, which has not moved. Returns
/// that pointer and what holds the rows back.
async fn delta_staged_with_its_rows_held(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
) -> (Point<Pixels>, crate::operations::Held) {
    // [Staged 2, alpha, beta, Unstaged 4, delta, epsilon, gamma, zeta]
    let pointer = cx
        .debug_bounds("working-stage-4")
        .expect("delta's Stage")
        .center();
    let rows = app.update(cx, |app, _| app.file_paths.executor().hold());
    counted_click(cx, pointer, 1);
    let write = app
        .update(cx, |app, _| app.operation_task.take())
        .expect("the write");
    write.await;
    status_read(app, cx).await;
    draw(cx);
    assert!(
        app.read_with(cx, |app, _| app.operation_busy.is_none()
            && app.working_paths.pending),
        "the write ended and its rows are being prepared"
    );
    assert_eq!(control_under(cx, pointer).0, "working-stage-4");
    (pointer, rows)
}

/// A second click in place after delta's Stage never presses the Stage
/// all its rows bring under the pointer, whenever it arrives and however
/// it is counted. Before the rows land it finds delta's own Stage, still
/// drawn, and a click after them finds Stage all, which arrived under a
/// pointer that has not moved; once they have landed the second click
/// itself finds Stage all. Delta alone is staged. A click as the rows
/// were prepared once forgot the pointer the first had held, so Stage
/// all lit up as it arrived and the next click staged every file.
#[gpui::test]
async fn a_second_click_in_place_never_presses_the_stage_all_that_arrives(cx: &mut TestAppContext) {
    for (landed, count) in [(false, 1), (false, 2), (true, 1), (true, 2)] {
        let at = format!(
            "click {count} {} the rows land",
            if landed { "after" } else { "before" }
        );
        let (fixture, app, cx) = six_files(cx).await;
        let (pointer, rows) = delta_staged_with_its_rows_held(&app, cx).await;
        let mut rows = Some(rows);
        if landed {
            drop(rows.take());
            presses_land(&app, cx).await;
        }
        assert_eq!(
            app.read_with(cx, |app, _| app.still_over_moved_rows()),
            landed,
            "{at}"
        );
        counted_click(cx, pointer, count);
        drop(rows.take());
        presses_land(&app, cx).await;
        // [Staged 3, alpha, beta, delta, Unstaged 3, epsilon, gamma, zeta]
        assert_eq!(control_under(cx, pointer).0, "stage-all", "{at}");
        assert_eq!(
            staged_files(&fixture),
            ["alpha.txt", "beta.txt", "delta.txt"],
            "{at}: the second click staged files nobody aimed at"
        );
        assert!(
            !press_writes(&app, cx, pointer, 1).await,
            "{at}: a click on the Stage all that arrived started a write"
        );
        assert_eq!(
            staged_files(&fixture),
            ["alpha.txt", "beta.txt", "delta.txt"],
            "{at}: a later click staged files nobody aimed at"
        );
    }
}

/// A press whose button went down on delta's Stage as the rows its
/// first write produced were prepared, and came up once they had landed,
/// writes nothing. Where the window drew the new rows first, the release
/// finds the Stage all they put under the pointer, which never saw the
/// button go down. Where it comes after the rows landed and before the
/// window draws them, as between two frames, it finds delta's own Stage,
/// still drawn, which asks where the rows now stand and passes the press
/// over; that release ran `git add` on delta again.
#[gpui::test]
async fn a_press_that_went_down_before_the_rows_moved_writes_nothing(cx: &mut TestAppContext) {
    for drawn in [true, false] {
        let at = if drawn {
            "released on the rows as landed"
        } else {
            "released before the landed rows are drawn"
        };
        let (fixture, app, cx) = six_files(cx).await;
        let (pointer, rows) = delta_staged_with_its_rows_held(&app, cx).await;
        cx.update(|window, cx| {
            window.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    position: pointer,
                    modifiers: Modifiers::default(),
                    button: gpui::MouseButton::Left,
                    click_count: 1,
                    first_mouse: false,
                }),
                cx,
            );
        });
        draw(cx);
        let release = move |window: &mut Window, cx: &mut App| {
            window.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    position: pointer,
                    modifiers: Modifiers::default(),
                    button: gpui::MouseButton::Left,
                    click_count: 1,
                }),
                cx,
            );
        };
        // The window draws a frame as each update ends, so a release
        // between the rows' landing and the frame that draws them comes
        // from an observer of that landing, which runs before the frame.
        let released = Rc::new(Cell::new(false));
        let _between_frames = (!drawn).then(|| {
            cx.update(|window, cx| {
                let window = window.window_handle();
                let released = released.clone();
                cx.observe(&app, move |app, cx| {
                    if released.get() || !app.read(cx).still_over_moved_rows() {
                        return;
                    }
                    released.set(true);
                    window
                        .update(cx, |_, window, cx| release(window, cx))
                        .expect("the window");
                })
            })
        });
        let held = app.read_with(cx, |app, _| app.operations.hold());
        drop(rows);
        rows_arrived(&app, cx).await;
        if drawn {
            draw(cx);
            assert_eq!(control_under(cx, pointer).0, "stage-all", "{at}");
            cx.update(|window, cx| release(window, cx));
            released.set(true);
        }
        assert!(released.get(), "{at}: the button came up");
        let started = app.read_with(cx, |app, _| app.operation_busy.is_some());
        drop(held);
        presses_land(&app, cx).await;
        assert!(!started, "{at}: the press started a write");
        assert_eq!(
            staged_files(&fixture),
            ["alpha.txt", "beta.txt", "delta.txt"],
            "{at}"
        );
    }
}

/// A pointer that leaves the Stage all a row's Stage brought under it
/// and comes back to rest there aimed at it: the control lights and a
/// click presses it, staging every file. The rule passes over only what
/// arrived under a pointer that has not moved.
#[gpui::test]
async fn a_pointer_that_comes_to_rest_on_stage_all_after_the_rows_landed_presses_it(
    cx: &mut TestAppContext,
) {
    let (fixture, app, cx) = six_files(cx).await;
    // [Staged 2, alpha, beta, Unstaged 4, delta, epsilon, gamma, zeta]
    let pointer = heading_action_under_a_still_pointer(&app, cx, 4, "stage-all").await;
    // [Staged 3, alpha, beta, delta, Unstaged 3, epsilon, gamma, zeta]
    let beta = row(cx, 2).center();
    cx.simulate_mouse_move(beta, None, Modifiers::default());
    cx.simulate_mouse_move(pointer, None, Modifiers::default());
    draw(cx);
    assert_eq!(control_under(cx, pointer).0, "stage-all");
    assert!(
        press_writes(&app, cx, pointer, 1).await,
        "the click of a pointer that came to rest on Stage all presses it"
    );
    assert_eq!(staged_files(&fixture).len(), 6, "every file is staged");
}

/// Where the pointer stands as a control of the Working list is pressed
/// ([`a_working_control_takes_a_press_exactly_when_it_is_lit_for`]).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Aim {
    /// Moved onto delta's Stage, nothing pressed before.
    MovedOntoARowsStage,
    /// Still since it pressed delta's Stage, whose row the Unstaged
    /// heading replaced: on Stage all.
    StillOnStageAllThatArrived,
    /// The same, then moved past the 5 px within which it has not moved
    /// ([`nudge`]).
    MovedOnStageAllThatArrived,
    /// The same, then moved to each of these places in turn, in pixels
    /// from where it rested.
    AwayOnStageAllThatArrived(&'static [(f32, f32)]),
    /// The same, then gone to another row and back.
    BackOnStageAllThatArrived,
    /// Still since it pressed epsilon's Stage, whose row delta's
    /// replaced: on delta's Stage.
    StillOnARowsStageThatArrived,
    /// Still since it pressed Stage all, which a row replaced: on that
    /// row's Unstage.
    StillOnARowsUnstageThatArrived,
    /// The same, then moved past the 5 px within which it has not moved
    /// ([`nudge`]).
    MovedOnARowsUnstageThatArrived,
    /// The same, then moved to each of these places in turn, in pixels
    /// from where it rested.
    AwayOnARowsUnstageThatArrived(&'static [(f32, f32)]),
}

/// Every press [`a_working_control_takes_a_press_exactly_when_it_is_lit_for`]
/// makes, in the order one test made them: where the pointer stands, the
/// click's count and whether the control under it is lit. Each part of
/// the test runs its own slice of this list, below.
const PRESSES: [(Aim, usize, bool); 26] = [
    (Aim::MovedOntoARowsStage, 1, true),
    (Aim::StillOnStageAllThatArrived, 1, false),
    (Aim::StillOnStageAllThatArrived, 2, false),
    (Aim::MovedOnStageAllThatArrived, 1, true),
    (Aim::AwayOnStageAllThatArrived(&[(1., 0.)]), 1, false),
    (Aim::AwayOnStageAllThatArrived(&[(3., 0.)]), 2, false),
    (Aim::AwayOnStageAllThatArrived(&[(0., 5.)]), 1, false),
    (Aim::AwayOnStageAllThatArrived(&[(-3., 4.)]), 1, false),
    (Aim::AwayOnStageAllThatArrived(&[(4., -4.)]), 1, false),
    (Aim::AwayOnStageAllThatArrived(&[(5., 5.)]), 2, false),
    (Aim::AwayOnStageAllThatArrived(&[(-5., 5.)]), 1, false),
    (Aim::AwayOnStageAllThatArrived(&[(6., 0.)]), 1, true),
    (Aim::AwayOnStageAllThatArrived(&[(0., 6.)]), 1, true),
    (Aim::AwayOnStageAllThatArrived(&[(5.5, 0.)]), 1, true),
    (Aim::AwayOnStageAllThatArrived(&[(-6., 3.)]), 1, true),
    (
        Aim::AwayOnStageAllThatArrived(&[(3., 0.), (7., 0.)]),
        1,
        true,
    ),
    (Aim::BackOnStageAllThatArrived, 1, true),
    (Aim::BackOnStageAllThatArrived, 2, true),
    (Aim::StillOnARowsStageThatArrived, 1, false),
    (Aim::StillOnARowsStageThatArrived, 2, false),
    (Aim::StillOnARowsUnstageThatArrived, 1, false),
    (Aim::StillOnARowsUnstageThatArrived, 2, false),
    (Aim::MovedOnARowsUnstageThatArrived, 1, true),
    (Aim::AwayOnARowsUnstageThatArrived(&[(-1., 0.)]), 1, false),
    (Aim::AwayOnARowsUnstageThatArrived(&[(-5., 0.)]), 1, false),
    (Aim::AwayOnARowsUnstageThatArrived(&[(-6., 0.)]), 1, true),
];

/// The slice of [`PRESSES`] each part of the test runs, in the list's
/// order: the pointer moved onto a row's Stage, and on the Stage all that
/// arrived under it, still or moved; within 5 px of where it rested on
/// that Stage all; past 5 px from there, or gone to another row and back;
/// and on a row's Stage or Unstage that arrived under it.
/// `the_parts_of_the_lit_press_test_make_each_press_once` holds them to
/// the list.
const PRESSES_ONTO_A_ROW_AND_ON_STAGE_ALL: std::ops::Range<usize> = 0..4;

const PRESSES_WITHIN_5_PX_ON_STAGE_ALL: std::ops::Range<usize> = 4..11;

const PRESSES_PAST_5_PX_ON_STAGE_ALL: std::ops::Range<usize> = 11..18;

const PRESSES_ON_A_ROW_THAT_ARRIVED: std::ops::Range<usize> = 18..26;

/// A control of the Working list that starts a write, a row's Stage or
/// Unstage or a heading's Stage all or Unstage all, takes a pointer's
/// press exactly when it is lit: the hover fill it draws under the
/// pointer and the press ask one question (`still_over_moved_rows`), so
/// what arrived under a pointer that has not moved shows no hover and
/// starts no write, whatever the click's count, and what the pointer
/// moved onto shows it and starts one. The pointer has moved once it is
/// more than 5 px along either axis from where it came to rest, not from
/// where its last event left it: at 1, 3 and exactly 5 px it lights
/// nothing and presses nothing, nor in that square's corners, 4 px along
/// and 4 px up or 5 px and 5 px, where the platform still counts a
/// double-click's second press; 5.5 px or 6 px along one axis is moved,
/// whatever the other, and so is a drift of 3 px and 4 px more.
///
/// Pressed for `presses`, a slice of [`PRESSES`], each press on files of
/// its own: one test took 81.5 s on a hosted macOS runner, against the
/// 120 s at which nextest ends a test.
async fn a_working_control_takes_a_press_exactly_when_it_is_lit_for(
    presses: std::ops::Range<usize>,
    cx: &mut TestAppContext,
) {
    for (aim, count, lights) in PRESSES[presses].iter().copied() {
        let at = format!("{aim:?}, click {count}");
        let (fixture, app, cx) = six_files(cx).await;
        let (_, palette) = crate::appearance::test_palettes().remove(0);
        cx.update(|window, cx| palette.apply(palette.is_light(), Some(window), cx));
        // Tall enough that every row is in view.
        cx.simulate_resize(size(px(1480.), px(1400.)));
        draw(cx);
        // [Staged 2, alpha, beta, Unstaged 4, delta, epsilon, gamma, zeta]
        let stage = |cx: &mut VisualTestContext, position: usize| {
            let selector: &'static str = format!("working-stage-{position}").leak();
            cx.debug_bounds(selector).expect(selector).center()
        };
        // The pointer moves to each of `places` in turn, in pixels from
        // where it rests. Returns where it ends.
        let wander = |cx: &mut VisualTestContext, rest: Point<Pixels>, places: &[(f32, f32)]| {
            let mut pointer = rest;
            for (x, y) in places {
                pointer = rest + point(px(*x), px(*y));
                cx.simulate_mouse_move(pointer, None, Modifiers::default());
                settle_frame(cx);
            }
            pointer
        };
        let pointer = match aim {
            Aim::MovedOntoARowsStage => {
                let pointer = stage(cx, 4);
                cx.simulate_mouse_move(pointer, None, Modifiers::default());
                pointer
            }
            Aim::StillOnStageAllThatArrived
            | Aim::MovedOnStageAllThatArrived
            | Aim::AwayOnStageAllThatArrived(_)
            | Aim::BackOnStageAllThatArrived => {
                let pointer = heading_action_under_a_still_pointer(&app, cx, 4, "stage-all").await;
                match aim {
                    Aim::MovedOnStageAllThatArrived => nudge(cx, pointer),
                    Aim::AwayOnStageAllThatArrived(places) => wander(cx, pointer, places),
                    Aim::BackOnStageAllThatArrived => {
                        let beta = row(cx, 2).center();
                        cx.simulate_mouse_move(beta, None, Modifiers::default());
                        cx.simulate_mouse_move(pointer, None, Modifiers::default());
                        pointer
                    }
                    _ => pointer,
                }
            }
            Aim::StillOnARowsStageThatArrived => {
                let pointer = stage(cx, 5);
                counted_click(cx, pointer, 1);
                press_lands(&app, cx).await;
                pointer
            }
            Aim::StillOnARowsUnstageThatArrived
            | Aim::MovedOnARowsUnstageThatArrived
            | Aim::AwayOnARowsUnstageThatArrived(_) => {
                let stage_all = cx.debug_bounds("stage-all").expect("Stage all");
                let pointer = point(stage_all.right() - px(3.), stage_all.center().y);
                unstage_under_a_still_pointer(&app, cx, pointer).await;
                match aim {
                    Aim::MovedOnARowsUnstageThatArrived => nudge(cx, pointer),
                    Aim::AwayOnARowsUnstageThatArrived(places) => wander(cx, pointer, places),
                    _ => pointer,
                }
            }
        };
        settle_frame(cx);
        let (selector, control) = control_under(cx, pointer);
        let lit = !crate::appearance::painted_button(cx, control).0.is_empty();
        let root = fixture.path().join("narrow");
        let index_snapshot = crate::test_support::git_fixture::read_index_entries(&root).unwrap();
        let pressed = press_writes(&app, cx, pointer, count).await;
        assert_eq!(lit, lights, "{at}: whether {selector} is lit");
        assert_eq!(
            pressed, lit,
            "{at}: {selector} takes a press exactly when it is lit"
        );
        let index_now = crate::test_support::git_fixture::read_index_entries(&root).unwrap();
        assert_eq!(
            index_now != index_snapshot,
            pressed,
            "{at}: the index changes exactly when the press is taken"
        );
    }
}

/// [`a_working_control_takes_a_press_exactly_when_it_is_lit_for`] a
/// pointer moved onto a row's Stage, and one on the Stage all that
/// arrived under it, still or moved.
#[gpui::test]
async fn a_working_control_takes_a_press_exactly_when_it_is_lit_on_a_row_s_stage_or_stage_all(
    cx: &mut TestAppContext,
) {
    a_working_control_takes_a_press_exactly_when_it_is_lit_for(
        PRESSES_ONTO_A_ROW_AND_ON_STAGE_ALL,
        cx,
    )
    .await;
}

/// [`a_working_control_takes_a_press_exactly_when_it_is_lit_for`] a
/// pointer within 5 px of where it rested on the Stage all that arrived.
#[gpui::test]
async fn a_working_control_takes_a_press_exactly_when_it_is_lit_within_5_px_on_stage_all(
    cx: &mut TestAppContext,
) {
    a_working_control_takes_a_press_exactly_when_it_is_lit_for(
        PRESSES_WITHIN_5_PX_ON_STAGE_ALL,
        cx,
    )
    .await;
}

/// [`a_working_control_takes_a_press_exactly_when_it_is_lit_for`] a
/// pointer past 5 px from where it rested on the Stage all that arrived,
/// or gone to another row and back.
#[gpui::test]
async fn a_working_control_takes_a_press_exactly_when_it_is_lit_past_5_px_on_stage_all(
    cx: &mut TestAppContext,
) {
    a_working_control_takes_a_press_exactly_when_it_is_lit_for(PRESSES_PAST_5_PX_ON_STAGE_ALL, cx)
        .await;
}

/// [`a_working_control_takes_a_press_exactly_when_it_is_lit_for`] a
/// pointer on a row's Stage or Unstage that arrived under it.
#[gpui::test]
async fn a_working_control_takes_a_press_exactly_when_it_is_lit_on_a_row_that_arrived(
    cx: &mut TestAppContext,
) {
    a_working_control_takes_a_press_exactly_when_it_is_lit_for(PRESSES_ON_A_ROW_THAT_ARRIVED, cx)
        .await;
}

/// The four parts of the lit-press test make [`PRESSES`] between them,
/// each press once and in the list's order, and each part makes one press
/// at least: a press added to the list that no part takes fails here, as
/// does one two parts take.
#[test]
fn the_parts_of_the_lit_press_test_make_each_press_once() {
    let parts = [
        PRESSES_ONTO_A_ROW_AND_ON_STAGE_ALL,
        PRESSES_WITHIN_5_PX_ON_STAGE_ALL,
        PRESSES_PAST_5_PX_ON_STAGE_ALL,
        PRESSES_ON_A_ROW_THAT_ARRIVED,
    ];
    assert!(
        parts.iter().all(|part| !part.is_empty()),
        "a part makes no press: {parts:?}"
    );
    let made: Vec<_> = parts
        .into_iter()
        .flat_map(|part| PRESSES[part].iter().copied())
        .collect();
    assert_eq!(made, PRESSES);
}

/// Enter and Space act on the control holding focus while the pointer
/// rests, still, on what the rows moved under it: the keyboard aims at
/// the focused control, wherever the pointer is, so the rule that passes
/// a pointer's press over leaves every key alone. Zeta's Stage, then the
/// heading's Stage all.
#[gpui::test]
async fn enter_and_space_act_on_a_focused_control_under_a_still_pointer(cx: &mut TestAppContext) {
    for key in ["enter", "space"] {
        let (fixture, app, cx) = six_files(cx).await;
        crate::views::tests::hold_quiet_reads_for_test(&app, cx);
        cx.update(|_, cx| crate::shortcuts::bind_keys(cx));
        // [Staged 2, alpha, beta, Unstaged 4, delta, epsilon, gamma, zeta]
        heading_action_under_a_still_pointer(&app, cx, 4, "stage-all").await;
        // [Staged 3, alpha, beta, delta, Unstaged 3, epsilon, gamma, zeta]
        let press = |cx: &mut VisualTestContext| {
            let key = gpui::Keystroke::parse_with_os(key, crate::shortcuts::host_os()).unwrap();
            cx.simulate_event(gpui::KeyDownEvent {
                keystroke: key.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            cx.simulate_event(gpui::KeyUpEvent { keystroke: key });
        };
        // The list is one Tab stop, and Tab from it reaches the selected
        // row's control and then each heading's.
        let zeta = position_of(&app, cx, "zeta.txt", ChangeArea::Unstaged);
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                let workspace::WorkingRow::File(index, area) = app.working_rows[zeta] else {
                    panic!("row {zeta} is a file's");
                };
                app.choose_working_selection(index, area, false, false, window, cx);
                window.focus(&app.file_focus, cx);
                app.focus_ring.mark(window);
            })
        });
        crate::views::tests::settle(&app, cx).await;
        let tab_to = |cx: &mut VisualTestContext, stop: &str| {
            for _ in 0..6 {
                if crate::views::tests::working_stop(&app, cx) == stop {
                    break;
                }
                cx.simulate_keystrokes("tab");
                draw(cx);
            }
            assert_eq!(crate::views::tests::working_stop(&app, cx), stop, "{key}");
        };
        tab_to(cx, format!("working-stage-{zeta}").as_str());
        assert!(
            app.read_with(cx, |app, _| app.still_over_moved_rows()),
            "{key}: the pointer is still over the rows that moved"
        );
        press(cx);
        presses_land(&app, cx).await;
        assert_eq!(
            staged_files(&fixture),
            ["alpha.txt", "beta.txt", "delta.txt", "zeta.txt"],
            "{key} on zeta's Stage stages zeta"
        );
        tab_to(cx, "stage-all");
        assert!(
            app.read_with(cx, |app, _| app.still_over_moved_rows()),
            "{key}: the pointer is still over the rows that moved"
        );
        press(cx);
        presses_land(&app, cx).await;
        assert_eq!(
            staged_files(&fixture).len(),
            6,
            "{key} on Stage all stages every file"
        );
    }
}

/// A double-click on Stage all at `pointer`: a file's row, with its
/// Unstage, takes the heading's place under the pointer
/// ([`unstage_under_a_still_pointer`]), and the second press writes
/// nothing. It unstaged that file, the press on the heading holding no
/// still pointer for the row's guard.
async fn double_click_stage_all(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    pointer: Point<Pixels>,
) {
    let file = unstage_under_a_still_pointer(app, cx, pointer).await;
    counted_click(cx, pointer, 2);
    press_lands(app, cx).await;
    assert_eq!(
        staged_and_unstaged(app, cx, &file),
        Some((true, false)),
        "the second press unstaged {file}, which nobody aimed at"
    );
}

/// The labelled Stage all, wider than the row's Unstage that replaces
/// it, reaches that control from its right end.
#[gpui::test]
async fn a_double_click_on_the_right_end_of_stage_all_writes_one_stage(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = six_files(cx).await;
    cx.simulate_resize(size(px(1480.), px(1400.)));
    draw(cx);
    let stage_all = cx.debug_bounds("stage-all").expect("Stage all");
    let pointer = point(stage_all.right() - px(3.), stage_all.center().y);
    double_click_stage_all(&app, cx, pointer).await;
}

/// The icon-only Stage all of a narrow inspector stands where the row's
/// Unstage will, whole.
#[gpui::test]
async fn a_double_click_on_the_icon_only_stage_all_writes_one_stage(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = six_files(cx).await;
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    // The heading's label gives way before a row's Unstage does, so the
    // two meet at a width the text's metrics decide; narrower, the rows
    // draw no control for a second press to reach.
    let form = (461..1480).step_by(8).find(|width| {
        cx.simulate_resize(size(px(*width as f32), px(1700.)));
        draw(cx);
        draw(cx);
        cx.debug_bounds("stage-all")
            .is_some_and(|action| action.size.width <= action.size.height)
            && cx.debug_bounds("working-stage-1").is_some()
            && row_in_view(cx, 4)
    });
    assert!(
        form.is_some(),
        "a width with the icon-only Stage all and a row's Unstage"
    );
    let stage_all = cx.debug_bounds("stage-all").expect("Stage all");
    double_click_stage_all(&app, cx, stage_all.center()).await;
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A press that stays down on the copy of a row in flight, over its
/// Stage or Unstage, lights nothing: the copy is a picture of the row.
/// The same press on the row's own Stage, before the row left, paints
/// the shared pressed fill, so the fill looked for is the one a press
/// paints. The copy's is told by the band it is masked to (`row_shown`).
/// The kit gave the picture's control that fill too.
#[gpui::test]
async fn a_press_on_the_travelling_rows_control_draws_no_pressed_fill(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = six_files(cx).await;
    cx.update(|_, cx| crate::appearance::ThemeChoice::Midnight.apply(None, cx));
    draw(cx);
    let pressed: Hsla = cx.read(|cx| {
        let p = crate::appearance::palette(cx);
        appearance::gpui_rgba(p.control_fill(p.selected)).into()
    });
    // How many quads the last frame filled with the pressed fill, under a
    // mask no taller than `tallest` where it is given.
    let lit = |cx: &mut VisualTestContext, tallest: Option<Pixels>| {
        cx.update(|window, _| {
            let tallest = tallest.map(|height| f32::from(height) * window.scale_factor() + 1.);
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| {
                    quad.background.as_solid() == Some(pressed)
                        && tallest.is_none_or(|tallest| {
                            quad.content_mask.bounds.size.height.as_f32() <= tallest
                        })
                })
                .count()
        })
    };
    // [Staged 2, alpha, beta, Unstaged 4, delta, epsilon, gamma, zeta]
    let pointer = cx
        .debug_bounds("working-stage-5")
        .expect("epsilon's Stage")
        .center();
    cx.simulate_mouse_down(pointer, gpui::MouseButton::Left, Modifiers::default());
    draw(cx);
    assert!(lit(cx, None) > 0, "a press lights the row's own Stage");
    cx.simulate_mouse_up(pointer, gpui::MouseButton::Left, Modifiers::default());
    let write = app
        .update(cx, |app, _| app.operation_task.take())
        .expect("the write");
    write.await;
    rows_arrived(&app, cx).await;
    assert_eq!(flying(&app, cx), Some(3));
    draw(cx);
    let copy = row(cx, 3);
    assert!(copy.contains(&pointer), "the copy starts under the pointer");
    cx.simulate_mouse_down(pointer, gpui::MouseButton::Left, Modifiers::default());
    draw(cx);
    assert_eq!(
        lit(cx, Some(copy.size.height)),
        0,
        "the copy's control lit up under the press"
    );
}

/// The Working list's offset.
fn list_offset(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) -> Pixels {
    app.read_with(cx, |app, _| {
        app.working_scroll.0.borrow().base_handle.offset().y
    })
}

/// Whether the row at `position` is drawn whole inside the Working list.
fn row_in_view(cx: &mut VisualTestContext, position: usize) -> bool {
    let pane = cx.debug_bounds("working-pane").expect("the list");
    let selector: &'static str = format!("working-row-{position}").leak();
    cx.debug_bounds(selector)
        .is_some_and(|row| row.top() >= pane.top() && row.bottom() <= pane.bottom())
}

/// The cursor on row 5 and the person scrolled down to row 50, whose
/// Stage they press: the list stays where they put it, and the row and
/// its Staged confirmation stay in view. The write's own read once
/// centred the cursor's row, so the list jumped back to row 5.
#[gpui::test]
async fn a_stage_with_the_cursor_scrolled_away_keeps_the_lists_offset(cx: &mut TestAppContext) {
    // [Staged 40, f00…f39, Unstaged 20, f40…f59], so that f48 at row 50
    // lands at row 41, in the same view.
    let (_fixture, app, cx) = long_list(cx, 40, 20).await;
    let cursor_row = row(cx, 5).center();
    cx.simulate_click(cursor_row, Modifiers::default());
    rows_arrived(&app, cx).await;
    draw(cx);
    let cursor = app.read_with(cx, |app, _| app.working_selected);
    assert!(cursor.is_some(), "the cursor on row 5");
    scroll_list(&app, cx, 40);
    assert!(
        !row_in_view(cx, 5) && row_in_view(cx, 41) && row_in_view(cx, 50),
        "scrolled away from the cursor, rows 41 and 50 shown"
    );
    let offset = list_offset(&app, cx);
    toggle(&app, cx, 50).await;
    draw(cx);
    assert_eq!(flying(&app, cx), Some(41), "f48 flies to row 41 in view");
    assert_eq!(list_offset(&app, cx), offset, "as the rows land");
    advance(cx, ROW_TRAVEL.as_millis() as u64);
    draw(cx);
    assert_eq!(list_offset(&app, cx), offset, "when the flight has ended");
    assert_eq!(
        app.read_with(cx, |app, _| app.working_selected),
        cursor,
        "the cursor stayed on its file"
    );
    assert!(row_in_view(cx, 41), "the pressed row is in view");
    let confirmed = cx.update(|_, cx| {
        let repository = app.read(cx).path.clone();
        crate::copy_feedback::confirmed(
            &workspace::confirmations::file(&repository, Path::new("f48.txt"), ChangeArea::Staged),
            cx,
        )
    });
    assert!(confirmed, "its Staged confirmation shows");
}

/// As above, where the row's write changes the rows' number: a partly
/// staged file's Unstaged row goes and its Staged row stays. The draw
/// that follows a change in their number brought the selected row into
/// view instead.
#[gpui::test]
async fn a_stage_that_changes_the_row_count_keeps_the_lists_offset_too(cx: &mut TestAppContext) {
    let (fixture, app, cx) = long_list(cx, 40, 20).await;
    let root = fixture.path().join("narrow");
    fixture_git(&root, &["add", "f48.txt"]);
    std::fs::write(root.join("f48.txt"), "edited\n").unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    rows_arrived(&app, cx).await;
    draw(cx);
    // [Staged 41, f00…f39, f48, Unstaged 20, its files], Git's status
    // listing f48, which it tracks, before the new files.
    let rows = app.read_with(cx, |app, _| app.working_rows.len());
    assert_eq!(rows, 63);
    let pressed = position_of(&app, cx, "f48.txt", ChangeArea::Unstaged);
    let cursor_row = row(cx, 5).center();
    cx.simulate_click(cursor_row, Modifiers::default());
    rows_arrived(&app, cx).await;
    draw(cx);
    scroll_list(&app, cx, pressed - 2);
    assert!(
        !row_in_view(cx, 5) && row_in_view(cx, pressed),
        "f48's Unstaged row shown, far from the cursor"
    );
    let offset = list_offset(&app, cx);
    toggle(&app, cx, pressed).await;
    assert_eq!(
        app.read_with(cx, |app, _| app.working_rows.len()),
        rows - 1,
        "the Unstaged row went"
    );
    draw(cx);
    draw(cx);
    assert_eq!(list_offset(&app, cx), offset);
    assert!(!row_in_view(cx, 5), "the list stayed away from the cursor");
}

/// The cursor on row 5 and the person scrolled down to row 45: a file
/// made outside the app changes the rows' number, and the watcher's
/// read leaves the list on the rows they were reading. The draw that
/// follows a change in their number brought the cursor's row back into
/// view instead, which only the person's own keys may do.
#[gpui::test]
async fn a_passive_read_that_changes_the_row_count_keeps_a_list_scrolled_from_its_cursor(
    cx: &mut TestAppContext,
) {
    // [Staged 40, f00…f39, Unstaged 20, f40…f59]
    let (fixture, app, cx) = long_list(cx, 40, 20).await;
    let cursor_row = row(cx, 5).center();
    cx.simulate_click(cursor_row, Modifiers::default());
    rows_arrived(&app, cx).await;
    draw(cx);
    let cursor = app.read_with(cx, |app, _| app.working_selected);
    assert!(cursor.is_some(), "the cursor on row 5");
    scroll_list(&app, cx, 45);
    assert!(
        !row_in_view(cx, 5) && row_in_view(cx, 45),
        "scrolled away from the cursor, row 45 shown"
    );
    let (offset, height) = (list_offset(&app, cx), row(cx, 45).size.height);
    // Named to sort above every other new file, so the rows the person
    // reads each move down one.
    std::fs::write(fixture.path().join("narrow/a.txt"), "a\n").unwrap();
    quietly_refreshed(&app, cx);
    draw(cx);
    draw(cx);
    assert_eq!(app.read_with(cx, |app, _| app.working_rows.len()), 63);
    assert!(!row_in_view(cx, 5), "the list stayed away from the cursor");
    assert_eq!(
        list_offset(&app, cx),
        offset - height,
        "the list follows the row at its top down one row"
    );
    assert_eq!(
        app.read_with(cx, |app, _| app.working_selected),
        cursor,
        "the cursor stayed on its file"
    );
}

/// The cursor on the last row drawn whole, in view: a file made outside
/// the app between the list's top row and the cursor's moves the row
/// past the foot of the list, and the read brings it back by the least
/// move, as it does when lists change.
#[gpui::test]
async fn a_passive_read_that_moves_a_cursor_in_view_keeps_it_in_view(cx: &mut TestAppContext) {
    // [Staged 40, f00…f39, Unstaged 60, f40…f99]
    let (fixture, app, cx) = long_list(cx, 40, 60).await;
    scroll_list(&app, cx, 45);
    let foot = (45..102)
        .rev()
        .find(|position| row_in_view(cx, *position))
        .expect("rows in view");
    let cursor_row = row(cx, foot).center();
    cx.simulate_click(cursor_row, Modifiers::default());
    rows_arrived(&app, cx).await;
    draw(cx);
    assert!(row_in_view(cx, foot), "the cursor on the foot's row");
    // f45a.txt sorts just after f45.txt, the row below the list's top.
    std::fs::write(fixture.path().join("narrow/f45a.txt"), "a\n").unwrap();
    quietly_refreshed(&app, cx);
    draw(cx);
    draw(cx);
    assert_eq!(app.read_with(cx, |app, _| app.working_rows.len()), 103);
    assert!(
        row_in_view(cx, foot + 1),
        "the cursor's row, one lower, is still in view"
    );
}

/// A read of the working state that a test starts after changing the
/// repository outside the app.
#[derive(Clone, Copy)]
enum ReadBy {
    /// The local watcher's, quietly.
    Watcher,
    /// Refresh's, aloud.
    Refresh,
}

/// Reads the working state by `read` and draws what lands.
async fn read_working(app: &Entity<GitTurtle>, cx: &mut VisualTestContext, read: ReadBy) {
    match read {
        ReadBy::Watcher => quietly_refreshed(app, cx),
        ReadBy::Refresh => {
            cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
            rows_arrived(app, cx).await;
        }
    }
    draw(cx);
    draw(cx);
}

/// Whether the row of `name` in `area` is drawn selected.
fn drawn_selected(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    name: &str,
    area: ChangeArea,
) -> bool {
    app.read_with(cx, |app, _| {
        let status = app.work_status.as_ref().expect("a status");
        let index = status
            .entries
            .iter()
            .position(|entry| entry.path.as_os_str() == std::ffi::OsStr::new(name))
            .expect(name);
        app.working_is_selected(index, area)
    })
}

/// Whether the cursor stands on the row of `name` in `area`.
fn cursor_stands_on(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    name: &str,
    area: ChangeArea,
) -> bool {
    app.read_with(cx, |app, _| {
        let status = app.work_status.as_ref().expect("a status");
        app.working_selected.is_some_and(|(index, at)| {
            at == area && status.entries[index].path.as_os_str() == std::ffi::OsStr::new(name)
        })
    })
}

/// One file leaves Unstaged for Staged outside the app, which keeps the
/// rows' number, and takes the cursor's row, in view, above the rows
/// shown: the file stays selected at its new row, and the list moves
/// only as far as shows it there, whole at the list's top. Its draw
/// compares the rows' number, so a passive read moved nothing and the
/// selected file left the list's view; a Refresh centred it.
async fn a_move_up_keeps_the_cursors_file_in_view(cx: &mut TestAppContext, read: ReadBy) {
    // [Staged 30, f00…f29, Unstaged 30, f30…f59]: f56 at row 58 goes to
    // row 31, far above the rows shown once the list has scrolled to it.
    let (fixture, app, cx) = long_list(cx, 30, 30).await;
    scroll_list(&app, cx, 50);
    assert!(row_in_view(cx, 58) && !row_in_view(cx, 31), "row 58 shown");
    let cursor_row = row(cx, 58).center();
    cx.simulate_click(cursor_row, Modifiers::default());
    rows_arrived(&app, cx).await;
    draw(cx);
    assert!(drawn_selected(&app, cx, "f56.txt", ChangeArea::Unstaged));
    fixture_git(&fixture.path().join("narrow"), &["add", "f56.txt"]);
    read_working(&app, cx, read).await;
    assert_eq!(app.read_with(cx, |app, _| app.working_rows.len()), 62);
    let landed = position_of(&app, cx, "f56.txt", ChangeArea::Staged);
    assert!(cursor_stands_on(&app, cx, "f56.txt", ChangeArea::Staged));
    assert!(
        drawn_selected(&app, cx, "f56.txt", ChangeArea::Staged),
        "the file stays selected at its new row"
    );
    assert!(row_in_view(cx, landed), "the new row {landed} is in view");
    let pane = cx.debug_bounds("working-pane").expect("the list");
    assert!(
        (row(cx, landed).top() - pane.top()).abs() <= px(1.),
        "by the least move: {:?} in {pane:?}",
        row(cx, landed)
    );
    // A Shift range goes on from the row the file is on now.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| app.extend_working_selection(true, window, cx))
    });
    assert!(
        drawn_selected(&app, cx, "f56.txt", ChangeArea::Staged)
            && drawn_selected(&app, cx, "f30.txt", ChangeArea::Unstaged),
        "the range starts at the file's new row"
    );
}

#[gpui::test]
async fn a_passive_move_up_keeps_the_cursors_file_in_view(cx: &mut TestAppContext) {
    a_move_up_keeps_the_cursors_file_in_view(cx, ReadBy::Watcher).await;
}

#[gpui::test]
async fn a_refreshed_move_up_keeps_the_cursors_file_in_view(cx: &mut TestAppContext) {
    a_move_up_keeps_the_cursors_file_in_view(cx, ReadBy::Refresh).await;
}

/// As above, the other way: a file leaves Staged for Unstaged, below the
/// rows shown, and lands whole at the list's foot.
async fn a_move_down_keeps_the_cursors_file_in_view(cx: &mut TestAppContext, read: ReadBy) {
    // [Staged 50, f00…f49, Unstaged 10, f50…f59]: f01 at row 2 goes among
    // the new files, below the rows the list shows at its top.
    let (fixture, app, cx) = long_list(cx, 50, 10).await;
    let cursor_row = row(cx, 2).center();
    cx.simulate_click(cursor_row, Modifiers::default());
    rows_arrived(&app, cx).await;
    draw(cx);
    fixture_git(
        &fixture.path().join("narrow"),
        &["reset", "--quiet", "--", "f01.txt"],
    );
    read_working(&app, cx, read).await;
    assert_eq!(app.read_with(cx, |app, _| app.working_rows.len()), 62);
    let landed = position_of(&app, cx, "f01.txt", ChangeArea::Unstaged);
    assert!(cursor_stands_on(&app, cx, "f01.txt", ChangeArea::Unstaged));
    assert!(
        drawn_selected(&app, cx, "f01.txt", ChangeArea::Unstaged),
        "the file stays selected at its new row"
    );
    assert!(row_in_view(cx, landed), "the new row {landed} is in view");
    let pane = cx.debug_bounds("working-pane").expect("the list");
    assert!(
        (row(cx, landed).bottom() - pane.bottom()).abs() <= px(1.),
        "by the least move: {:?} in {pane:?}",
        row(cx, landed)
    );
}

#[gpui::test]
async fn a_passive_move_down_keeps_the_cursors_file_in_view(cx: &mut TestAppContext) {
    a_move_down_keeps_the_cursors_file_in_view(cx, ReadBy::Watcher).await;
}

#[gpui::test]
async fn a_refreshed_move_down_keeps_the_cursors_file_in_view(cx: &mut TestAppContext) {
    a_move_down_keeps_the_cursors_file_in_view(cx, ReadBy::Refresh).await;
}

/// A change outside the app moves a file out from above the rows being
/// read, the list scrolled away from the cursor: Refresh keeps those
/// rows in place, as the watcher's read does, the list following the row
/// at its top. The rows' number stays, so nothing else moved the list,
/// and the rows being read slid a row under the person.
#[gpui::test]
async fn a_refreshed_move_above_the_view_keeps_the_rows_being_read(cx: &mut TestAppContext) {
    // [Staged 40, f00…f39, Unstaged 20, f40…f59]: f09 at row 10 leaves
    // for the new files, below the rows shown, so f19, at the list's top
    // on row 20, goes up to row 19.
    let (fixture, app, cx) = long_list(cx, 40, 20).await;
    let cursor_row = row(cx, 5).center();
    cx.simulate_click(cursor_row, Modifiers::default());
    rows_arrived(&app, cx).await;
    draw(cx);
    scroll_list(&app, cx, 20);
    assert!(
        !row_in_view(cx, 5) && row_in_view(cx, 20),
        "scrolled away from the cursor, row 20 shown"
    );
    let (offset, height) = (list_offset(&app, cx), row(cx, 20).size.height);
    fixture_git(
        &fixture.path().join("narrow"),
        &["reset", "--quiet", "--", "f09.txt"],
    );
    read_working(&app, cx, ReadBy::Refresh).await;
    assert_eq!(app.read_with(cx, |app, _| app.working_rows.len()), 62);
    assert_eq!(
        position_of(&app, cx, "f19.txt", ChangeArea::Staged),
        19,
        "f19 went up a row"
    );
    assert_eq!(
        list_offset(&app, cx),
        offset + height,
        "the list follows the row at its top up one row"
    );
    assert!(!row_in_view(cx, 5), "the list stayed away from the cursor");
}

/// The person scrolled the list away from the cursor's row, and its
/// file changes group outside the app: the file stays selected, and the
/// list stays where they put it, whichever read finds the change.
async fn a_move_of_a_file_scrolled_away_from_keeps_the_list(cx: &mut TestAppContext, read: ReadBy) {
    // [Staged 45, f00…f44, Unstaged 15, f45…f59]: f58 at row 60 goes to
    // row 46, below the rows the list shows at its top.
    let (fixture, app, cx) = long_list(cx, 45, 15).await;
    scroll_list(&app, cx, 50);
    let cursor_row = row(cx, 60).center();
    cx.simulate_click(cursor_row, Modifiers::default());
    rows_arrived(&app, cx).await;
    draw(cx);
    scroll_list(&app, cx, 0);
    assert!(!row_in_view(cx, 60), "scrolled away from the cursor");
    let offset = list_offset(&app, cx);
    fixture_git(&fixture.path().join("narrow"), &["add", "f58.txt"]);
    read_working(&app, cx, read).await;
    assert_eq!(app.read_with(cx, |app, _| app.working_rows.len()), 62);
    let landed = position_of(&app, cx, "f58.txt", ChangeArea::Staged);
    assert_eq!(landed, 46, "f58 goes among the staged files");
    assert!(!row_in_view(cx, landed), "and out of the rows shown");
    assert_eq!(list_offset(&app, cx), offset, "the list stayed");
    assert!(
        drawn_selected(&app, cx, "f58.txt", ChangeArea::Staged),
        "the file stays selected at its new row"
    );
}

#[gpui::test]
async fn a_passive_move_of_a_file_scrolled_away_from_keeps_the_list(cx: &mut TestAppContext) {
    a_move_of_a_file_scrolled_away_from_keeps_the_list(cx, ReadBy::Watcher).await;
}

#[gpui::test]
async fn a_refreshed_move_of_a_file_scrolled_away_from_keeps_the_list(cx: &mut TestAppContext) {
    a_move_of_a_file_scrolled_away_from_keeps_the_list(cx, ReadBy::Refresh).await;
}

/// The person scrolled the list away from the cursor's row and Refresh
/// finds nothing new: the list stays where they put it, the cursor stays
/// on its file, and Refresh still reports what it read. A Refresh with
/// unchanged entries centred the cursor's row.
#[gpui::test]
async fn a_refresh_that_finds_nothing_new_scrolls_nothing(cx: &mut TestAppContext) {
    // [Staged 40, f00…f39, Unstaged 20, f40…f59]
    let (_fixture, app, cx) = long_list(cx, 40, 20).await;
    let cursor_row = row(cx, 5).center();
    cx.simulate_click(cursor_row, Modifiers::default());
    rows_arrived(&app, cx).await;
    draw(cx);
    let cursor = app.read_with(cx, |app, _| app.working_selected);
    assert!(cursor.is_some(), "the cursor on row 5");
    scroll_list(&app, cx, 45);
    assert!(
        !row_in_view(cx, 5) && row_in_view(cx, 45),
        "scrolled away from the cursor, row 45 shown"
    );
    let offset = list_offset(&app, cx);
    app.update(cx, |app, _| app.status = "Before the read".into());
    read_working(&app, cx, ReadBy::Refresh).await;
    assert_eq!(list_offset(&app, cx), offset, "the list stayed");
    assert!(!row_in_view(cx, 5), "away from the cursor");
    assert_eq!(
        app.read_with(cx, |app, _| app.working_selected),
        cursor,
        "the cursor stayed on its file"
    );
    let (status, summary) = app.read_with(cx, |app, _| (app.status.clone(), app.working_summary()));
    assert!(
        status.starts_with(&summary),
        "Refresh reports what it read: {status:?}, {summary:?}"
    );
}

/// The cursor's row in view, which the write moves out of it: the list
/// centres the row where it lands, with context around it, as it decided
/// for a row the person could see.
#[gpui::test]
async fn a_stage_of_the_cursors_row_in_view_centres_it_where_it_lands(cx: &mut TestAppContext) {
    // [Staged 30, f00…f29, Unstaged 30, f30…f59]: f56 at row 58 lands at
    // row 31, far above the rows shown once the list has scrolled to it.
    let (_fixture, app, cx) = long_list(cx, 30, 30).await;
    scroll_list(&app, cx, 50);
    assert!(row_in_view(cx, 58) && !row_in_view(cx, 31), "row 58 shown");
    let cursor_row = row(cx, 58).center();
    cx.simulate_click(cursor_row, Modifiers::default());
    rows_arrived(&app, cx).await;
    draw(cx);
    let offset = list_offset(&app, cx);
    toggle(&app, cx, 58).await;
    draw(cx);
    advance(cx, ROW_TRAVEL.as_millis() as u64);
    draw(cx);
    assert_ne!(list_offset(&app, cx), offset, "the list moved to the row");
    assert!(row_in_view(cx, 31), "the cursor's row lands in view");
    let (landed, pane) = (
        row(cx, 31),
        cx.debug_bounds("working-pane").expect("the list"),
    );
    assert!(
        (landed.center().y - pane.center().y).abs() < landed.size.height,
        "centred: row {landed:?} in {pane:?}"
    );
}

/// A write's own read keeps the selected file selected at its new row,
/// as a read from outside the app does, and a Shift range goes on from
/// there. Keyed by its group, the selection left with the row.
#[gpui::test]
async fn an_unstage_keeps_the_cursors_file_selected_where_it_lands(cx: &mut TestAppContext) {
    // [Staged 50, f00…f49, Unstaged 10, f50…f59]: f01 at row 2 lands
    // first among the new files, ahead of f50.
    let (_fixture, app, cx) = long_list(cx, 50, 10).await;
    let cursor_row = row(cx, 2).center();
    cx.simulate_click(cursor_row, Modifiers::default());
    rows_arrived(&app, cx).await;
    draw(cx);
    toggle(&app, cx, 2).await;
    draw(cx);
    advance(cx, ROW_TRAVEL.as_millis() as u64);
    draw(cx);
    assert!(cursor_stands_on(&app, cx, "f01.txt", ChangeArea::Unstaged));
    assert!(
        drawn_selected(&app, cx, "f01.txt", ChangeArea::Unstaged),
        "the file stays selected at its new row"
    );
    cx.update(|window, cx| {
        app.update(cx, |app, cx| app.extend_working_selection(true, window, cx))
    });
    assert!(
        drawn_selected(&app, cx, "f01.txt", ChangeArea::Unstaged)
            && drawn_selected(&app, cx, "f50.txt", ChangeArea::Unstaged),
        "the range starts at the file's new row"
    );
}

/// The quiet read a write asks for as it ends moves the list no further
/// than it did: the rows being read stay in place, though the cursor's
/// file moves out of them, and only its selection goes with it. The
/// least move is for reads from outside the app.
#[gpui::test]
async fn a_writes_quiet_read_leaves_the_list_on_the_rows_being_read(cx: &mut TestAppContext) {
    // [Staged 30, f00…f29, Unstaged 30, f30…f59]: f56 at row 58 goes to
    // row 31, above the rows shown once the list has scrolled to it.
    let (fixture, app, cx) = long_list(cx, 30, 30).await;
    scroll_list(&app, cx, 50);
    let cursor_row = row(cx, 58).center();
    cx.simulate_click(cursor_row, Modifiers::default());
    rows_arrived(&app, cx).await;
    draw(cx);
    let (offset, height) = (list_offset(&app, cx), row(cx, 58).size.height);
    // Stop native filesystem notifications before staging so a racing
    // external watcher read (`after_write: false`) cannot land ahead of
    // the write-triggered quiet read being tested.
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    cx.update(|_, cx| app.update(cx, |app, _| app.automatic.reset()));
    fixture_git(&fixture.path().join("narrow"), &["add", "f56.txt"]);
    cx.update(|_, cx| {
        app.update(cx, |app, _| app.automatic.hold_quiet_reads(false));
    });
    quietly_read(
        &app,
        cx,
        crate::local_refresh::LocalChange {
            worktree: true,
            after_write: true,
            ..Default::default()
        },
    );
    draw(cx);
    draw(cx);
    let landed = position_of(&app, cx, "f56.txt", ChangeArea::Staged);
    assert!(
        drawn_selected(&app, cx, "f56.txt", ChangeArea::Staged),
        "the file stays selected at its new row"
    );
    assert!(!row_in_view(cx, landed), "the list did not go to the row");
    assert!(
        (list_offset(&app, cx) - offset).abs() <= height,
        "it stayed on the rows being read"
    );
}

/// Stage all pressed with the cursor scrolled away: a cursor the person
/// could not see has no say in how far the list moves, which by the
/// least move shows the heading that confirms, whole at the foot of the
/// list, rather than centring the cursor and losing the heading.
#[gpui::test]
async fn a_stage_all_with_the_cursor_scrolled_away_shows_its_heading(cx: &mut TestAppContext) {
    // [Staged 10, f00…f09, Unstaged 40, f10…f49]
    let (_fixture, app, cx) = long_list(cx, 10, 40).await;
    let cursor_row = row(cx, 2).center();
    cx.simulate_click(cursor_row, Modifiers::default());
    rows_arrived(&app, cx).await;
    draw(cx);
    scroll_list(&app, cx, 8);
    assert!(
        !row_in_view(cx, 2) && row_in_view(cx, 11),
        "the heading shown"
    );
    let stage_all = cx.debug_bounds("stage-all").expect("Stage all");
    cx.simulate_click(stage_all.center(), Modifiers::default());
    let write = app
        .update(cx, |app, _| app.operation_task.take())
        .expect("the write");
    write.await;
    rows_arrived(&app, cx).await;
    draw(cx);
    draw(cx);
    // [Staged 50, f00…f49, Unstaged 0]: the heading is the last row.
    assert!(
        row_in_view(cx, 51),
        "the confirming heading is whole in the list"
    );
    let pane = cx.debug_bounds("working-pane").expect("the list");
    assert!(
        (row(cx, 51).bottom() - pane.bottom()).abs() <= px(1.),
        "by the least move, at the list's foot"
    );
}

/// The cursor's own row in flight: the list draws a slot at its landing
/// and the copy above it, so the copy would be the only row that tells
/// assistive technology it is the list's focused item, inside the node
/// `working-travelling-row` hides. The copy claims nothing, and the row
/// the list draws where it lands does. The test platform builds no
/// accessibility tree and GPUI keeps the claim to itself, so this reads
/// the decision each row is drawn with.
#[gpui::test]
async fn the_cursors_row_claims_assistive_focus_only_where_it_lands(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working(cx, false).await;
    // [Staged 2, alpha, beta, Unstaged 1, notes]: the cursor on notes.txt,
    // which goes with its file to its new group.
    let cursor_row = row(cx, 4).center();
    cx.simulate_click(cursor_row, Modifiers::default());
    rows_arrived(&app, cx).await;
    draw(cx);
    toggle(&app, cx, 4).await;
    draw(cx);
    assert_eq!(flying(&app, cx), Some(3), "notes.txt flies to its slot");
    let cursor = app.read_with(cx, |app, _| app.working_selected.expect("the cursor"));
    assert!(
        app.read_with(cx, |app, _| matches!(
            app.working_rows[3],
            workspace::WorkingRow::File(index, ChangeArea::Staged) if index == cursor.0
        )),
        "the cursor went with its file to the row in flight"
    );
    let claims = |cx: &mut VisualTestContext, picture| {
        app.read_with(cx, |app, _| {
            app.working_row_claims_focus(cursor.0, cursor.1, picture)
        })
    };
    assert!(!claims(cx, true), "the travelling copy claims nothing");
    assert!(claims(cx, false), "the row in its slot claims the focus");
}

/// What the last frame painted over the heading at row `heading`: each
/// quad's part inside it, clipped as it is drawn, with its fill and
/// border, in a stable order. A part thinner than half a device pixel,
/// an edge two snapped bounds share, is no cover.
fn painted_over(cx: &mut VisualTestContext, heading: usize) -> Vec<String> {
    let heading = row(cx, heading);
    cx.update(|window, _| {
        let heading = heading.scale(window.scale_factor());
        let mut painted: Vec<_> = window
            .painted_quads()
            .into_iter()
            .filter_map(|quad| {
                let shown = quad
                    .bounds
                    .intersect(&quad.content_mask.bounds)
                    .intersect(&heading);
                (shown.size.width.as_f32() > 0.5 && shown.size.height.as_f32() > 0.5).then(|| {
                    format!(
                        "{shown:?} {:?} {:?} {:?}",
                        quad.background, quad.border_color, quad.border_widths
                    )
                })
            })
            .collect();
        painted.sort();
        painted
    })
}

/// How tall a part of the travelling row, drawn at `travelling`, the last
/// frame painted, in device pixels: the clipped height of the row's own
/// fill, the quad that spans its bounds under a mask no taller than the
/// row. Only the travelling row is drawn under such a mask, the band of
/// the list's clip it may show in; a row or a heading the list lays out
/// in the same place, as beta takes alpha's in the first frame of
/// alpha's flight, is drawn under the list's whole clip.
fn row_shown(cx: &mut VisualTestContext, travelling: Bounds<Pixels>) -> f32 {
    cx.update(|window, _| {
        let travelling = travelling.scale(window.scale_factor());
        let near = |a: gpui_kit::ScaledPixels, b: gpui_kit::ScaledPixels| {
            (a.as_f32() - b.as_f32()).abs() <= 1.
        };
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| {
                !quad.background.is_transparent()
                    && quad.content_mask.bounds.size.height.as_f32()
                        <= travelling.size.height.as_f32() + 1.
                    && near(quad.bounds.top(), travelling.top())
                    && near(quad.bounds.bottom(), travelling.bottom())
                    && near(quad.bounds.left(), travelling.left())
                    && near(quad.bounds.right(), travelling.right())
            })
            .map(|quad| {
                quad.bounds
                    .intersect(&quad.content_mask.bounds)
                    .size
                    .height
                    .as_f32()
            })
            .fold(0., f32::max)
    })
}

/// How much of the band from `top` to `bottom` lies inside `clip`'s
/// height and outside every one of `covers`, in device pixels at `scale`.
fn uncovered_height(
    (top, bottom): (Pixels, Pixels),
    clip: Bounds<Pixels>,
    covers: &[Bounds<Pixels>],
    scale: f32,
) -> f32 {
    let mut parts = vec![(top.max(clip.top()), bottom.min(clip.bottom()))];
    for cover in covers {
        parts = parts
            .into_iter()
            .flat_map(|(start, end)| {
                [
                    (start, end.min(cover.top())),
                    (start.max(cover.bottom()), end),
                ]
            })
            .filter(|(start, end)| start < end)
            .collect();
    }
    parts
        .iter()
        .fold(0., |sum, (start, end)| sum + f32::from(*end - *start))
        * scale
}

/// What [`assert_headings_on_top`] saw: how many frames drew the flight,
/// the list's viewport, and the place and bounds of each section heading
/// the list drew.
struct Flown {
    frames: usize,
    viewport: Bounds<Pixels>,
    headings: Vec<(usize, Bounds<Pixels>)>,
}

/// Draws every frame of the flight under way, 16 ms apart, until it
/// lands, and then the list at rest. In every frame, the first included,
/// each section heading the list draws paints exactly what it paints at
/// rest, and the row shows all of itself that lies in the list's
/// viewport and under no heading: it passes above the rows and beneath
/// the headings, which stay whole and on top.
fn assert_headings_on_top(app: &Entity<GitTurtle>, cx: &mut VisualTestContext, at: &str) -> Flown {
    let scale = cx.update(|window, _| window.scale_factor());
    // The probe counts the frames the window draws, so none goes unread.
    app.update(cx, |app, _| {
        app.working_probe.line.set(workspace::ProbeLine::Watch)
    });
    let mut headings: Vec<usize> = Vec::new();
    let mut frames = Vec::new();
    while let Some(position) = flying(app, cx) {
        let index = frames.len();
        app.read_with(cx, |app, _| app.working_probe.frames.borrow_mut().clear());
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.draw(cx).clear(cx);
        });
        let drawn = app.read_with(cx, |app, _| app.working_probe.frames.borrow().len());
        assert_eq!(drawn, 1, "{at}, frame {index}: one frame drawn");
        if index == 0 {
            // The list's layout is final in the first frame.
            let rows = app.read_with(cx, |app, _| app.working_rows.clone());
            headings = (0..rows.len())
                .filter(|&place| {
                    matches!(rows[place], workspace::WorkingRow::Heading(..))
                        && cx
                            .debug_bounds(format!("working-row-{place}").leak())
                            .is_some()
                })
                .collect();
            assert!(!headings.is_empty(), "{at}: the list draws a heading");
        }
        let viewport = app.read_with(cx, |app, _| {
            app.working_scroll.0.borrow().base_handle.bounds()
        });
        let travelling = row(cx, position);
        let covers: Vec<_> = headings.iter().map(|&heading| row(cx, heading)).collect();
        let expected = uncovered_height(
            (travelling.top(), travelling.bottom()),
            viewport,
            &covers,
            scale,
        );
        let shown = row_shown(cx, travelling);
        assert!(
            (shown - expected).abs() <= 1.,
            "{at}, frame {index}: the row at {travelling:?} shows {shown} device px, \
             expected {expected} in {viewport:?} under the headings {covers:?}"
        );
        let painted: Vec<_> = headings
            .iter()
            .map(|&heading| painted_over(cx, heading))
            .collect();
        frames.push((travelling, viewport, painted));
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.executor().run_until_parked();
    }
    app.update(cx, |app, _| {
        app.working_probe.line.set(workspace::ProbeLine::Off)
    });
    draw(cx);
    let rest: Vec<_> = headings
        .iter()
        .map(|&heading| painted_over(cx, heading))
        .collect();
    for (index, (travelling, _, painted)) in frames.iter().enumerate() {
        for ((heading, painted), rest) in headings.iter().zip(painted).zip(&rest) {
            assert!(
                painted == rest,
                "{at}, frame {index} of {}: the row at {travelling:?} covers the heading \
                 at row {heading}, {:?}: painted\n{}\nwhere at rest\n{}",
                frames.len(),
                row(cx, *heading),
                painted.join("\n"),
                rest.join("\n")
            );
        }
    }
    let viewport = frames.first().map_or_else(Bounds::default, |frame| frame.1);
    Flown {
        frames: frames.len(),
        viewport,
        headings: headings
            .iter()
            .map(|&heading| (heading, row(cx, heading)))
            .collect(),
    }
}

/// Draws every frame of the flight under way, 16 ms apart, cuts as
/// cleanly as [`assert_headings_on_top`], and says how many frames there
/// were, at least nine of the 150 ms.
fn assert_flight(app: &Entity<GitTurtle>, cx: &mut VisualTestContext, at: &str) -> Flown {
    let flown = assert_headings_on_top(app, cx, at);
    assert!(flown.frames >= 9, "{at}: flies for {} frames", flown.frames);
    flown
}

/// Stages or unstages the row at `position`, as [`toggle`] does, and
/// checks that it flies to `lands`.
async fn toggle_flying(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    position: usize,
    lands: usize,
) {
    toggle(app, cx, position).await;
    assert_eq!(
        flying(app, cx),
        Some(lands),
        "row {position} lands at {lands}"
    );
}

/// Stages or unstages the row at `position` with no flight, as reduced
/// motion does, to set the list back between sizes.
async fn toggle_still(app: &Entity<GitTurtle>, cx: &mut VisualTestContext, position: usize) {
    cx.update(|_, cx| cx.set_reduce_motion(true));
    toggle(app, cx, position).await;
    cx.update(|_, cx| cx.set_reduce_motion(false));
    draw(cx);
    assert_eq!(flying(app, cx), None);
}

/// The section headings are not rows: a travelling row passes beneath
/// them, and they stay whole and on top in every frame of its flight, at
/// 13 and 18 pt. Staging notes.txt draws it first where it stood, which
/// the Unstaged heading now takes, and it rises from beneath the heading
/// into its slot; unstaging alpha.txt sends it down past beta and notes
/// and beneath the Unstaged heading to the foot of the list. The row
/// was drawn over the heading, covering it whole in the first frame.
#[gpui::test]
async fn a_travelling_row_passes_beneath_the_section_headings(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working(cx, false).await;
    // At 18 pt a taller window keeps every row in view.
    for (text, height) in [(13, 980.), (18, 1300.)] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(1480.), px(height)));
        draw(cx);
        assert!(row(cx, 4).bottom() <= cx.debug_bounds("working-pane").unwrap().bottom());
        // [Staged 2, alpha, beta, Unstaged 1, notes]
        toggle_flying(&app, cx, 4, 3).await;
        // [Staged 3, alpha, beta, notes, Unstaged 0]
        let flown = assert_flight(&app, cx, &format!("{text} pt, notes"));
        assert_eq!(flown.headings.len(), 2);
        toggle_flying(&app, cx, 1, 4).await;
        // [Staged 2, beta, notes, Unstaged 1, alpha]
        assert_flight(&app, cx, &format!("{text} pt, alpha"));
        // Back as it was for the next size.
        toggle_still(&app, cx, 4).await;
        toggle_still(&app, cx, 3).await;
    }
}

/// A heading the list's edge cuts stays on top of the travelling row
/// too, in the part the list shows, at 13 and 18 pt: with eight files
/// staged and eight not, and the list scrolled so the Unstaged heading
/// lands 15 px past its top edge, a08 leaves Staged from beneath it
/// and drops into Unstaged; scrolled so the heading lands 15 px past
/// its bottom edge, a08 goes back from beneath it into Staged.
#[gpui::test]
async fn a_heading_the_lists_edge_cuts_stays_on_top(cx: &mut TestAppContext) {
    let staged_names: Vec<String> = (1..=8).map(|index| format!("a{index:02}.txt")).collect();
    let unstaged_names: Vec<String> = (1..=8).map(|index| format!("b{index:02}.txt")).collect();
    let staged_entries: Vec<(&str, &[u8])> = staged_names
        .iter()
        .map(|name| (name.as_str(), b"file\n".as_slice()))
        .collect();
    let unstaged_entries: Vec<(&str, &[u8])> = unstaged_names
        .iter()
        .map(|name| (name.as_str(), b"file\n".as_slice()))
        .collect();
    let (_fixture, app, cx) = open_history_window_populated(
        cx,
        &staged_entries,
        &unstaged_entries,
        size(px(1480.), px(980.)),
    )
    .await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    rows_arrived(&app, cx).await;
    // [Staged 8, a01…a08, Unstaged 8, b01…b08]
    assert_eq!(app.read_with(cx, |app, _| app.working_rows.len()), 18);
    let scroll_to = |cx: &mut VisualTestContext, offset: Pixels| {
        app.update(cx, |app, _| {
            app.working_scroll
                .0
                .borrow()
                .base_handle
                .set_offset(point(px(0.), offset))
        });
        cx.update(|window, _| window.refresh());
        draw(cx);
    };
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(1480.), px(980.)));
        draw(cx);
        let height = row(cx, 0).size.height;
        // The Unstaged heading will take a08's place, 15 px past the
        // list's top edge.
        scroll_to(cx, -(height * 8. + px(15.)));
        toggle_flying(&app, cx, 8, 9).await;
        // [Staged 7, a01…a07, Unstaged 9, a08, b01…b08]
        let flown = assert_flight(&app, cx, &format!("{text} pt, a08 from Staged"));
        let (_, heading) = *flown
            .headings
            .iter()
            .find(|(place, _)| *place == 8)
            .expect("the Unstaged heading is drawn");
        assert!(
            heading.top() < flown.viewport.top() && heading.bottom() > flown.viewport.top(),
            "{text} pt: the list's top edge cuts the heading {heading:?}, {:?}",
            flown.viewport
        );
        // The Unstaged heading will take a08's place, 15 px past the
        // list's bottom edge.
        let viewport = flown.viewport.size.height;
        scroll_to(cx, viewport - height * 10. + px(15.));
        toggle_flying(&app, cx, 9, 8).await;
        // [Staged 8, a01…a08, Unstaged 8, b01…b08]
        let flown = assert_flight(&app, cx, &format!("{text} pt, a08 from Unstaged"));
        let (_, heading) = *flown
            .headings
            .iter()
            .find(|(place, _)| *place == 9)
            .expect("the Unstaged heading is drawn");
        assert!(
            heading.top() < flown.viewport.bottom() && heading.bottom() > flown.viewport.bottom(),
            "{text} pt: the list's bottom edge cuts the heading {heading:?}, {:?}",
            flown.viewport
        );
        scroll_to(cx, px(0.));
    }
}

/// With Directories on, a travelling row passes above the directory
/// rows, which are rows, and beneath the section headings, at 13 and 18
/// pt: notes.txt rises from below the list's last row and beneath the
/// Unstaged heading, and alpha.txt drops past beta and notes, beneath
/// the Unstaged heading and over the repository root's directory row
/// below it.
#[gpui::test]
async fn a_travelling_row_passes_above_directory_rows(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working(cx, false).await;
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.working_selection.grouped = true;
            app.filter_working_paths(window, cx);
        })
    });
    rows_arrived(&app, cx).await;
    // A taller window keeps every row in view.
    cx.simulate_resize(size(px(1480.), px(1300.)));
    draw(cx);
    let directory = |app: &Entity<GitTurtle>, cx: &mut VisualTestContext, place: usize| {
        app.read_with(cx, |app, _| {
            matches!(
                app.working_rows[place],
                workspace::WorkingRow::Directory(..)
            )
        })
    };
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        draw(cx);
        // [Staged 2, root, alpha, beta, Unstaged 1, root, notes]
        assert_eq!(app.read_with(cx, |app, _| app.working_rows.len()), 7);
        assert!(directory(&app, cx, 1) && directory(&app, cx, 5));
        assert!(row(cx, 6).bottom() <= cx.debug_bounds("working-pane").unwrap().bottom());
        toggle_flying(&app, cx, 6, 4).await;
        // [Staged 3, root, alpha, beta, notes, Unstaged 0]
        assert_flight(&app, cx, &format!("{text} pt, notes"));
        toggle_flying(&app, cx, 2, 6).await;
        // [Staged 2, root, beta, notes, Unstaged 1, root, alpha]
        assert!(directory(&app, cx, 5));
        assert_flight(&app, cx, &format!("{text} pt, alpha"));
        toggle_still(&app, cx, 6).await;
        toggle_still(&app, cx, 4).await;
    }
}

/// With a path filter set, staging a row leaves the list as it was until
/// the filter's new rows land. In the frames before the filter's worker
/// answers every row stays where it was, the Staged heading included,
/// no "Filtering working paths…" line opens above them and the commit
/// action keeps its label; then the row travels from where it stood,
/// as it does without a filter. The list emptied for those frames, and
/// the line pushed the heading 21 px down, before the flight began.
#[gpui::test]
async fn a_filtered_list_holds_its_rows_until_the_new_ones_land(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working(cx, false).await;
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.working_filter
                .update(cx, |input, cx| input.set_value(".txt", window, cx));
            app.filter_working_paths(window, cx);
        })
    });
    rows_arrived(&app, cx).await;
    draw(cx);
    // Every file matches: [Staged 2, alpha, beta, Unstaged 1, notes].
    assert_eq!(app.read_with(cx, |app, _| app.working_rows.len()), 5);
    let before: Vec<_> = (0..5).map(|position| row(cx, position)).collect();
    let label = app.read_with(cx, |app, cx| app.commit_action_label(cx));

    // The filter's worker waits until the frames before it are drawn.
    let held = app.update(cx, |app, _| app.file_paths.executor().hold());
    let control = cx.debug_bounds("working-stage-4").expect("notes' Stage");
    cx.simulate_click(control.center(), Modifiers::default());
    let write = app
        .update(cx, |app, _| app.operation_task.take())
        .expect("the write");
    write.await;
    // The write's status read arrives and asks the filter for rows.
    for _ in 0..8 {
        cx.executor().run_until_parked();
        if app.read_with(cx, |app, _| app.working_paths.pending) {
            break;
        }
        let tasks = app.update(cx, |app, _| {
            [app.task.take(), app.status_task.take()]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
        });
        for task in tasks {
            task.await;
        }
    }
    draw(cx);
    assert!(app.read_with(cx, |app, _| app.working_paths.pending));
    for (position, before) in before.iter().enumerate() {
        let selector: &'static str = format!("working-row-{position}").leak();
        assert_eq!(
            cx.debug_bounds(selector),
            Some(*before),
            "row {position} before the filter answers"
        );
    }
    assert!(
        cx.debug_bounds("working-filter-pending").is_none(),
        "no filtering line while rows are shown"
    );
    assert_eq!(
        app.read_with(cx, |app, cx| app.commit_action_label(cx)),
        label
    );
    // Their counts stay with them: two staged until the new rows land.
    assert_eq!(
        app.read_with(cx, |app, _| app.working_paths.staged_count),
        2
    );
    // Another read finds the same status meanwhile, as a quiet refresh
    // after the write's own read can: the row still waits for the rows
    // being prepared, which land it.
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    let read = app
        .update(cx, |app, _| app.status_task.take())
        .expect("the read");
    read.await;
    cx.executor().run_until_parked();
    app.read_with(cx, |app, _| {
        assert!(app.working_paths.pending);
        assert!(matches!(app.working_travel, RowTravel::Departed(_)));
    });

    drop(held);
    rows_arrived(&app, cx).await;
    assert_eq!(
        app.read_with(cx, |app, _| app.working_paths.staged_count),
        3
    );
    assert_eq!(flying(&app, cx), Some(3));
    draw(cx);
    // [Staged 3, alpha, beta, notes, Unstaged 0]: the heading has not
    // moved, and notes leaves from where it stood.
    assert_eq!(row(cx, 0), before[0]);
    assert_near("the first frame", row(cx, 3).top(), before[4].top());
    advance(cx, 150);
    assert_eq!(flying(&app, cx), None);
    assert_near("landed", row(cx, 3).top(), before[2].bottom());
}

/// A tab left while its list still shows the rows of an earlier status,
/// before the newer status's rows land, keeps none of them: they index
/// the earlier status, which the tab does not keep. Returning, the list
/// shows "Filtering working paths…" until its own rows land, here two
/// files after notes.txt's edit was discarded outside the app; the kept
/// rows read the newer status's two entries as three and drew notes from
/// past their end.
#[gpui::test]
async fn a_tab_left_before_new_rows_land_keeps_no_earlier_rows(cx: &mut TestAppContext) {
    let (fixture, app, cx) = working(cx, false).await;
    let root = fixture.path().join("narrow");
    let other = crate::views::tests::fixture_repository(fixture.path().join("other"))
        .path()
        .to_owned();
    let held = app.update(cx, |app, _| app.file_paths.executor().hold());
    fixture_git(&root, &["checkout", "--", "notes.txt"]);
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    for _ in 0..8 {
        cx.executor().run_until_parked();
        if app.read_with(cx, |app, _| app.working_paths.pending) {
            break;
        }
        let task = app.update(cx, |app, _| app.status_task.take());
        if let Some(task) = task {
            task.await;
        }
    }
    draw(cx);
    // The earlier rows stay on screen meanwhile.
    app.read_with(cx, |app, _| {
        assert!(app.working_paths.retains_rows());
        assert_eq!(app.working_rows.len(), 5);
        assert_eq!(app.work_status.as_ref().unwrap().entries.len(), 2);
    });
    assert!(cx.debug_bounds("working-row-4").is_some());

    cx.update(|window, cx| app.update(cx, |app, cx| app.open_repository_tab(other, window, cx)));
    drop(held);
    crate::views::tests::settle(&app, cx).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(0, window, cx)));
    draw(cx);
    app.read_with(cx, |app, _| {
        assert!(app.mode == WorkspaceMode::Working);
        assert!(!app.working_paths.retains_rows());
    });
    rows_arrived(&app, cx).await;
    draw(cx);
    // [Staged 2, alpha, beta, Unstaged 0]
    assert_eq!(app.read_with(cx, |app, _| app.working_rows.len()), 4);
    assert!(cx.debug_bounds("working-row-3").is_some());
    assert!(cx.debug_bounds("working-row-4").is_none());
}

/// Draws one frame, as the window draws one, and records under `at` what
/// it laid out and what the frames its layout asks for, which a test
/// window draws at once, laid out, after the frames the window drew since
/// the last.
fn one_frame(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    frames: &mut Vec<Frame>,
    at: String,
) {
    frames.extend(recorded(app, cx, &format!("before {at}")));
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
    frames.extend(recorded(app, cx, &at));
}

/// Where the list and the composer settle with the probe line drawn as
/// `line` says.
fn settled_under(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    line: workspace::ProbeLine,
) -> (Bounds<Pixels>, Bounds<Pixels>) {
    app.update(cx, |app, cx| {
        app.working_probe.line.set(line);
        cx.notify();
    });
    draw(cx);
    let settled = recorded(app, cx, "settled").pop().expect("a frame");
    (settled.list, settled.composer)
}

/// How [`write_frames`] presses a row's Stage or Unstage.
#[derive(Clone, Copy, Debug)]
enum Press {
    /// A click on it.
    Click,
    /// Enter, the control holding focus.
    Enter,
    /// Space, the control holding focus.
    Space,
}

/// Presses the Stage or Unstage control of `name`'s row in `area` as
/// `press` says and draws a frame for each step of the write, two where
/// a step can ask for another: the press, the write's outcome, its
/// status read, the rows that read produces, each 16 ms of the row's
/// flight; then the same for a quiet read of the same status, as the
/// local watcher's after a write. `as_it_ends` runs once the write has
/// run, before its reply lands, as a change made outside the app then
/// would.
async fn write_frames(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    name: &str,
    area: ChangeArea,
    press: Press,
    as_it_ends: impl FnOnce(),
    frames: &mut Vec<Frame>,
) {
    let what = format!("{name} from {area:?}");
    let selector: &'static str =
        format!("working-stage-{}", position_of(app, cx, name, area)).leak();
    let control = cx.debug_bounds(selector).expect(selector);
    // The rows wait for the frames before them to be drawn.
    let mut held = Some(app.update(cx, |app, _| app.file_paths.executor().hold()));
    let key = match press {
        Press::Click => {
            cx.simulate_click(control.center(), Modifiers::default());
            None
        }
        Press::Enter => Some("enter"),
        Press::Space => Some("space"),
    };
    if let Some(key) = key {
        let key = gpui::Keystroke::parse_with_os(key, crate::shortcuts::host_os()).unwrap();
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: key.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(gpui::KeyUpEvent { keystroke: key });
    }
    one_frame(app, cx, frames, format!("{what}: the press"));
    let write = app
        .update(cx, |app, _| app.operation_task.take())
        .expect("the write");
    // The write runs on the operation executor's thread, and its reply
    // lands only as its task is awaited below.
    app.read_with(cx, |app, _| app.operations.drain());
    as_it_ends();
    write.await;
    for read in ["its read", "a quiet read"] {
        if read == "a quiet read" {
            held = Some(app.update(cx, |app, _| app.file_paths.executor().hold()));
            cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
        }
        for step in 0..8 {
            one_frame(app, cx, frames, format!("{what}: {read} {step}"));
            one_frame(app, cx, frames, format!("{what}: {read} {step}, again"));
            let tasks = app.update(cx, |app, _| {
                [app.task.take(), app.status_task.take()]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
            });
            for task in tasks {
                task.await;
            }
            cx.executor().run_until_parked();
            // The status is read; its rows are being prepared.
            one_frame(app, cx, frames, format!("{what}: {read} {step}, read"));
            one_frame(
                app,
                cx,
                frames,
                format!("{what}: {read} {step}, read again"),
            );
            drop(held.take());
            app.update(cx, |app, _| app.file_paths.executor().drain());
            cx.executor().run_until_parked();
            let settled = app.read_with(cx, |app, _| {
                app.status_task.is_none()
                    && !app.working_paths.pending
                    && !matches!(app.working_travel, RowTravel::Departed(_))
            });
            if settled {
                break;
            }
        }
        for frame in 0..12 {
            one_frame(app, cx, frames, format!("{what}: {read}, frame {frame}"));
            cx.executor().advance_clock(Duration::from_millis(16));
            cx.executor().run_until_parked();
        }
        assert_eq!(flying(app, cx), None);
    }
}

/// A row's Stage and Unstage lay the list out in the same bounds in every
/// frame the window draws from the press to the row's landing, and
/// through the quiet read after it, at 13 and 18 pt: the frame the write
/// starts in, the one its outcome arrives in, the one its status read
/// arrives in, the one its rows land in and each frame of the flight.
/// Its rows and headings keep their number, so the list keeps its height
/// throughout, and the composer below it its place.
///
/// A 21 px line drawn above the body in one frame while each write's
/// rows are prepared, as "Filtering working paths…" once was, lays the
/// list and the composer out in that frame as the body settles them with
/// the line, and in the next as it settles them without: both are sized
/// from the body's height in the frame they are drawn in
/// (`workspace::WorkingBody`). Sized from the frame before, the
/// composer grew the 23 px of a whole row less 21 px a frame after the
/// line came and was 23 px taller a frame after it left.
#[gpui::test]
async fn the_list_keeps_its_bounds_in_every_frame_of_a_write(cx: &mut TestAppContext) {
    use workspace::ProbeLine;
    let (_fixture, app, cx) = six_files(cx).await;
    // At 18 pt a taller window keeps every row in view.
    for (text, height) in [(13, 980.), (18, 1300.)] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(1480.), px(height)));
        draw(cx);
        // Settled with the line, where the body is 21 px shorter, and
        // without it.
        let lined = settled_under(&app, cx, ProbeLine::Steady);
        let rest = settled_under(&app, cx, ProbeLine::Watch);
        assert_ne!(lined, rest, "{text} pt: the line moves the list");
        let mut frames = Vec::new();
        let (staged, unstaged) = (ChangeArea::Staged, ChangeArea::Unstaged);
        for (name, area) in [("delta.txt", unstaged), ("alpha.txt", staged)] {
            let from = frames.len();
            app.update(cx, |app, _| app.working_probe.line.set(ProbeLine::Once));
            write_frames(&app, cx, name, area, Press::Click, || (), &mut frames).await;
            frames.extend(recorded(&app, cx, &format!("after {name}")));
            let lines = frames[from..].iter().filter(|frame| frame.line).count();
            assert_eq!(lines, 1, "{text} pt: {name}'s write draws the line once");
        }
        app.update(cx, |app, _| app.working_probe.line.set(ProbeLine::Off));
        let moved: Vec<_> = frames
            .iter()
            .filter(|frame| (frame.list, frame.composer) != if frame.line { lined } else { rest })
            .map(|frame| {
                format!(
                    "{}{}: list {:?}, composer {:?}",
                    frame.at,
                    if frame.line { " under the line" } else { "" },
                    frame.list,
                    frame.composer
                )
            })
            .collect();
        assert!(
            moved.is_empty(),
            "{text} pt, {} frames: at rest list {:?}, composer {:?}; under the line list \
             {:?}, composer {:?}; moved in {}",
            frames.len(),
            rest.0,
            rest.1,
            lined.0,
            lined.1,
            moved.join("; ")
        );
        // Back as it was for the next size.
        write_frames(
            &app,
            cx,
            "delta.txt",
            staged,
            Press::Click,
            || (),
            &mut Vec::new(),
        )
        .await;
        write_frames(
            &app,
            cx,
            "alpha.txt",
            unstaged,
            Press::Click,
            || (),
            &mut Vec::new(),
        )
        .await;
    }
}

/// In [`six_files`]' window, [Staged 2, alpha, beta, Unstaged 4, delta,
/// epsilon, gamma, zeta], Tabs from the list onto delta's Stage and
/// presses it with `press`, recording every frame the window draws from
/// the press through the write's reads, the row's flight and the quiet
/// read after them ([`write_frames`], which runs `as_it_ends` as the
/// write ends), and checks that each of them draws a focus ring, as no
/// Tab stop leaves focus on an element the frame does not draw
/// (DESIGN.md, "Keyboard focus"): the Stage's own while its row is
/// drawn, then the list's edge once rows without it land, the list
/// holding focus.
async fn a_keyboard_stage_rings_every_frame(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    press: Press,
    as_it_ends: impl FnOnce(),
) {
    cx.update(|_, cx| crate::appearance::ThemeChoice::Midnight.apply(None, cx));
    draw(cx);
    let accent: Hsla = cx.read(|cx| rgb(crate::appearance::palette(cx).accent).into());
    let stage = cx.debug_bounds("working-stage-4").expect("delta's Stage");
    let ringed = |cx: &mut VisualTestContext| {
        crate::focus_ring::painted_outlines(cx, accent)
            .iter()
            .any(|ring| {
                ring.bounds.intersects(&stage)
                    && (ring.bounds.size.width - stage.size.width).abs() <= px(10.)
            })
    };
    // The list is one Tab stop, and Tab from it reaches the selected
    // row's control, so delta.txt's row is selected first.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let index = app
                .shown_working_status()
                .expect("a status")
                .entries
                .iter()
                .position(|entry| entry.path == std::path::Path::new("delta.txt"))
                .expect("delta.txt");
            app.choose_working_selection(index, ChangeArea::Unstaged, false, false, window, cx);
            window.focus(&app.file_focus, cx);
            app.focus_ring.mark(window);
        })
    });
    crate::views::tests::settle(app, cx).await;
    draw(cx);
    for _ in 0..8 {
        cx.simulate_keystrokes("tab");
        draw(cx);
        if ringed(cx) {
            break;
        }
    }
    assert!(ringed(cx), "{press:?}: Tab reaches delta's Stage");
    app.update(cx, |app, _| {
        app.working_probe.line.set(workspace::ProbeLine::Watch)
    });
    let mut frames = Vec::new();
    write_frames(
        app,
        cx,
        "delta.txt",
        ChangeArea::Unstaged,
        press,
        as_it_ends,
        &mut frames,
    )
    .await;
    frames.extend(recorded(app, cx, "after delta.txt"));
    app.update(cx, |app, _| {
        app.working_probe.line.set(workspace::ProbeLine::Off)
    });
    let ringless: Vec<_> = frames
        .iter()
        .filter(|frame| frame.ring.is_none())
        .map(|frame| frame.at.as_str())
        .collect();
    assert!(
        ringless.is_empty(),
        "{press:?}: {} frames; drawn with no ring: {ringless:#?}",
        frames.len()
    );
    assert_eq!(
        frames.first().and_then(|frame| frame.ring),
        Some("a row's control"),
        "{press:?}: the press's frame rings the Stage"
    );
    assert_eq!(
        frames.last().and_then(|frame| frame.ring),
        Some("the list's edge"),
        "{press:?}: the last frame rings the list"
    );
    assert!(
        cx.update(|window, cx| app.read(cx).file_focus.is_focused(window)),
        "{press:?}: the list holds focus"
    );
}

/// Enter or Space on a row's Stage draws a focus ring in every frame
/// ([`a_keyboard_stage_rings_every_frame`]). Handed to the list in the
/// deferred work of the frame that first drew the rows without delta's
/// Unstaged row, focus lay for that frame on a handle no element drew,
/// and it drew no ring.
#[gpui::test]
async fn a_stage_from_the_keyboard_draws_a_ring_in_every_frame(cx: &mut TestAppContext) {
    for press in [Press::Enter, Press::Space] {
        let (_fixture, app, cx) = six_files(cx).await;
        a_keyboard_stage_rings_every_frame(&app, cx, press, || ()).await;
        // [Staged 3, alpha, beta, delta, Unstaged 3, epsilon, gamma,
        // zeta]: the press staged delta alone.
        assert_eq!(
            app.read_with(cx, |app, _| app.working_paths.staged_count),
            3,
            "{press:?} stages delta"
        );
    }
}

/// A Stage from the keyboard whose status read fails, the index made
/// unreadable as the write ends, draws a ring in every frame too: the
/// failed read takes every row away and Changes says it is unavailable,
/// and focus goes to the list as the rows go, which draws its ring in the
/// next frame. Left to the list's render, that frame drew no ring.
#[gpui::test]
async fn a_keyboard_stage_whose_status_read_fails_draws_a_ring_in_every_frame(
    cx: &mut TestAppContext,
) {
    let (fixture, app, cx) = six_files(cx).await;
    let index = fixture.path().join("narrow").join(".git").join("index");
    a_keyboard_stage_rings_every_frame(&app, cx, Press::Enter, || {
        std::fs::write(&index, b"not an index").unwrap()
    })
    .await;
    assert!(
        app.read_with(cx, |app, _| app.work_status.is_none()
            && app.working_rows.is_empty()),
        "the status read failed"
    );
    assert!(
        cx.debug_bounds("working-unavailable").is_some(),
        "Changes says it is unavailable"
    );
}

/// A Stage from the keyboard whose new rows cannot be prepared, the path
/// filter holding a query longer than it takes, draws a ring in every
/// frame too: the filter's error takes every row away, and focus goes to
/// the list as the rows go. Left to the list's render, the frame that
/// first drew the error drew no ring.
#[gpui::test]
async fn a_keyboard_stage_whose_rows_fail_draws_a_ring_in_every_frame(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = six_files(cx).await;
    // Set without filtering, as a query typed and not yet prepared: the
    // rows the write's read asks for meet it.
    let query = "x".repeat(crate::path_filter::MAX_QUERY_BYTES + 1);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.working_filter
                .update(cx, |input, cx| input.set_value(&query, window, cx))
        })
    });
    assert_eq!(app.read_with(cx, |app, _| app.working_rows.len()), 8);
    a_keyboard_stage_rings_every_frame(&app, cx, Press::Enter, || ()).await;
    assert!(
        app.read_with(cx, |app, _| app.working_paths.error.is_some()
            && app.working_rows.is_empty()),
        "the rows' preparation failed"
    );
    assert!(
        cx.debug_bounds("working-filter-error").is_some(),
        "the filter's error is drawn"
    );
}
