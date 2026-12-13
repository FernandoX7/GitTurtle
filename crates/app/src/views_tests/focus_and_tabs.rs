use super::super::*;
use super::helpers::*;
use core::prelude::v1::test;

/// A working file previewed before its tab is marked leaves the
/// preview column with the mark: no path, actions or footer from
/// before, and the mark's "Repository unavailable" with its way back,
/// as where nothing was selected. It kept the file's preview and its
/// toolbar beside the list's "Changes unavailable".
#[gpui::test]
async fn a_marked_tab_s_changes_preview_shows_nothing_from_before(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    hold_quiet_reads_for_test(&app, cx);
    select_working_notes(&app, cx).await;
    let from_before = [
        "copy-path",
        "open-blame",
        "compare-footer",
        "preview-change-area",
    ];
    for id in from_before {
        assert!(cx.debug_bounds(id).is_some(), "the file's {id}");
    }
    app.update(cx, |app, cx| {
        let index = app.repository_tabs.active.expect("a tab");
        app.repository_tabs.tabs[index].error = Some("Repository unavailable".into());
        cx.notify();
    });
    draw(cx);
    assert!(
        cx.debug_bounds("working-unavailable").is_some(),
        "the list says the mark"
    );
    for id in from_before {
        assert!(cx.debug_bounds(id).is_none(), "no {id} from before");
    }
    let said = crate::native_accessibility::written::get(&format!(
        "empty-state:{}",
        crate::branch_actions::UNAVAILABLE_REASON
    ))
    .and_then(|written| written.node.value().map(str::to_owned));
    assert!(
        said.as_deref()
            .is_some_and(|said| said.contains(crate::branch_actions::UNAVAILABLE_WAY_BACK)),
        "the mark and its way back: {said:?}"
    );
}

/// Chooses notes.txt's Unstaged row in [`working_window`]'s rows and puts
/// focus on the list, as an arrow key leaves them. Returns where the row
/// stands among the rows.
async fn select_working_notes(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) -> usize {
    let (position, index) = app.read_with(cx, |app, _| {
        let status = app.shown_working_status().expect("a status");
        app.working_rows
            .iter()
            .enumerate()
            .find_map(|(position, row)| match row {
                crate::workspace::WorkingRow::File(index, area)
                    if *area == gitturtle_core::ChangeArea::Unstaged
                        && status.entries[*index].path == std::path::Path::new("notes.txt") =>
                {
                    Some((position, *index))
                }
                _ => None,
            })
            .expect("notes.txt's Unstaged row")
    });
    choose_working_row(app, index, gitturtle_core::ChangeArea::Unstaged, cx).await;
    position
}

/// Chooses the file row at `position` among the list's rows, as
/// [`choose_working_row`] does.
async fn select_working_row(app: &Entity<GitTurtle>, position: usize, cx: &mut VisualTestContext) {
    let (index, area) = app.read_with(cx, |app, _| match app.working_rows[position] {
        crate::workspace::WorkingRow::File(index, area) => (index, area),
        _ => panic!("row {position} is a file's"),
    });
    choose_working_row(app, index, area, cx).await;
}

/// A [`working_window`] whose list runs past its viewport, with `extra`
/// more untracked files listed before notes.txt, quiet reads held and
/// motion reduced: [Staged 2, alpha, beta, Unstaged …, file-00, …, notes].
async fn long_working_window(
    cx: &mut TestAppContext,
    extra: usize,
) -> (tempfile::TempDir, Entity<GitTurtle>, &mut VisualTestContext) {
    let (fixture, app, cx) = working_window(cx).await;
    hold_quiet_reads_for_test(&app, cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let root = fixture.path().join("narrow");
    for index in 0..extra {
        std::fs::write(root.join(format!("file-{index:02}.txt")), "new\n").unwrap();
    }
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    settle(&app, cx).await;
    crate::path_filter::filters_land(&app, cx);
    assert_eq!(
        app.read_with(cx, |app, _| app.working_rows.len()),
        extra + 5,
        "the rows of every file"
    );
    (fixture, app, cx)
}

/// Whether the list draws the row at `position` whole in its viewport.
fn working_row_in_view(
    app: &Entity<GitTurtle>,
    position: usize,
    cx: &mut VisualTestContext,
) -> bool {
    let list = app.read_with(cx, |app, _| {
        app.working_scroll.0.borrow().base_handle.bounds()
    });
    let selector: &'static str = format!("working-row-{position}").leak();
    cx.debug_bounds(selector).is_some_and(|row| {
        row.top() >= list.top() - px(0.5) && row.bottom() <= list.bottom() + px(0.5)
    })
}

/// Whether the accent ring around the control drawn as `selector` is
/// painted whole in the last frame.
fn control_ring_whole(cx: &mut VisualTestContext, selector: &str) -> bool {
    let selector: &'static str = selector.to_string().leak();
    let accent: Hsla = cx.read(|cx| rgb(palette(cx).accent).into());
    let control = cx.debug_bounds(selector).expect(selector);
    crate::focus_ring::painted_outlines(cx, accent)
        .iter()
        .any(|ring| {
            ring.whole
                && ring.bounds.intersects(&control)
                && (ring.bounds.size.width - control.size.width).abs() <= px(10.)
        })
}

/// Working Changes' list is one Tab stop: Tab from it reaches the selected
/// row's Stage or Unstage, then the group headings' Stage all and Unstage
/// all in order, then the composer, and Shift+Tab walks back the same
/// way, at 13 pt in a 1480 × 973 window and at 18 pt in 640 × 680, and in
/// 461 × 490, where a file's row has no room for its control and the
/// headings' controls follow the list. Each control is whole with its
/// ring as it takes focus. Tab once reached every drawn row's Stage, in
/// the rows' order, so a long list took a press per row.
#[gpui::test]
async fn tab_from_the_working_list_goes_to_its_selected_row_then_the_headings(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, cx) = working_window(cx).await;
    hold_quiet_reads_for_test(&app, cx);
    cx.update(|_, cx| {
        crate::appearance::ThemeChoice::Midnight.apply(None, cx);
        cx.set_reduce_motion(true);
    });
    for (text, width, height, row_control) in [
        (13, 1480., 973., true),
        (18, 640., 680., true),
        (18, 461., 490., false),
    ] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        let at = format!("{text} pt in {width} × {height}");
        let notes = select_working_notes(&app, cx).await;
        let stage = format!("working-stage-{notes}");
        let mut expected = vec!["the list".to_string()];
        if row_control {
            expected.push(stage);
        }
        expected.extend(["unstage-all".to_string(), "stage-all".to_string()]);
        expected.push("the title".to_string());
        let mut met = vec![working_stop(&app, cx)];
        for _ in 1..expected.len() {
            cx.simulate_keystrokes("tab");
            draw(cx);
            let stop = working_stop(&app, cx);
            if stop.starts_with("working-stage") || stop.ends_with("stage-all") {
                assert!(
                    control_ring_whole(cx, &stop),
                    "{at}: {stop} draws its ring whole as it takes focus"
                );
            }
            met.push(stop);
        }
        assert_eq!(met, expected, "{at}: Tab's order from the list");
        let mut back = vec![met.pop().unwrap()];
        for _ in 1..expected.len() {
            cx.simulate_keystrokes("shift-tab");
            draw(cx);
            let stop = working_stop(&app, cx);
            if stop.starts_with("working-stage") || stop.ends_with("stage-all") {
                assert!(
                    control_ring_whole(cx, &stop),
                    "{at}: {stop} draws its ring whole as Shift+Tab reaches it"
                );
            }
            back.push(stop);
        }
        expected.reverse();
        assert_eq!(back, expected, "{at}: Shift+Tab walks back the same way");
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The control that takes focus is revealed whole with its ring room, by
/// the least scroll, in the frame it takes focus: with the selected row
/// half drawn at the list's foot, Tab from the list focuses its Stage,
/// scrolled just far enough to show the row whole, the ring whole, at 18
/// pt in a 640 × 680 window, where the list and the composer scroll
/// together and the row's control is drawn. A partly drawn row's control
/// once took focus with its ring cut at the list's edge.
#[gpui::test]
async fn tab_reveals_the_selected_rows_stage_whole_with_its_ring(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    hold_quiet_reads_for_test(&app, cx);
    cx.update(|_, cx| {
        crate::appearance::ThemeChoice::Midnight.apply(None, cx);
        cx.set_reduce_motion(true);
    });
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(640.), px(680.)));
    draw(cx);
    let handle = app.read_with(cx, |app, _| {
        app.working_scroll.0.borrow().base_handle.clone()
    });
    let notes = select_working_notes(&app, cx).await;
    let row_selector: &'static str = format!("working-row-{notes}").leak();
    let row_height = cx.update(|window, cx| {
        window.pixel_snap(px(app.read(cx).settings.density.file_row_height()))
    });
    let list = handle.bounds();
    // Half of notes.txt's row, the last, is drawn at the list's foot.
    handle.set_offset(point(
        px(0.),
        -(row_height * notes as f32 - list.size.height + row_height / 2.),
    ));
    draw(cx);
    let row = cx.debug_bounds(row_selector).expect("notes.txt's row");
    assert!(
        row.top() < list.bottom() && row.bottom() > list.bottom() + px(1.),
        "the row {row:?} half drawn at the foot of {list:?}"
    );
    cx.simulate_keystrokes("tab");
    draw(cx);
    let stage = format!("working-stage-{notes}");
    assert_eq!(
        working_stop(&app, cx),
        stage,
        "Tab from the list focuses the selected row's Stage"
    );
    let room = cx.read(appearance::button_ring_room);
    let selector: &'static str = stage.leak();
    let control = cx.debug_bounds(selector).expect("its Stage");
    let list = handle.bounds();
    assert!(
        control.top() - room >= list.top() - px(0.5)
            && control.bottom() + room <= list.bottom() + px(0.5),
        "its Stage {control:?} and ring room inside the list {list:?}"
    );
    assert!(
        control_ring_whole(cx, selector),
        "its ring is whole in the frame it takes focus"
    );
    let row = cx.debug_bounds(row_selector).expect("notes.txt's row");
    assert!(
        (row.bottom() - list.bottom()).abs() <= px(0.5),
        "the least scroll shows the row whole at the foot: {row:?} in {list:?}"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// When the selection moves, the roving stop moves with it: with the
/// selected row's Stage holding focus, an arrow key moves focus to the
/// Stage of the row the selection reaches, so the ring and Enter stay on
/// the row the person is on; Tab then moves on from there. Left on the
/// row the selection left, focus stayed on a control Tab can no longer
/// reach, beside a row that was no longer selected.
#[gpui::test]
async fn the_working_lists_roving_stop_moves_with_the_selection(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    hold_quiet_reads_for_test(&app, cx);
    cx.update(|_, cx| {
        shortcuts::bind_keys(cx);
        cx.set_reduce_motion(true);
    });
    cx.simulate_resize(size(px(1480.), px(973.)));
    draw(cx);
    let notes = select_working_notes(&app, cx).await;
    // [Staged 2, alpha, beta, Unstaged 1, notes]: beta is the file row
    // before notes.txt.
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert_eq!(
        working_stop(&app, cx),
        format!("working-stage-{notes}"),
        "Tab from the list reaches notes.txt's Stage"
    );
    cx.simulate_keystrokes("up");
    settle(&app, cx).await;
    draw(cx);
    assert_eq!(
        working_stop(&app, cx),
        "working-stage-2",
        "focus moves to beta.txt's Unstage with the selection"
    );
    assert!(
        app.read_with(cx, |app, _| {
            let status = app.shown_working_status().expect("a status");
            app.working_selected.is_some_and(|(index, _)| {
                status.entries[index].path == std::path::Path::new("beta.txt")
            })
        }),
        "the selection moved to beta.txt"
    );
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert_eq!(
        working_stop(&app, cx),
        "unstage-all",
        "Tab goes on from the stop the selection took"
    );
}

/// Every other row's control is out of the Tab order, and only that: a
/// click on another row's Unstage still unstages its file, and its
/// accessible node is still exposed with its name, while Tab from the
/// list never reaches it.
#[gpui::test]
async fn another_rows_stage_stays_clickable_and_named_but_is_no_tab_stop(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    hold_quiet_reads_for_test(&app, cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1480.), px(973.)));
    draw(cx);
    let notes = select_working_notes(&app, cx).await;
    let alpha = "working-stage-1";
    assert_ne!(notes, 1, "alpha.txt's row is not the selected one");
    let mut met = Vec::new();
    for _ in 0..8 {
        cx.simulate_keystrokes("tab");
        draw(cx);
        met.push(working_stop(&app, cx));
    }
    assert!(
        !met.iter().any(|stop| stop == alpha),
        "Tab from the list never reaches another row's control: {met:?}"
    );
    // The app's own path, resolved: a temporary directory reached through
    // a link, as macOS's is, reads differently from the fixture's.
    let repository = app.read_with(cx, |app, _| app.path.clone());
    let node = workspace::confirmations::file(
        &repository,
        std::path::Path::new("alpha.txt"),
        gitturtle_core::ChangeArea::Staged,
    )
    .control()
    .to_string();
    let written = crate::native_accessibility::written::get(&node)
        .unwrap_or_else(|| panic!("alpha.txt's Unstage is exposed: {node}"));
    assert_eq!(
        written.node.label(),
        Some("Unstage alpha.txt"),
        "its accessible name"
    );
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            window.focus(&app.file_focus, cx);
        })
    });
    draw(cx);
    let control = cx.debug_bounds(alpha).expect("alpha.txt's Unstage");
    cx.simulate_click(control.center(), Modifiers::none());
    draw(cx);
    let write = app
        .update(cx, |app, _| app.operation_task.take())
        .expect("the click runs the Unstage");
    write.await;
    settle(&app, cx).await;
    crate::path_filter::filters_land(&app, cx);
    draw(cx);
    assert_eq!(
        app.read_with(cx, |app, _| app.working_paths.staged_count),
        1,
        "alpha.txt left Staged"
    );
}

/// A dialog or a sheet over a paused merge keeps Tab, Shift+Tab and
/// Enter to itself. The root that holds the Working list's stops is the
/// dialog layer's parent, so Shift+Tab ran before the toolkit's focus
/// trap and walked out of the dialog onto Stage all and the row's Stage,
/// where Enter staged with the dialog still open.
#[gpui::test]
async fn a_modal_over_a_paused_merge_keeps_shift_tab_and_enter(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    hold_quiet_reads_for_test(&app, cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    pause_a_merge(&app, cx).await;
    crate::path_filter::filters_land(&app, cx);
    cx.simulate_resize(size(px(1480.), px(973.)));
    draw(cx);
    select_working_notes(&app, cx).await;
    let written = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| {
            (
                app.working_paths.staged_count,
                app.operation_busy.is_some(),
                app.operation_task.is_some(),
            )
        })
    };
    let before = written(cx);
    let open = |cx: &mut VisualTestContext, modal: &str| {
        cx.update(|window, cx| {
            if modal == "dialog" {
                window.has_active_dialog(cx)
            } else {
                window.has_active_sheet(cx)
            }
        })
    };
    for modal in ["dialog", "sheet"] {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                if modal == "dialog" {
                    app.about(window, cx);
                } else {
                    window.open_sheet(cx, |sheet, _, _| sheet.title("Probe"));
                }
            })
        });
        draw(cx);
        assert!(open(cx, modal), "the {modal} opened");
        // Its first stop, the one the window's order reaches from the
        // list while nothing stands after the list.
        cx.simulate_keystrokes("tab");
        draw(cx);
        for press in 0..6 {
            cx.simulate_keystrokes("shift-tab");
            draw(cx);
            assert_eq!(
                working_stop(&app, cx),
                "something else",
                "the {modal}, Shift+Tab {press}: focus stays off the list's stops"
            );
            assert!(
                open(cx, modal),
                "the {modal}, Shift+Tab {press}: still open"
            );
            if modal == "dialog" {
                assert!(
                    cx.update(|window, cx| gpui_kit::base::active_focus_trap(window, cx)
                        .is_some_and(|trap| trap.contains_focused(window, cx))),
                    "Shift+Tab {press}: focus stays inside the dialog"
                );
            }
        }
        if modal == "dialog" {
            // Copy bug diagnostics takes Enter itself and leaves the
            // dialog open; Done, also a stop, would close it.
            for _ in 0..8 {
                if cx.update(|window, _| {
                    window
                        .context_stack()
                        .iter()
                        .any(|context| format!("{context:?}").contains("GitTurtleAboutCopy"))
                }) {
                    break;
                }
                cx.simulate_keystrokes("tab");
                draw(cx);
            }
        }
        cx.simulate_keystrokes("enter");
        draw(cx);
        cx.run_until_parked();
        assert_eq!(written(cx), before, "the {modal}: Enter writes nothing");
        if modal == "dialog" {
            assert!(open(cx, modal), "Enter on its Copy leaves the dialog open");
            cx.update(|window, cx| window.close_all_dialogs(cx));
        } else {
            cx.update(|window, cx| window.close_sheet(cx));
        }
        draw(cx);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(400));
        draw(cx);
        assert!(!open(cx, modal), "the {modal} closed");
        cx.update(|window, cx| app.update(cx, |app, cx| window.focus(&app.file_focus, cx)));
        draw(cx);
    }
}

/// A Tab that lands before the frame after the page left Working Changes,
/// its binding still on the root, walks none of the list's stops.
#[gpui::test]
async fn tab_as_the_page_leaves_working_changes_walks_no_stops(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    hold_quiet_reads_for_test(&app, cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1480.), px(973.)));
    draw(cx);
    select_working_notes(&app, cx).await;
    app.update(cx, |app, _| app.mode = WorkspaceMode::History);
    // The action as the last frame's binding sends it: no frame has
    // drawn the page it left.
    cx.update(|window, cx| window.dispatch_action(Box::new(crate::workspace::NextWorkingStop), cx));
    assert_eq!(
        working_stop(&app, cx),
        "the list",
        "the key walks no stops of a page that has left"
    );
}

/// A merge in progress draws no composer, so Tab from the last heading
/// goes on to a stop outside the Working body; Shift+Tab from that stop
/// walks back through the headings and the selected row's control, the
/// same way. Its dispatch path lacked the body's key context, so Shift+Tab
/// reached the list at once, past every row stop.
#[gpui::test]
async fn shift_tab_walks_back_through_the_lists_stops_during_a_merge(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    hold_quiet_reads_for_test(&app, cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    pause_a_merge(&app, cx).await;
    crate::path_filter::filters_land(&app, cx);
    cx.simulate_resize(size(px(1480.), px(973.)));
    draw(cx);
    assert!(
        cx.debug_bounds("commit-composer").is_none(),
        "no composer stands after the list"
    );
    let notes = select_working_notes(&app, cx).await;
    let mut expected = vec![
        "the list".to_string(),
        format!("working-stage-{notes}"),
        "unstage-all".to_string(),
        "stage-all".to_string(),
    ];
    let mut met = vec![working_stop(&app, cx)];
    for _ in 1..expected.len() {
        cx.simulate_keystrokes("tab");
        draw(cx);
        met.push(working_stop(&app, cx));
    }
    assert_eq!(met, expected, "Tab's order from the list");
    let first_stop = cx.update(|window, cx| {
        let (root, list) = {
            let app = app.read(cx);
            (app.app_focus.clone(), app.file_focus.clone())
        };
        let here = window.focused(cx);
        window.focus(&root, cx);
        window.focus_next(cx);
        let first = window.focused(cx);
        window.focus(here.as_ref().unwrap_or(&list), cx);
        first
    });
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert_eq!(
        cx.update(|window, cx| window.focused(cx)),
        first_stop,
        "Tab from the last stop wraps to the window's first stop, none standing after it"
    );
    let mut back = Vec::new();
    for _ in 0..expected.len() {
        cx.simulate_keystrokes("shift-tab");
        draw(cx);
        back.push(working_stop(&app, cx));
    }
    expected.reverse();
    assert_eq!(back, expected, "Shift+Tab walks back the same way");
}

/// The list's offset, its rows' scroll.
fn working_list_offset(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) -> Pixels {
    app.read_with(cx, |app, _| {
        app.working_scroll.0.borrow().base_handle.offset().y
    })
}

/// An arrow that cannot move the selection, Down on the last file and Up
/// on the first, leaves focus on the heading's control and the list where
/// it stands. It moved focus to that row's control and recentred the
/// list.
#[gpui::test]
async fn an_arrow_that_cannot_move_the_selection_leaves_focus_and_the_list(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, cx) = long_working_window(cx, 55).await;
    cx.update(|_, cx| shortcuts::bind_keys(cx));
    cx.simulate_resize(size(px(1480.), px(973.)));
    draw(cx);
    let (first, last) = app.read_with(cx, |app, _| {
        let files: Vec<usize> = app
            .working_rows
            .iter()
            .enumerate()
            .filter(|(_, row)| matches!(row, crate::workspace::WorkingRow::File(..)))
            .map(|(position, _)| position)
            .collect();
        (files[0], *files.last().unwrap())
    });
    for (row, key) in [(last, "down"), (first, "up")] {
        select_working_row(&app, row, cx).await;
        for _ in 0..2 {
            cx.simulate_keystrokes("tab");
            draw(cx);
        }
        assert_eq!(
            working_stop(&app, cx),
            "unstage-all",
            "row {row}: Tab's stop"
        );
        let offset = working_list_offset(&app, cx);
        let selected = app.read_with(cx, |app, _| app.working_selected);
        cx.simulate_keystrokes(key);
        draw(cx);
        assert_eq!(
            working_stop(&app, cx),
            "unstage-all",
            "{key} on row {row}: focus stays where it is"
        );
        assert_eq!(
            working_list_offset(&app, cx),
            offset,
            "{key} on row {row}: the list stands where it was"
        );
        assert_eq!(
            app.read_with(cx, |app, _| app.working_selected),
            selected,
            "{key} on row {row}: the selection stands"
        );
    }
}

/// Shift+arrow that cannot move anything leaves focus and the list where
/// they stand too, at both ends of the list, with one file selected and
/// with several. "Cannot move" is the cursor and the selected set staying
/// as they are: a plain arrow at an end still collapses a multiselection
/// from a control, as it does from the list, and focus goes with it.
#[gpui::test]
async fn an_arrow_at_an_end_moves_only_what_it_can(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = long_working_window(cx, 55).await;
    cx.update(|_, cx| shortcuts::bind_keys(cx));
    cx.simulate_resize(size(px(1480.), px(973.)));
    draw(cx);
    let (first, last) = app.read_with(cx, |app, _| {
        let files: Vec<usize> = app
            .working_rows
            .iter()
            .enumerate()
            .filter(|(_, row)| matches!(row, crate::workspace::WorkingRow::File(..)))
            .map(|(position, _)| position)
            .collect();
        (files[0], *files.last().unwrap())
    });
    let counted = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| {
            let (staged, unstaged) = app.selection_counts();
            staged + unstaged
        })
    };
    let onto_heading = |cx: &mut VisualTestContext| {
        for _ in 0..2 {
            cx.simulate_keystrokes("tab");
            draw(cx);
        }
        assert_eq!(working_stop(&app, cx), "unstage-all", "Tab's stop");
    };
    for (row, key) in [(last, "shift-down"), (first, "shift-up")] {
        select_working_row(&app, row, cx).await;
        onto_heading(cx);
        let offset = working_list_offset(&app, cx);
        let cursor = app.read_with(cx, |app, _| app.working_selected);
        cx.simulate_keystrokes(key);
        draw(cx);
        assert_eq!(
            working_stop(&app, cx),
            "unstage-all",
            "{key} on row {row}: focus stays where it is"
        );
        assert_eq!(
            working_list_offset(&app, cx),
            offset,
            "{key} on row {row}: the list stands where it was"
        );
        assert_eq!(
            app.read_with(cx, |app, _| app.working_selected),
            cursor,
            "{key} on row {row}: the cursor stands"
        );
        assert_eq!(
            counted(cx),
            1,
            "{key} on row {row}: one file stays selected"
        );
    }
    // Two files selected, the cursor on the last.
    select_working_row(&app, last - 1, cx).await;
    cx.simulate_keystrokes("shift-down");
    draw(cx);
    assert_eq!(counted(cx), 2, "Shift+Down selected the last file too");
    onto_heading(cx);
    let offset = working_list_offset(&app, cx);
    cx.simulate_keystrokes("shift-down");
    draw(cx);
    assert_eq!(
        working_stop(&app, cx),
        "unstage-all",
        "Shift+Down with nowhere to go leaves focus"
    );
    assert_eq!(
        working_list_offset(&app, cx),
        offset,
        "and the list where it stands"
    );
    assert_eq!(counted(cx), 2, "and both files selected");
    cx.simulate_keystrokes("down");
    draw(cx);
    assert_eq!(
        counted(cx),
        1,
        "a plain Down at the end collapses the selection, as from the list"
    );
    assert_eq!(
        working_stop(&app, cx),
        format!("working-stage-{last}"),
        "focus goes with the selection that changed"
    );
}

/// An arrow on a heading's Stage all or Unstage all selects the next row
/// and carries focus to that row's control, which the frame draws; where
/// the rows draw no control focus returns to the list. Only the selected
/// row's control counted as on a stop, so the arrow scrolled the heading
/// away and left focus on a control no frame drew, keys going to the
/// window's root.
#[gpui::test]
async fn an_arrow_on_a_headings_control_leaves_focus_where_a_frame_draws_it(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, cx) = long_working_window(cx, 55).await;
    cx.update(|_, cx| {
        crate::appearance::ThemeChoice::Midnight.apply(None, cx);
        shortcuts::bind_keys(cx);
    });
    cx.simulate_resize(size(px(1480.), px(973.)));
    draw(cx);
    select_working_row(&app, 40, cx).await;
    for stop in ["working-stage-40", "unstage-all"] {
        cx.simulate_keystrokes("tab");
        draw(cx);
        assert_eq!(working_stop(&app, cx), stop, "Tab's order from the list");
    }
    cx.simulate_keystrokes("down");
    settle(&app, cx).await;
    draw(cx);
    assert_eq!(
        working_stop(&app, cx),
        "working-stage-41",
        "focus goes with the selection to the row the arrow reached"
    );
    assert!(
        control_ring_whole(cx, "working-stage-41"),
        "the frame draws its ring whole"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
    select_working_row(&app, 40, cx).await;
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert_eq!(
        working_stop(&app, cx),
        "unstage-all",
        "at 461 px the rows draw no control, so Tab reaches the heading first"
    );
    cx.simulate_keystrokes("down");
    settle(&app, cx).await;
    draw(cx);
    assert_eq!(
        working_stop(&app, cx),
        "the list",
        "where the rows draw no control, the arrow returns focus to the list"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A wheel that took the control holding focus out of the drawn rows
/// keeps the list where it left it, on Tab from the last control and on
/// Shift+Tab from the first: a reveal never undoes manual scrolling (the
/// walk's own reveal is
/// `leaving_the_lists_stops_brings_the_selected_row_back_into_view`). The
/// keys reach the list's stops too, the control's handle staying in the
/// frame; with no element tracking it, they went from the window's root,
/// past this page's bindings, and did nothing.
#[gpui::test]
async fn leaving_the_lists_stops_keeps_a_list_the_wheel_has_moved(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = long_working_window(cx, 55).await;
    cx.update(|_, cx| shortcuts::bind_keys(cx));
    cx.simulate_resize(size(px(1480.), px(973.)));
    draw(cx);
    for (presses, key, end) in [
        (["tab", "tab", "tab"].as_slice(), "tab", "the title"),
        (["tab"].as_slice(), "shift-tab", "the list"),
    ] {
        select_working_row(&app, 5, cx).await;
        for press in presses {
            cx.simulate_keystrokes(press);
            draw(cx);
        }
        let list = app.read_with(cx, |app, _| {
            app.working_scroll.0.borrow().base_handle.bounds()
        });
        cx.simulate_event(gpui::ScrollEvent {
            position: list.center(),
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-800.))),
            ..Default::default()
        });
        draw(cx);
        let scrolled = working_list_offset(&app, cx);
        assert!(
            !working_row_in_view(&app, 5, cx),
            "{key}: the wheel took row 5 away, at {scrolled:?}"
        );
        cx.simulate_keystrokes(key);
        draw(cx);
        assert_eq!(working_stop(&app, cx), end, "{key}: the stop it reaches");
        assert_eq!(
            working_list_offset(&app, cx),
            scrolled,
            "{key}: the list keeps the offset the wheel left"
        );
    }
    // An arrow and Enter from the control the wheel took away: Enter
    // does nothing by design, and writes nothing, and the arrow reaches
    // the list and carries focus to the row it selects.
    select_working_row(&app, 5, cx).await;
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert_eq!(working_stop(&app, cx), "working-stage-5", "Tab's stop");
    let list = app.read_with(cx, |app, _| {
        app.working_scroll.0.borrow().base_handle.bounds()
    });
    cx.simulate_event(gpui::ScrollEvent {
        position: list.center(),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-800.))),
        ..Default::default()
    });
    draw(cx);
    let written = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| {
            (
                app.working_paths.staged_count,
                app.operation_busy.is_some(),
                app.operation_task.is_some(),
            )
        })
    };
    let before = written(cx);
    let scrolled = working_list_offset(&app, cx);
    cx.simulate_keystrokes("enter");
    draw(cx);
    cx.run_until_parked();
    assert_eq!(
        written(cx),
        before,
        "Enter on the undrawn control writes nothing"
    );
    assert_eq!(
        working_stop(&app, cx),
        "working-stage-5",
        "Enter leaves focus"
    );
    assert_eq!(
        working_list_offset(&app, cx),
        scrolled,
        "Enter leaves the list where the wheel left it"
    );
    cx.simulate_keystrokes("down");
    draw(cx);
    assert_eq!(
        working_stop(&app, cx),
        "working-stage-6",
        "the arrow reached the list and carried focus to the next row"
    );
}

/// Where the list and the composer scroll together, the body's reveal of
/// the title as Tab leaves the stops keeps the selected row visible
/// inside the body, whether the row lies below the headings or among
/// them, at 18 pt in 461 × 490 and in 640 × 680.
#[gpui::test]
async fn the_selected_row_stays_visible_in_a_body_that_reveals_the_title(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = long_working_window(cx, 55).await;
    for row in [55, 1] {
        for (width, height, row_control) in [(461., 490., false), (640., 680., true)] {
            let at = format!("row {row}, 18 pt in {width} × {height}");
            cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
            cx.simulate_resize(size(px(width), px(height)));
            draw(cx);
            select_working_row(&app, row, cx).await;
            let mut stops = Vec::new();
            if row_control {
                stops.push(format!("working-stage-{row}"));
            }
            stops.extend(["unstage-all".to_string(), "stage-all".to_string()]);
            for stop in stops {
                cx.simulate_keystrokes("tab");
                draw(cx);
                assert_eq!(working_stop(&app, cx), stop, "{at}: Tab's order");
            }
            cx.simulate_keystrokes("tab");
            draw(cx);
            assert_eq!(working_stop(&app, cx), "the title", "{at}: the walk's end");
            let (body, reach) = app.read_with(cx, |app, _| {
                let scroll = app.working_body.scroll();
                (scroll.bounds(), scroll.max_offset().y)
            });
            assert!(
                reach > px(0.),
                "{at}: the list and the composer scroll together"
            );
            let drawn = cx.debug_bounds(format!("working-row-{row}").leak());
            assert!(
                drawn.is_some_and(|drawn| {
                    drawn.top() >= body.top() - px(0.5) && drawn.bottom() <= body.bottom() + px(0.5)
                }),
                "{at}: the row {drawn:?} visible inside the body {body:?}"
            );
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// While the person's own scrolling holds the control with focus out of
/// the drawn rows, the list's accent edge shows where focus is, from the
/// frame the control leaves until the frame it returns, at 13 pt in
/// 1480 × 973 and at 18 pt in 640 × 680, where the list and the composer
/// scroll together.
#[gpui::test]
async fn the_lists_edge_shows_a_focused_control_the_wheel_has_taken_away(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = long_working_window(cx, 55).await;
    cx.update(|_, cx| crate::appearance::ThemeChoice::Midnight.apply(None, cx));
    let accent: Hsla = cx.read(|cx| rgb(palette(cx).accent).into());
    let list = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| {
            app.working_scroll.0.borrow().base_handle.bounds()
        })
    };
    let one_frame = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.draw(cx).clear(cx);
        });
    };
    // On the pane's outer line exactly, where the list's own ring lies,
    // so the ring takes no step as focus returns to the list.
    let edge = |cx: &mut VisualTestContext| {
        let pane = cx.debug_bounds("working-pane").expect("the list's pane");
        let near = |a: Pixels, b: Pixels| (a - b).abs() < px(0.01);
        crate::focus_ring::painted_outlines(cx, accent)
            .iter()
            .any(|ring| {
                near(ring.bounds.left(), pane.left())
                    && near(ring.bounds.top(), pane.top())
                    && near(ring.bounds.right(), pane.right())
                    && near(ring.bounds.bottom(), pane.bottom())
            })
    };
    let wheel = |cx: &mut VisualTestContext, by: f32| {
        let position = list(cx).center();
        cx.simulate_event(gpui::ScrollEvent {
            position,
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(by))),
            ..Default::default()
        });
    };
    for (text, width, height) in [(13, 1480., 973.), (18, 640., 680.)] {
        let at = format!("{text} pt in {width} × {height}");
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        select_working_row(&app, 5, cx).await;
        cx.simulate_keystrokes("tab");
        draw(cx);
        assert_eq!(
            working_stop(&app, cx),
            "working-stage-5",
            "{at}: Tab's stop"
        );
        assert!(!edge(cx), "{at}: the control draws its own ring");
        wheel(cx, -800.);
        one_frame(cx);
        assert!(
            cx.debug_bounds("working-stage-5").is_none(),
            "{at}: the wheel took the control out of the drawn rows"
        );
        assert!(
            edge(cx),
            "{at}: the edge shows in the frame the control leaves"
        );
        // The list scrolled back to the control, whichever way.
        app.update(cx, |app, _| {
            app.working_scroll
                .scroll_to_item(5, ScrollStrategy::Nearest)
        });
        one_frame(cx);
        assert!(
            cx.debug_bounds("working-stage-5").is_some(),
            "{at}: the control is drawn again"
        );
        assert!(
            !edge(cx),
            "{at}: the edge goes in the frame the control returns"
        );
        assert_eq!(
            working_stop(&app, cx),
            "working-stage-5",
            "{at}: focus stayed"
        );
        cx.simulate_keystrokes("shift-tab");
        draw(cx);
        assert_eq!(working_stop(&app, cx), "the list", "{at}: Shift+Tab's stop");
        assert!(edge(cx), "{at}: the list's own ring lies on the same line");
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Leaving the list's stops brings the selected row back into view by
/// the least scroll: on Tab from the last heading to the composer, and on
/// Shift+Tab from the first control to the list, as the headings' reveals
/// had taken it out of view. Row 55 of 60, at 13 pt in 1480 × 973, where
/// its row draws a control, and at 18 pt in 461 × 490, where none does.
#[gpui::test]
async fn leaving_the_lists_stops_brings_the_selected_row_back_into_view(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = long_working_window(cx, 55).await;
    let row = 55;
    for (text, width, height, forward, back) in [
        (
            13,
            1480.,
            973.,
            vec!["working-stage-55", "unstage-all", "stage-all", "the title"],
            vec!["stage-all", "unstage-all", "working-stage-55", "the list"],
        ),
        (
            18,
            461.,
            490.,
            vec!["unstage-all", "stage-all", "the title"],
            vec!["stage-all", "unstage-all", "the list"],
        ),
    ] {
        let at = format!("{text} pt in {width} × {height}");
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        select_working_row(&app, row, cx).await;
        for stop in forward {
            cx.simulate_keystrokes("tab");
            draw(cx);
            assert_eq!(working_stop(&app, cx), stop, "{at}: Tab's order");
        }
        assert!(
            working_row_in_view(&app, row, cx),
            "{at}: Tab to the composer brings row {row} back into view"
        );
        for stop in back {
            cx.simulate_keystrokes("shift-tab");
            draw(cx);
            assert_eq!(working_stop(&app, cx), stop, "{at}: Shift+Tab's order");
        }
        assert!(
            working_row_in_view(&app, row, cx),
            "{at}: Shift+Tab back into the list brings row {row} into view"
        );
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A stop in the list, reached with the body scrolled past the list where
/// the list and the composer scroll together, returns the body to its top
/// as the press lands, before the frame that draws the focus, so the ring
/// is whole in that frame.
#[gpui::test]
async fn a_row_stop_returns_a_body_scrolled_past_the_list_to_its_top(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    hold_quiet_reads_for_test(&app, cx);
    cx.update(|_, cx| {
        crate::appearance::ThemeChoice::Midnight.apply(None, cx);
        cx.set_reduce_motion(true);
    });
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(640.), px(680.)));
    draw(cx);
    select_working_notes(&app, cx).await;
    let body = app.read_with(cx, |app, _| app.working_body.scroll().clone());
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let title = app.commit_title.read(cx).focus_handle(cx);
            window.focus(&title, cx);
            app.focus_ring.mark(window);
        })
    });
    draw(cx);
    let reach = body.max_offset().y;
    assert!(reach > px(0.), "the list and the composer scroll together");
    body.set_offset(point(px(0.), -reach));
    draw(cx);
    cx.simulate_keystrokes("shift-tab");
    assert_eq!(
        body.offset().y,
        px(0.),
        "the body stands at its top as the press lands"
    );
    draw(cx);
    assert_eq!(working_stop(&app, cx), "stage-all", "Shift+Tab's stop");
    assert!(
        control_ring_whole(cx, "stage-all"),
        "its ring is whole in the frame it takes focus"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Controls that cannot take focus are left out of the list's stops: with
/// a write looking busy, Tab from the list reaches neither the selected
/// row's control nor a heading's, which the busy look has dimmed.
#[gpui::test]
async fn the_lists_stops_leave_out_controls_the_busy_look_has_dimmed(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    hold_quiet_reads_for_test(&app, cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1480.), px(973.)));
    draw(cx);
    select_working_notes(&app, cx).await;
    app.update(cx, |app, cx| {
        app.operation_busy = Some("Fetching…");
        cx.notify();
    });
    draw(cx);
    cx.executor()
        .advance_clock(crate::workspace::BUSY_LOOK_DELAY);
    draw(cx);
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert_eq!(
        working_stop(&app, cx),
        "the title",
        "Tab goes on from the list past the dimmed controls"
    );
}

/// A control a selection has left behind counts as standing in the list:
/// Shift+Tab from it reaches the list, and Tab from there the control of
/// the row now selected.
#[gpui::test]
async fn shift_tab_from_another_rows_control_reaches_the_list(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    hold_quiet_reads_for_test(&app, cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1480.), px(973.)));
    draw(cx);
    let notes = select_working_notes(&app, cx).await;
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert_eq!(working_stop(&app, cx), format!("working-stage-{notes}"));
    // [Staged 2, alpha, beta, Unstaged 1, notes]: the selection moves to
    // alpha.txt with focus left on notes.txt's Stage, as a read that
    // selects another row leaves it.
    app.update(cx, |app, cx| {
        app.working_selected = Some((0, gitturtle_core::ChangeArea::Staged));
        cx.notify();
    });
    draw(cx);
    assert_eq!(
        working_stop(&app, cx),
        format!("working-stage-{notes}"),
        "the control keeps focus as the selection leaves it"
    );
    cx.simulate_keystrokes("shift-tab");
    draw(cx);
    assert_eq!(
        working_stop(&app, cx),
        "the list",
        "Shift+Tab reaches the list"
    );
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert_eq!(
        working_stop(&app, cx),
        "working-stage-1",
        "Tab from there reaches the row now selected"
    );
}

/// The roving stop follows the selection on Shift+arrow as on a plain
/// arrow: with the selected row's control holding focus, Shift+Up extends
/// the selection and focus moves to the control of the row it reached.
#[gpui::test]
async fn the_roving_stop_follows_a_shift_arrow(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    hold_quiet_reads_for_test(&app, cx);
    cx.update(|_, cx| {
        shortcuts::bind_keys(cx);
        cx.set_reduce_motion(true);
    });
    cx.simulate_resize(size(px(1480.), px(973.)));
    draw(cx);
    let notes = select_working_notes(&app, cx).await;
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert_eq!(working_stop(&app, cx), format!("working-stage-{notes}"));
    cx.simulate_keystrokes("shift-up");
    settle(&app, cx).await;
    draw(cx);
    assert_eq!(
        working_stop(&app, cx),
        "working-stage-2",
        "focus moves to the control of the row Shift+Up reached"
    );
    let selected = |position: usize, cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| match app.working_rows[position] {
            crate::workspace::WorkingRow::File(index, area) => app.working_is_selected(index, area),
            _ => panic!("row {position} is a file's"),
        })
    };
    assert!(
        selected(2, cx) && selected(notes, cx),
        "Shift+Up extends the selection to beta.txt, keeping notes.txt"
    );
}

/// No key route writes on a row other than the one drawn selected: Enter
/// after an arrow on the control acts on the row the arrow selected, and
/// on no other. Staged 2, alpha and beta, with notes.txt unstaged; Up
/// from notes.txt's Stage selects beta.txt, whose Unstage Enter presses,
/// leaving notes.txt as it was.
#[gpui::test]
async fn enter_after_an_arrow_on_the_control_acts_on_the_row_now_selected(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    hold_quiet_reads_for_test(&app, cx);
    cx.update(|_, cx| {
        shortcuts::bind_keys(cx);
        cx.set_reduce_motion(true);
    });
    cx.simulate_resize(size(px(1480.), px(973.)));
    draw(cx);
    let notes = select_working_notes(&app, cx).await;
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert_eq!(working_stop(&app, cx), format!("working-stage-{notes}"));
    cx.simulate_keystrokes("up");
    settle(&app, cx).await;
    draw(cx);
    assert_eq!(
        working_stop(&app, cx),
        "working-stage-2",
        "beta.txt's Unstage"
    );
    let enter = gpui::Keystroke::parse("enter").unwrap();
    cx.simulate_event(gpui::KeyDownEvent {
        keystroke: enter.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(gpui::KeyUpEvent { keystroke: enter });
    draw(cx);
    let write = app
        .update(cx, |app, _| app.operation_task.take())
        .expect("Enter runs the row's Unstage");
    write.await;
    settle(&app, cx).await;
    crate::path_filter::filters_land(&app, cx);
    draw(cx);
    let state = |name: &str| {
        app.read_with(cx, |app, _| {
            let status = app.work_status.as_ref().expect("a status");
            let entry = status
                .entries
                .iter()
                .find(|entry| entry.path == std::path::Path::new(name))
                .unwrap_or_else(|| panic!("{name} still listed"));
            (
                entry.staged.is_some(),
                entry.unstaged.is_some() || entry.untracked,
            )
        })
    };
    assert_eq!(state("beta.txt"), (false, true), "Enter unstaged beta.txt");
    assert_eq!(state("notes.txt"), (false, true), "notes.txt is untouched");
    assert!(state("alpha.txt").0, "alpha.txt is untouched");
}

/// A row's Stage that stages its file leaves no focus behind it: at 13 pt
/// in a 1480 × 973 window, with omega.txt untracked after notes.txt, the
/// cursor on notes.txt, Tab from the list onto its Stage and Enter stages
/// the file, its Unstaged row leaving the list; focus returns to the list
/// itself, which draws its ring, the cursor going with notes.txt to its
/// Staged row, as a read that finds the selected file staged moves the
/// selection, not to omega.txt. A passive refresh that brings
/// that row back, the file edited again, finds its Stage unfocused and
/// ringless, and Enter stages nothing more. Kept focused while its row
/// had left, the control's handle went to the returning row's Stage,
/// which took its ring, and Enter staged the file again.
#[gpui::test]
async fn a_stage_whose_row_leaves_gives_focus_back_to_the_list(cx: &mut TestAppContext) {
    let (fixture, app, cx) = working_window(cx).await;
    let root = fixture.path().join("narrow");
    cx.update(|_, cx| {
        crate::appearance::ThemeChoice::Midnight.apply(None, cx);
        cx.set_reduce_motion(true);
    });
    cx.simulate_resize(size(px(1480.), px(973.)));
    std::fs::write(root.join("omega.txt"), "omega\n").unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    settle(&app, cx).await;
    let quiet = |cx: &mut VisualTestContext| {
        for _ in 0..8 {
            if !app.read_with(cx, |app, _| app.automatic.quiet_read_requested()) {
                break;
            }
            app.read_with(cx, |app, _| app.worker.wait_idle());
            cx.executor().run_until_parked();
        }
        crate::path_filter::filters_land(&app, cx);
        draw(cx);
    };
    quiet(cx);
    let unstaged = |cx: &mut VisualTestContext, name: &str| {
        app.read_with(cx, |app, _| {
            let status = app.shown_working_status().expect("a status");
            app.working_rows.iter().find_map(|row| match row {
                crate::workspace::WorkingRow::File(index, area)
                    if *area == gitturtle_core::ChangeArea::Unstaged
                        && status.entries[*index].path == std::path::Path::new(name) =>
                {
                    Some(*index)
                }
                _ => None,
            })
        })
    };
    let unstaged_notes = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| {
            let status = app.shown_working_status().expect("a status");
            app.working_rows.iter().position(|row| {
                matches!(row, crate::workspace::WorkingRow::File(index, area)
                    if *area == gitturtle_core::ChangeArea::Unstaged
                        && status.entries[*index].path == std::path::Path::new("notes.txt"))
            })
        })
    };
    let cursor =
        |cx: &mut VisualTestContext| app.read_with(cx, |app, _| app.shown_working_cursor());
    let accent: Hsla = cx.read(|cx| rgb(palette(cx).accent).into());
    // Whether the accent ring is drawn around notes.txt's Stage in row
    // `position`.
    let ringed = |cx: &mut VisualTestContext, position: usize| {
        let selector: &'static str = format!("working-stage-{position}").leak();
        let stage = cx.debug_bounds(selector).expect(selector);
        crate::focus_ring::painted_outlines(cx, accent)
            .iter()
            .any(|ring| {
                ring.bounds.intersects(&stage)
                    && (ring.bounds.size.width - stage.size.width).abs() <= px(10.)
            })
    };
    let enter = |cx: &mut VisualTestContext| {
        let enter = gpui::Keystroke::parse("enter").unwrap();
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: enter.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(gpui::KeyUpEvent { keystroke: enter });
        draw(cx);
    };
    let notes = unstaged_notes(cx).expect("notes.txt's Unstaged row");
    let notes_index = unstaged(cx, "notes.txt").expect("notes.txt among Unstaged");
    assert!(
        unstaged(cx, "omega.txt").is_some(),
        "omega.txt among Unstaged"
    );
    // [Staged 2, alpha, beta, Unstaged 2, notes, omega]: notes.txt
    // chosen, as a click chooses it.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.choose_working_selection(
                notes_index,
                gitturtle_core::ChangeArea::Unstaged,
                false,
                false,
                window,
                cx,
            );
            window.focus(&app.file_focus, cx);
            app.focus_ring.mark(window);
        })
    });
    settle(&app, cx).await;
    draw(cx);
    assert_eq!(
        cursor(cx),
        Some((notes_index, gitturtle_core::ChangeArea::Unstaged)),
        "the cursor on notes.txt"
    );
    for _ in 0..8 {
        cx.simulate_keystrokes("tab");
        draw(cx);
        if ringed(cx, notes) {
            break;
        }
    }
    assert!(ringed(cx, notes), "Tab reaches notes.txt's Stage");
    enter(cx);
    let write = app
        .update(cx, |app, _| app.operation_task.take())
        .expect("Enter runs the Stage");
    write.await;
    settle(&app, cx).await;
    crate::path_filter::filters_land(&app, cx);
    draw(cx);
    assert_eq!(
        unstaged_notes(cx),
        None,
        "notes.txt's Unstaged row left the list"
    );
    let list_focused = cx.update(|window, cx| app.read(cx).file_focus.is_focused(window));
    // The list draws its ring on its own edge, whole.
    let pane = cx.debug_bounds("working-pane").expect("the list");
    let list_ring = crate::focus_ring::painted_outlines(cx, accent)
        .into_iter()
        .find(|outline| {
            (outline.bounds.left() - pane.left()).abs() < px(0.5)
                && (outline.bounds.right() - pane.right()).abs() < px(0.5)
                && (outline.bounds.top() - pane.top()).abs() < px(0.5)
        });
    assert!(
        list_ring.as_ref().is_some_and(|ring| ring.whole),
        "the list's ring on {pane:?}: {list_ring:?}"
    );
    // [Staged 3, alpha, beta, notes, Unstaged 1, omega]: the cursor goes
    // with notes.txt to its Staged row, not to omega.txt, the row that
    // took its place among Unstaged.
    assert!(unstaged(cx, "omega.txt").is_some(), "omega.txt stays");
    assert_eq!(
        cursor(cx),
        Some((notes_index, gitturtle_core::ChangeArea::Staged)),
        "the cursor on notes.txt's Staged row"
    );

    // The file edited again, a passive refresh brings its row back.
    std::fs::write(root.join("notes.txt"), "edited again\n").unwrap();
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.queue_automatic_refresh(
                crate::local_refresh::LocalChange {
                    worktree: true,
                    ..Default::default()
                },
                window,
                cx,
            )
        })
    });
    quiet(cx);
    let returned = unstaged_notes(cx).expect("notes.txt's Unstaged row returns");
    assert!(
        !ringed(cx, returned),
        "the returning row's Stage draws no ring"
    );
    assert!(
        !cx.update(|window, cx| app.read(cx).working_control_focused(window, cx)),
        "no control in the list holds focus"
    );
    enter(cx);
    assert!(
        app.read_with(cx, |app, _| app.operation_task.is_none()),
        "Enter stages nothing more"
    );
    assert!(list_focused, "focus returned to the list as the row left");
    assert!(
        cx.update(|window, cx| app.read(cx).file_focus.is_focused(window)),
        "the list keeps focus"
    );
}

/// A row's Stage whose file then leaves Working Changes gives focus back
/// to the list too, and the cursor takes the row that took its place: at
/// 13 pt in a 1480 × 973 window, notes.txt staged and then written back
/// to its committed text, so it stands in Staged and in Unstaged, with
/// omega.txt untracked after it, and the cursor on its Unstaged row, Tab
/// from the list onto that row's Stage and Enter stages it, which leaves
/// nothing of it to commit or stage: both its rows leave the list, focus
/// returns to the list, which draws its ring, and the cursor goes to
/// omega.txt, the row that took its place among Unstaged (DESIGN.md,
/// "Keyboard focus").
#[gpui::test]
async fn a_stage_whose_file_leaves_working_changes_gives_the_cursor_to_its_neighbour(
    cx: &mut TestAppContext,
) {
    let (fixture, app, cx) = working_window(cx).await;
    let root = fixture.path().join("narrow");
    cx.update(|_, cx| {
        crate::appearance::ThemeChoice::Midnight.apply(None, cx);
        cx.set_reduce_motion(true);
    });
    cx.simulate_resize(size(px(1480.), px(973.)));
    let committed = fixture_git_output(&root, &["show", "HEAD:notes.txt"]);
    assert!(committed.status.success(), "notes.txt is committed");
    fixture_git(&root, &["add", "notes.txt"]);
    std::fs::write(root.join("notes.txt"), &committed.stdout).unwrap();
    std::fs::write(root.join("omega.txt"), "omega\n").unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    settle(&app, cx).await;
    crate::path_filter::filters_land(&app, cx);
    draw(cx);
    let row_of = |cx: &mut VisualTestContext, name: &str, group| {
        app.read_with(cx, |app, _| {
            let status = app.shown_working_status().expect("a status");
            app.working_rows
                .iter()
                .enumerate()
                .find_map(|(at, row)| match row {
                    crate::workspace::WorkingRow::File(index, area)
                        if *area == group
                            && status.entries[*index].path == std::path::Path::new(name) =>
                    {
                        Some((at, *index))
                    }
                    _ => None,
                })
        })
    };
    let unstaged = gitturtle_core::ChangeArea::Unstaged;
    // [Staged 3, alpha, beta, notes, Unstaged 2, notes, omega]
    assert!(
        row_of(cx, "notes.txt", gitturtle_core::ChangeArea::Staged).is_some(),
        "notes.txt among Staged"
    );
    let (notes, notes_index) = row_of(cx, "notes.txt", unstaged).expect("notes.txt among Unstaged");
    assert!(
        row_of(cx, "omega.txt", unstaged).is_some(),
        "omega.txt among Unstaged"
    );
    let accent: Hsla = cx.read(|cx| rgb(palette(cx).accent).into());
    let ringed = |cx: &mut VisualTestContext, position: usize| {
        let selector: &'static str = format!("working-stage-{position}").leak();
        cx.debug_bounds(selector).is_some_and(|stage| {
            crate::focus_ring::painted_outlines(cx, accent)
                .iter()
                .any(|ring| {
                    ring.bounds.intersects(&stage)
                        && (ring.bounds.size.width - stage.size.width).abs() <= px(10.)
                })
        })
    };
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.choose_working_selection(notes_index, unstaged, false, false, window, cx);
            window.focus(&app.file_focus, cx);
            app.focus_ring.mark(window);
        })
    });
    settle(&app, cx).await;
    draw(cx);
    for _ in 0..8 {
        cx.simulate_keystrokes("tab");
        draw(cx);
        if ringed(cx, notes) {
            break;
        }
    }
    assert!(ringed(cx, notes), "Tab reaches notes.txt's Unstaged Stage");
    let enter = gpui::Keystroke::parse("enter").unwrap();
    cx.simulate_event(gpui::KeyDownEvent {
        keystroke: enter.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(gpui::KeyUpEvent { keystroke: enter });
    let write = app
        .update(cx, |app, _| app.operation_task.take())
        .expect("Enter runs the Stage");
    write.await;
    settle(&app, cx).await;
    crate::path_filter::filters_land(&app, cx);
    draw(cx);
    // [Staged 2, alpha, beta, Unstaged 1, omega]
    assert!(
        app.read_with(cx, |app, _| app
            .work_status
            .as_ref()
            .expect("a status")
            .entries
            .iter()
            .all(|entry| entry.path != std::path::Path::new("notes.txt"))),
        "notes.txt left Working Changes"
    );
    assert!(
        cx.update(|window, cx| app.read(cx).file_focus.is_focused(window)),
        "focus returned to the list"
    );
    let pane = cx.debug_bounds("working-pane").expect("the list");
    let list_ring = crate::focus_ring::painted_outlines(cx, accent)
        .into_iter()
        .find(|outline| {
            (outline.bounds.left() - pane.left()).abs() < px(0.5)
                && (outline.bounds.right() - pane.right()).abs() < px(0.5)
                && (outline.bounds.top() - pane.top()).abs() < px(0.5)
        });
    assert!(
        list_ring.as_ref().is_some_and(|ring| ring.whole),
        "the list's ring on {pane:?}: {list_ring:?}"
    );
    let (_, omega) = row_of(cx, "omega.txt", unstaged).expect("omega.txt stays");
    assert_eq!(
        app.read_with(cx, |app, _| app.shown_working_cursor()),
        Some((omega, unstaged)),
        "the cursor on omega.txt, the row that took notes.txt's place"
    );
}

/// The short Working body's track lies over the list's rows and its
/// focus ring, so it paints no fill and no edge there: at 13 and 18 pt in
/// a 461 × 490 window, with the list focused from the keyboard, nothing
/// painted after the list's ring lies over its right side, the thumb
/// lying 3 px inside it, and no quad fills the track. The kit's track
/// was filled with the canvas, painted after the list, which took the
/// ring's right side, the selected row's end and the composer's divider
/// for the track's height.
#[gpui::test]
async fn the_working_bodys_track_paints_nothing_over_the_list(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    cx.update(|_, cx| {
        crate::appearance::ThemeChoice::Midnight.apply(None, cx);
        cx.set_reduce_motion(true);
    });
    cx.simulate_resize(size(px(461.), px(490.)));
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                window.focus(&app.file_focus, cx);
                app.focus_ring.mark(window);
            })
        });
        draw(cx);
        let at = format!("{text} pt at 461 × 490");
        assert!(
            app.read_with(cx, |app, _| app.working_body.scroll().max_offset().y) > px(0.),
            "{at}: the body scrolls"
        );
        let body = cx.debug_bounds("working-body").expect("the body");
        let pane = cx.debug_bounds("working-pane").expect("the list");
        let accent: Hsla = cx.read(|cx| rgb(palette(cx).accent).into());
        let ring = crate::focus_ring::painted_outlines(cx, accent)
            .into_iter()
            .find(|outline| {
                (outline.bounds.right() - pane.right()).abs() < px(0.5)
                    && (outline.bounds.top() - pane.top()).abs() < px(0.5)
            })
            .unwrap_or_else(|| panic!("{at}: the list's ring on {pane:?}"));
        assert!(ring.whole, "{at}: the list's ring {ring:?} whole");
        let side = Bounds::from_corners(
            point(ring.bounds.right() - ring.width, ring.bounds.top()),
            ring.bounds.bottom_right(),
        );
        let track = Bounds::from_corners(
            point(body.right() - Scrollbar::width(), body.top()),
            body.bottom_right(),
        );
        let over: Vec<_> = cx.update(|window, _| {
            let scale = window.scale_factor();
            let logical = |value: ScaledPixels| px(value.as_f32() / scale);
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| !quad.background.is_transparent())
                .map(|quad| {
                    let bounds = Bounds::from_corners(
                        point(logical(quad.bounds.left()), logical(quad.bounds.top())),
                        point(logical(quad.bounds.right()), logical(quad.bounds.bottom())),
                    );
                    (bounds, quad.order)
                })
                .filter(|(bounds, order)| {
                    let covers = bounds.intersect(&side);
                    let fills = (bounds.left() - track.left()).abs() < px(0.5)
                        && (bounds.size.width - track.size.width).abs() < px(0.5)
                        && bounds.size.height >= track.size.height - px(0.5);
                    fills
                        || (*order > ring.order
                            && covers.size.width > px(0.)
                            && covers.size.height > px(0.))
                })
                .collect()
        });
        assert!(
            over.is_empty(),
            "{at}: painted over the list's ring {side:?}: {over:?}"
        );
        let thumb = crate::tags::tests::painted_thumb(cx, track).expect("a thumb");
        assert!(
            side.left() - thumb.right() >= px(3.) - px(0.01),
            "{at}: the thumb {thumb:?} 3 px inside the ring {side:?}"
        );
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The short Working body's thumb rests on its rows, its track unfilled,
/// so it paints the thumb fitted to them (`Palette::over_rows_thumb`),
/// 2:1 on the panel and on a hovered, selected and hovered selected row,
/// at 18 pt in a 461 × 490 window in Midnight, where the palette's thumb
/// stood 1.46:1 on the selected row, and in Braden; hovered and dragged,
/// it takes secondary text, the palette's hovered thumb, as every thumb
/// does.
#[gpui::test]
async fn the_working_bodys_thumb_takes_the_thumb_fitted_to_its_rows(cx: &mut TestAppContext) {
    use crate::tags::tests::{painted_thumb, painted_thumb_fill};
    let (_fixture, app, cx) = working_window(cx).await;
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(461.), px(490.)));
    let fill = |color: u32| Some(gpui_kit::Background::from(Hsla::from(rgb(color))));
    for choice in [
        appearance::ThemeChoice::Midnight,
        appearance::ThemeChoice::Daylight,
    ] {
        cx.update(|_, cx| choice.apply(None, cx));
        draw(cx);
        let at = format!("{} at 18 pt in 461 × 490", choice.label());
        assert!(
            app.read_with(cx, |app, _| app.working_body.scroll().max_offset().y) > px(0.),
            "{at}: the body scrolls"
        );
        let (fitted, thumb, hovered) = cx.read(|cx| {
            let palette = palette(cx);
            (
                appearance::labels(cx).over_rows_thumb,
                palette.scrollbar_thumb(),
                palette.muted,
            )
        });
        if choice == appearance::ThemeChoice::Midnight {
            assert_ne!(fitted, thumb, "{at}: the thumb moves off its selected row");
        }
        let body = cx.debug_bounds("working-body").expect("the body");
        let track = Bounds::from_corners(
            point(body.right() - Scrollbar::width(), body.top()),
            body.bottom_right(),
        );
        assert_eq!(
            painted_thumb_fill(cx, track),
            fill(fitted),
            "{at}: the thumb in #{fitted:06x}, not the palette's #{thumb:06x}"
        );
        let center = painted_thumb(cx, track).expect("a thumb").center();
        cx.simulate_mouse_move(center, None, Modifiers::default());
        draw(cx);
        assert_eq!(
            painted_thumb_fill(cx, track),
            fill(hovered),
            "{at}: the hovered thumb in secondary text #{hovered:06x}"
        );
        // Dragged, with the pointer moved off it beside the track, it
        // keeps secondary text.
        let beside = point(body.left() + px(4.), center.y);
        cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(beside, MouseButton::Left, Modifiers::default());
        draw(cx);
        assert_eq!(
            painted_thumb_fill(cx, track),
            fill(hovered),
            "{at}: the dragged thumb in secondary text #{hovered:06x}"
        );
        cx.simulate_mouse_up(beside, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::default());
        draw(cx);
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Beside the short body's scroll cue the rows keep their content and
/// their controls' rings out of the track at every interface size and at
/// fractional scales: the composer's trailing room with its `px_3` as
/// the layout draws it, at least that inset's floor on a device pixel,
/// and a list row's whole trailing inset each reach the gutter, on a
/// device pixel; without the gutter a row keeps its `px_3` alone. Rounded
/// up alone, the composer's room fell short of the gutter at 14 pt at
/// 175 %.
#[test]
fn rows_beside_the_scroll_cue_keep_the_gutter_at_every_scale() {
    use crate::workspace::{row_end, trailing_room};
    let gutter = crate::tags::ScrollCue::gutter();
    let mut failures = Vec::new();
    for scale in [1., 1.25, 1.5, 1.75, 2., 2.25, 3.] {
        let device = |value: Pixels| f32::from(value) * scale;
        let on_pixel = |value: Pixels| (device(value) - device(value).round()).abs() < 1e-3;
        for text in 13..=18 {
            let inset = px(text as f32 * 0.75);
            let at = format!("{text} pt at {}%", scale * 100.);
            let trailing = trailing_room(gutter, inset, scale);
            let drawn = px(device(inset).floor() / scale);
            if !on_pixel(trailing) || device(trailing + drawn) < device(gutter) - 1e-3 {
                failures.push(format!("{at}: the composer's {trailing:?} and {drawn:?}"));
            }
            let end = row_end(trailing, inset, scale);
            if !on_pixel(end) || device(end) < device(gutter) - 1e-3 {
                failures.push(format!("{at}: a list row's {end:?}"));
            }
            if trailing_room(Pixels::ZERO, inset, scale) != Pixels::ZERO
                || row_end(Pixels::ZERO, inset, scale) != inset
            {
                failures.push(format!("{at}: room kept without the gutter"));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// At 18 pt in a 461 × 490 window the Working inspector is 156.5 px wide
/// and its list and composer scroll together beside the scroll cue's
/// 19 px gutter, whose track lies over their rows' 13.5 px trailing
/// inset. What the body holds is fitted to the width the gutter leaves
/// beyond that inset, in the frame that keeps it, so nothing is cut at
/// the track: the filter reads "Filter" inside its field, the title's
/// counter "0/72", Commit "Commit" whole beside its icon, and each file
/// row its whole name, with what the narrow row order leaves beside it,
/// inside the row, ending where the track begins: the bare status glyph
/// a `gap_2` from the name and the folder below it, without the tile,
/// the status word or the Stage or Unstage control. In a 640 × 680
/// window at that size, scrolling too, the rows keep their fuller form:
/// the tile, the folder, the status word and the control. Fitted to the
/// inspector's width, they were laid out a gutter too wide.
#[gpui::test]
async fn a_scrolling_working_body_fits_what_it_holds_beside_its_gutter(cx: &mut TestAppContext) {
    use crate::workspace::FILTER_SHORT_PLACEHOLDER;
    let (_fixture, app, cx) = working_window(cx).await;
    cx.update(|_, cx| {
        crate::appearance::ThemeChoice::Midnight.apply(None, cx);
        cx.set_reduce_motion(true);
    });
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
    // Only the names and icons the settled layout gives.
    COMPACT_LABELS.with(|names| names.borrow_mut().clear());
    CONTROL_ICONS.with(|icons| icons.borrow_mut().clear());
    app.update(cx, |_, cx| cx.notify());
    draw(cx);
    let bounds = |cx: &mut VisualTestContext, selector: &'static str| {
        cx.debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} drawn"))
    };
    let width_of = |cx: &mut VisualTestContext, text: &str, size: Pixels, weight: FontWeight| {
        cx.update(|window, _| shaped_width(text, size, weight, window))
    };
    let (rem, inset, regular) = cx.update(|window, _| {
        (
            window.rem_size(),
            window.pixel_snap(window.rem_size() * 0.75),
            window.text_style().font_weight,
        )
    });
    let body = bounds(cx, "working-body");
    assert_eq!(body.size.width, px(156.5), "the inspector's width");
    assert!(
        app.read_with(cx, |app, _| app.working_body.scroll().max_offset().y) > px(0.),
        "the body scrolls"
    );
    assert!(cx.debug_bounds("working-body-scrollbar").is_some());
    let gutter = crate::tags::ScrollCue::gutter();
    let composer = bounds(cx, "commit-composer");
    assert!(
        (composer.right() - body.right()).abs() < px(0.01),
        "the composer {composer:?} spans {body:?} beneath the track"
    );
    // The filter's placeholder, whole in its field.
    let (placeholder, field) = app.read_with(cx, |app, cx| {
        let filter = app.working_filter.read(cx);
        (
            filter.presentation().placeholder().clone(),
            filter.text_bounds().expect("the filter's text laid out"),
        )
    });
    assert_eq!(placeholder.as_ref(), FILTER_SHORT_PLACEHOLDER);
    let filter = width_of(cx, &placeholder, appearance::ui_text(12.), regular);
    assert!(
        filter <= field.size.width,
        "{placeholder:?} {filter:?} in {field:?}"
    );
    // Its column ends the gutter short of the body's right.
    let (start, end) = (
        composer.left() + inset - px(0.5),
        body.right() - gutter + px(0.5),
    );
    // The counter, whole inside the composer's column.
    let counter = bounds(cx, "commit-title-counter");
    assert_eq!(
        counter.size.width,
        width_of(cx, "0/72", appearance::ui_text(11.), regular).ceil(),
        "the counter reads \"0/72\""
    );
    for selector in ["commit-title-name", "commit-title-counter", "commit-staged"] {
        let part = bounds(cx, selector);
        assert!(
            part.left() >= start && part.right() <= end,
            "{selector} {part:?} inside {start:?}..{end:?}"
        );
    }
    // Commit reads "Commit", drawn whole beside its icon inside the edge
    // a disabled action keeps; it keeps its whole label as its
    // accessible name.
    let commit = bounds(cx, "commit-staged");
    let edge = commit.size.width - rem * 0.625 * 2. - px(2.);
    let beside = edge - px(16.) - rem * 0.5;
    let label = width_of(cx, "Commit", rem, regular);
    assert!(
        label <= beside,
        "\"Commit\" {label:?} beside its icon in {beside:?}"
    );
    assert_eq!(
        CONTROL_ICONS
            .with(|icons| icons.borrow().get("commit-staged").cloned())
            .as_deref(),
        Some("icons/commit.svg"),
        "Commit draws its icon"
    );
    let whole = app.read_with(cx, |app, cx| app.commit_action_label(cx));
    assert_eq!(
        COMPACT_LABELS.with(|names| names.borrow().get("commit-staged").cloned()),
        Some(whole.into()),
        "Commit keeps its whole label as its name"
    );
    // Each file row: its whole name and its folder, and the status mark
    // and control the narrow row order leaves it (DESIGN.md: the word
    // leaves first, the tile gives way to its glyph so the control
    // stays, then the control leaves, and the glyph last), inside the
    // row and the list.
    let pane = bounds(cx, "working-pane");
    let files: Vec<(usize, String)> = app.read_with(cx, |app, _| {
        let entries = &app.work_status.as_ref().expect("a status").entries;
        app.working_rows
            .iter()
            .enumerate()
            .filter_map(|(position, row)| match row {
                workspace::WorkingRow::File(index, _) => Some((
                    position,
                    entries[*index]
                        .path
                        .file_name()
                        .expect("a file name")
                        .to_string_lossy()
                        .into_owned(),
                )),
                _ => None,
            })
            .collect()
    });
    let mut drawn = 0;
    for (position, name) in files {
        let Some(row) = cx.debug_bounds(format!("working-row-{position}").leak()) else {
            continue;
        };
        if row.bottom() <= pane.top() || row.top() >= pane.bottom() {
            continue;
        }
        drawn += 1;
        assert!(
            row.right() <= pane.right() + px(0.01),
            "row {position} {row:?} inside the list {pane:?}"
        );
        let part = |cx: &mut VisualTestContext, kind: &str| {
            cx.debug_bounds(format!("working-{kind}-{position}").leak())
        };
        let (tile, glyph, status, stage) = (
            part(cx, "tile"),
            part(cx, "glyph"),
            part(cx, "status"),
            part(cx, "stage"),
        );
        assert!(
            status.is_none() || tile.is_some(),
            "row {position}: its status word only beside its tile"
        );
        assert!(
            tile.is_some() || glyph.is_some() || stage.is_none(),
            "row {position}: its control only beside a status mark, which leaves last"
        );
        let text = bounds(cx, format!("working-path-{position}").leak());
        // The named form: the glyph a `gap_2` from the name, its folder
        // below it, and nothing else beside it.
        let folder = part(cx, "folder");
        assert_eq!(
            (
                tile.is_some(),
                glyph.is_some(),
                folder.is_some(),
                status.is_some(),
                stage.is_some()
            ),
            (false, true, true, false, false),
            "row {position}: (tile, glyph, folder, status word, control)"
        );
        let spacing = text.left() - glyph.expect("the glyph").right();
        assert!(
            (spacing - rem * 0.5).abs() < px(0.5),
            "row {position}'s glyph {spacing:?} from its name"
        );
        let shown = bounds(cx, format!("working-name-{position}").leak());
        let whole = width_of(cx, &name, appearance::ui_text(12.), FontWeight::MEDIUM);
        assert!(
            whole <= shown.size.width + px(0.01),
            "row {position} reads {name:?} whole: {whole:?} in {shown:?}"
        );
        let parts = [
            ("tile", tile),
            ("glyph", glyph),
            ("status word", status),
            ("control", stage),
            ("name and folder", Some(text)),
        ];
        // Inside the row, its content the gutter short of its right,
        // where the track begins.
        for (part, at) in parts {
            let Some(at) = at else { continue };
            assert!(
                at.left() >= row.left() && at.right() <= row.right() - gutter + px(0.5),
                "row {position}'s {part} {at:?} inside {row:?}"
            );
        }
    }
    assert!(drawn > 0, "the list draws a file row");
    // The fuller form at 18 pt in a 640 × 680 window, which scrolls too.
    cx.simulate_resize(size(px(640.), px(680.)));
    draw(cx);
    assert!(
        app.read_with(cx, |app, _| app.working_body.scroll().max_offset().y) > px(0.),
        "the body scrolls in 640 × 680"
    );
    let first = app.read_with(cx, |app, _| {
        app.working_rows
            .iter()
            .position(|row| matches!(row, workspace::WorkingRow::File(..)))
            .expect("a file row")
    });
    let part = |cx: &mut VisualTestContext, kind: &str| {
        cx.debug_bounds(format!("working-{kind}-{first}").leak())
            .is_some()
    };
    assert_eq!(
        (
            part(cx, "tile"),
            part(cx, "glyph"),
            part(cx, "folder"),
            part(cx, "status"),
            part(cx, "stage")
        ),
        (true, false, true, true, true),
        "row {first} in 640 × 680: (tile, glyph, folder, status word, control)"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Where the list and the composer scroll together, the title's counter
/// and the description's "· optional" are fitted to the composer's
/// column beside the scroll cue's gutter, not to the inspector's width:
/// 490 px tall at 18 pt in a 517 and a 531 px wide window, at 16 pt in
/// a 461 and a 474 px one and at 15 pt in a 433 and a 444 px one, where
/// the whole counter or "Description · optional" fits the inspector's
/// width but not the column, which ends the gutter short of the body's
/// right, both lie inside the column, in the form that fits it. Fitted
/// to the inspector's width beside the whole gutter, the counter ran
/// past the column at 18 pt from 515 to 532 px wide and the note from
/// 530 to 547, and at 16 pt both from 461 to 478; beside the gutter less
/// the rows' inset, from 515 to 519 and 530 to 533 at 18 pt, 458 to 464
/// and 471 to 477 at 16 pt, and 430 to 436 and 442 to 447 at 15 pt.
#[gpui::test]
async fn a_scrolling_working_body_fits_its_counter_and_note_beside_the_gutter(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, cx) = working_window(cx).await;
    cx.update(|_, cx| {
        crate::appearance::ThemeChoice::Midnight.apply(None, cx);
        cx.set_reduce_motion(true);
    });
    let gutter = crate::tags::ScrollCue::gutter();
    let mut failures = Vec::new();
    let cases = [
        (18, 517.),
        (18, 531.),
        (16, 461.),
        (16, 474.),
        (15, 433.),
        (15, 444.),
    ];
    for (text, width) in cases {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(490.)));
        draw(cx);
        app.update(cx, |_, cx| cx.notify());
        draw(cx);
        let at = format!("{text} pt at {width} × 490");
        assert!(
            app.read_with(cx, |app, _| app.working_body.scroll().max_offset().y) > px(0.),
            "{at}: the body scrolls"
        );
        let body = cx.debug_bounds("working-body").expect("the body");
        let end = body.right() - gutter + px(0.5);
        for selector in [
            "commit-title-counter",
            "commit-description-name",
            "commit-description-optional",
        ] {
            if let Some(bounds) = cx.debug_bounds(selector)
                && bounds.right() > end
            {
                failures.push(format!("{at}: {selector} {bounds:?} past {end:?}"));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The scroll cue's gutter follows whether the Working body scrolls, and
/// no height flips between the two forms: around the height where the
/// list and the composer begin to scroll together at 18 pt in a 461 px
/// window, a pixel at a time as the window shortens and then as it grows
/// again, each height settles on one form, the gutter and the scrollbar
/// kept exactly where the body scrolls, Commit then ending the gutter
/// short of the body's right and otherwise the composer's inset, the
/// frames drawn on the way lay the composer's rows out at another width
/// once at most, never back, and a frame drawn once settled changes
/// nothing. The frame that stops scrolling, which keeps the gutter the
/// frame before kept, lays the rows fitted beside it out at that width,
/// the gutter less their inset short of the body's right, not across
/// the body's whole width.
#[gpui::test]
async fn the_working_body_settles_on_one_form_at_its_scroll_threshold(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    cx.update(|_, cx| {
        crate::appearance::ThemeChoice::Midnight.apply(None, cx);
        cx.set_reduce_motion(true);
    });
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    let gutter = crate::tags::ScrollCue::gutter();
    let inset = cx.update(|window, _| window.rem_size() * 0.75);
    let scrolls = |cx: &mut VisualTestContext, height: f32| {
        cx.simulate_resize(size(px(461.), px(height)));
        draw(cx);
        draw(cx);
        app.read_with(cx, |app, _| app.working_body.scroll().max_offset().y) > px(0.)
    };
    // The heights between which the body begins to scroll.
    let (mut low, mut high) = (490., 1100.);
    assert!(scrolls(cx, low), "the body scrolls at 461 × {low}");
    assert!(!scrolls(cx, high), "the body fits at 461 × {high}");
    while high - low > 1. {
        let middle = ((low + high) / 2.).round();
        if scrolls(cx, middle) {
            low = middle;
        } else {
            high = middle;
        }
    }
    let steps = (0..12).map(|step| high + 6. - step as f32);
    let heights: Vec<f32> = steps.clone().chain(steps.rev()).collect();
    let (mut before, mut stopped) = (None, 0);
    for height in heights {
        let at = format!("18 pt in 461 × {height}");
        app.read_with(cx, |app, _| {
            app.working_probe.frames.borrow_mut().clear();
            app.working_probe.line.set(workspace::ProbeLine::Watch)
        });
        cx.simulate_resize(size(px(461.), px(height)));
        draw(cx);
        draw(cx);
        let frames = app.read_with(cx, |app, _| {
            app.working_probe.line.set(workspace::ProbeLine::Off);
            std::mem::take(&mut *app.working_probe.frames.borrow_mut())
        });
        let body = cx.debug_bounds("working-body").expect("the body");
        let composer = cx.debug_bounds("commit-composer").expect("the composer");
        let commit = cx.debug_bounds("commit-staged").expect("Commit");
        let scrolled =
            app.read_with(cx, |app, _| app.working_body.scroll().max_offset().y) > px(0.);
        assert!(
            (composer.right() - body.right()).abs() < px(0.01),
            "{at}: {composer:?} spans {body:?}"
        );
        let kept = (commit.right() - (body.right() - gutter)).abs() < px(0.5);
        assert!(
            kept == scrolled && (kept || (commit.right() - (body.right() - inset)).abs() < px(0.5)),
            "{at}: the gutter kept {kept}, the body scrolls {scrolled}: {commit:?} in {body:?}"
        );
        assert_eq!(
            cx.debug_bounds("working-body-scrollbar").is_some(),
            scrolled,
            "{at}: the scrollbar where the body scrolls"
        );
        let laid_out: Vec<Pixels> = frames
            .iter()
            .filter_map(|frame| frame.rows.map(|rows| rows.right()))
            .collect();
        // The width the composer is laid out at changes once at most,
        // to the settled one, and never back.
        let changes = laid_out
            .windows(2)
            .filter(|pair| (pair[0] - pair[1]).abs() >= px(0.01))
            .count();
        // The composer's rows, Commit's container, end an inset past it.
        let rows = commit.right() + inset;
        assert!(
            changes <= 1
                && laid_out
                    .last()
                    .is_some_and(|right| (*right - rows).abs() < px(0.5)),
            "{at}: the composer's rows laid out at {laid_out:?}, settling at {rows:?}"
        );
        // The frame that stops scrolling keeps the gutter the frame
        // before it kept, and lays the rows fitted beside it out at that
        // width; the next gives it back.
        if before == Some(true) && !scrolled {
            stopped += 1;
            let beside = body.right() - (gutter - inset);
            assert!(
                laid_out
                    .first()
                    .is_some_and(|right| (*right - beside).abs() < px(0.5)),
                "{at}: the frame that stops scrolling laid the composer's rows out at \
                 {laid_out:?}, not beside the gutter at {beside:?}"
            );
        }
        before = Some(scrolled);
        app.update(cx, |_, cx| cx.notify());
        draw(cx);
        assert_eq!(
            cx.debug_bounds("commit-composer").expect("the composer"),
            composer,
            "{at}: a frame drawn once settled moves nothing"
        );
    }
    assert_eq!(
        stopped, 1,
        "the walk grows past the height where it stops scrolling"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// At 18 pt in a 461 × 490 window, where the list and the composer
/// scroll together and the list keeps only its floor, staging the
/// selected file from the keyboard keeps it among the rows the list
/// shows, whole, with the list in the body's view. With nothing staged
/// the floor is three rows and End selects Unstaged's last file, which
/// the list scrolls to below its others. The rows there draw no Stage
/// control, so Shift+F10 opens the row's menu on Stage and Enter stages
/// the file: it moves to the Staged group's first row, the floor gives up
/// the Unstaged heading, and the list's own scroll shows the file there.
#[gpui::test]
async fn staging_from_the_list_keeps_the_selected_file_among_its_rows(cx: &mut TestAppContext) {
    let (fixture, app, cx) = working_window(cx).await;
    cx.update(|_, cx| {
        crate::appearance::ThemeChoice::Midnight.apply(None, cx);
        cx.set_reduce_motion(true);
        // The app's keys, which a test window binds none of.
        crate::shortcuts::bind_keys(cx);
        crate::native_accessibility::bind_keys(cx);
    });
    let root = fixture.path().join("narrow");
    fixture_git(&root, &["reset", "--quiet"]);
    watcher_reload(&app, cx);
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
    draw(cx);
    let max = app.read_with(cx, |app, _| app.working_body.scroll().max_offset().y);
    assert!(max > px(0.), "the body scrolls");
    let path_of = |app: &GitTurtle, index: usize| {
        app.work_status.as_ref().expect("a status").entries[index]
            .path
            .clone()
    };
    let last = app.read_with(cx, |app, _| {
        app.working_rows
            .iter()
            .filter_map(|row| match row {
                workspace::WorkingRow::File(index, area) => Some((*index, *area)),
                _ => None,
            })
            .next_back()
            .expect("a file row")
    });
    let selected_path = app.read_with(cx, |app, _| path_of(app, last.0));
    let list = app.read_with(cx, |app, _| app.file_focus.clone());
    cx.update(|window, cx| window.focus(&list, cx));
    draw(cx);
    cx.simulate_keystrokes("end");
    settle(&app, cx).await;
    assert_eq!(
        app.read_with(cx, |app, _| app.working_selected),
        Some(last),
        "End selects the last file"
    );
    // The selected file's row, whole among the rows the list shows, and
    // the list whole in the body's view.
    let assert_selected_shown = |cx: &mut VisualTestContext, at: &str| {
        let position = app.read_with(cx, |app, _| {
            let selected = app.working_selected.expect("a selected file");
            app.working_rows
                .iter()
                .position(|row| {
                    matches!(row, workspace::WorkingRow::File(index, area)
                        if (*index, *area) == selected)
                })
                .expect("the selected file's row")
        });
        let (row, border) = cx.update(|window, cx| {
            (
                window.pixel_snap(px(app.read(cx).settings.density.file_row_height())),
                window.pixel_snap(px(1.)),
            )
        });
        let body = cx.debug_bounds("working-body").expect("the body");
        let pane = cx.debug_bounds("working-pane").expect("the list");
        let selector: &'static str = format!("working-row-{position}").leak();
        let item = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{at}: the selected row {position} drawn"));
        let slack = px(0.01);
        assert!(
            item.size.height >= row - slack
                && item.top() + slack >= pane.top() + border
                && item.bottom() <= pane.bottom() - border + slack,
            "{at}: the selected row {item:?} whole in the list {pane:?}"
        );
        assert!(
            pane.top() + slack >= body.top() && pane.bottom() <= body.bottom() + slack,
            "{at}: the list {pane:?} in the body {body:?}"
        );
    };
    assert_selected_shown(cx, "the last file selected");
    // Its menu, from the keyboard, opens on Stage.
    cx.simulate_keystrokes("shift-f10");
    cx.executor().run_until_parked();
    draw(cx);
    assert!(
        app.read_with(cx, |app, _| app.file_menu.is_some()),
        "Shift+F10 opens the row's menu"
    );
    cx.simulate_keystrokes("enter");
    let write = app
        .update(cx, |app, _| app.operation_task.take())
        .expect("Enter on Stage runs the Stage");
    write.await;
    settle(&app, cx).await;
    crate::path_filter::filters_land(&app, cx);
    draw(cx);
    draw(cx);
    let staged = app.read_with(cx, |app, _| {
        app.work_status
            .as_ref()
            .expect("a status")
            .entries
            .iter()
            .filter(|entry| entry.staged.is_some())
            .map(|entry| entry.path.clone())
            .collect::<Vec<_>>()
    });
    assert_eq!(
        staged,
        std::slice::from_ref(&selected_path),
        "the selected file staged"
    );
    assert!(app.read_with(cx, |app, _| matches!(
        app.working_rows[..2],
        [
            workspace::WorkingRow::Heading(..),
            workspace::WorkingRow::File(..)
        ]
    )));
    let selected = app.read_with(cx, |app, _| app.working_selected);
    assert_eq!(
        selected.map(|(index, area)| (app.read_with(cx, |app, _| path_of(app, index)), area)),
        Some((selected_path, gitturtle_core::ChangeArea::Staged)),
        "the selection follows the file into Staged"
    );
    assert_selected_shown(cx, "the selected file staged");
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The Working inspector gives way in DESIGN.md's one order as its
/// window shortens, at the default size and at 18 pt and at scales 1,
/// 1.25 and 2: the controls share one row, then the composer's heading
/// leaves, and only then do the list and the composer scroll together,
/// so no height keeps the heading and scrolls. The composer's least
/// height counts its Description section with one line of its field,
/// as the body's layout does before it scrolls: counted without it, the
/// heading scrolled with the composer at 13 pt in a 461 × 490 window.
/// Each height is a whole device pixel, so a walk meets the very height
/// where the body holds the list's floor and that least height exactly.
#[gpui::test]
async fn the_composer_heading_leaves_before_the_short_body_scrolls(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    let default_scale = cx.update(|window, _| window.scale_factor());
    // Whether a window `height` tall keeps the heading, and whether its
    // body scrolls.
    let form = |cx: &mut VisualTestContext, height: f32| {
        cx.simulate_resize(size(px(461.), px(height)));
        draw(cx);
        let heading = cx.debug_bounds("commit-composer-heading").is_some();
        let scrolls = app.read_with(cx, |app, _| app.working_body.scroll().max_offset().y) > px(0.);
        (heading, scrolls)
    };
    for scale in [1., 1.25, 2.] {
        cx.update(|window, _| window.set_scale_factor(scale));
        for text in [13, 18] {
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            let at = |height: f32| format!("{text} pt at scale {scale} in 461 × {height}");
            // The heights, in whole device pixels, between which the
            // heading leaves.
            let (mut low, mut high) = (400., 1100.);
            assert_eq!(form(cx, high), (true, false), "{}", at(high));
            let (heading, scrolls) = form(cx, low);
            assert!(!heading && scrolls, "{}: the body scrolls", at(low));
            while high - low > 1.5 / scale {
                let middle = ((low + high) / 2. * scale).round() / scale;
                if form(cx, middle).0 {
                    high = middle;
                } else {
                    low = middle;
                }
            }
            // Around it, a device pixel at a time: the heading leaves
            // first, then the body scrolls.
            let mut left = false;
            for step in 0..=(12. * scale) as usize {
                let height = high + 6. - step as f32 / scale;
                let (heading, scrolls) = form(cx, height);
                assert!(!(heading && scrolls), "{}: the heading scrolls", at(height));
                left |= !heading && !scrolls;
            }
            assert!(
                left,
                "{}: the heading leaves before the body scrolls",
                at(high)
            );
        }
    }
    cx.update(|window, cx| {
        window.set_scale_factor(default_scale);
        appearance::apply_text_sizes(13, 12, window, cx)
    });
}

/// Tab and Shift-Tab leave the commit description for the next and the
/// previous stop, as on every other stop, and add nothing to its text:
/// the kit's multi-line field indents with them, so focus never left it.
#[gpui::test]
async fn tab_and_shift_tab_leave_the_commit_description(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    cx.simulate_resize(size(px(1480.), px(980.)));
    draw(cx);
    assert!(cx.debug_bounds("commit-description").is_some());
    let (title, description) = app.read_with(cx, |app, cx| {
        (
            app.commit_title.read(cx).focus_handle(cx),
            app.commit_message.read(cx).focus_handle(cx),
        )
    });
    let text = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, cx| {
            app.commit_message.read(cx).value().to_string()
        })
    };
    cx.update(|window, cx| window.focus(&description, cx));
    cx.simulate_input("Why this change");
    draw(cx);
    cx.simulate_keystrokes("tab");
    draw(cx);
    let next = cx
        .update(|window, cx| window.focused(cx))
        .expect("Tab leaves focus on a stop");
    assert_ne!(next, description, "Tab leaves the description");
    assert!(
        !cx.update(|window, _| window.context_stack().is_empty()),
        "the frame draws the stop after the description"
    );
    assert_eq!(text(cx), "Why this change", "Tab adds nothing");
    cx.simulate_keystrokes("shift-tab");
    draw(cx);
    assert!(
        cx.update(|window, _| description.is_focused(window)),
        "Shift-Tab from the next stop returns to the description"
    );
    cx.simulate_keystrokes("shift-tab");
    draw(cx);
    assert!(
        cx.update(|window, _| title.is_focused(window)),
        "Shift-Tab leaves the description for the title"
    );
    assert_eq!(text(cx), "Why this change", "Shift-Tab removes nothing");
}

/// Typed into `field`, Tab moves focus on to a drawn stop and Shift-Tab
/// comes back and then leaves it backwards, neither changing its text.
fn assert_tab_leaves(cx: &mut VisualTestContext, field: &Entity<TextareaState>, name: &str) {
    let focus = cx.read(|cx| field.read(cx).focus_handle(cx));
    let text = |cx: &mut VisualTestContext| cx.read(|cx| field.read(cx).value().to_string());
    let focused = |cx: &mut VisualTestContext| cx.update(|window, _| focus.is_focused(window));
    let drawn =
        |cx: &mut VisualTestContext| !cx.update(|window, _| window.context_stack().is_empty());
    cx.update(|window, cx| window.focus(&focus, cx));
    draw(cx);
    assert!(focused(cx) && drawn(cx), "{name} takes focus");
    cx.simulate_input("Why");
    draw(cx);
    let typed = text(cx);
    assert!(typed.contains("Why"), "{name} takes typing: {typed:?}");
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert!(!focused(cx), "Tab leaves {name}");
    assert!(drawn(cx), "Tab lands on a drawn stop after {name}");
    assert_eq!(text(cx), typed, "Tab adds nothing to {name}");
    cx.simulate_keystrokes("shift-tab");
    draw(cx);
    assert!(focused(cx), "Shift-Tab comes back to {name}");
    cx.simulate_keystrokes("shift-tab");
    draw(cx);
    assert!(!focused(cx), "Shift-Tab leaves {name} backwards");
    assert!(drawn(cx), "Shift-Tab lands on a drawn stop before {name}");
    assert_eq!(text(cx), typed, "Shift-Tab removes nothing from {name}");
}

/// Every multi-line prose field lets Tab and Shift-Tab leave it, as the
/// commit description does, and keeps its text: the tag annotation, the
/// amended description, the remote form's fetch URLs, push URLs and fetch
/// refspecs, and the rebase message. The kit's multi-line field indented
/// with them, so focus never left. The GitHub panel's growing composers
/// never indented (`github_view::conversations::tests`).
#[gpui::test]
async fn tab_and_shift_tab_leave_every_prose_field(cx: &mut TestAppContext) {
    use gitturtle_core::{InteractiveRebaseCommand, RebaseAction, WriteCommand};
    use gpui_kit::component::WindowExt;
    let (fixture, app, cx) = history_window_from(cx, history_script(2, 1)).await;
    cx.simulate_resize(size(px(1480.), px(980.)));
    draw(cx);
    // Reads that open a form answer on the operation thread; settle the
    // replies before the form is used.
    let drain = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| {
            app.operations.drain();
            app.preferences_writer.drain();
        });
        cx.executor().run_until_parked();
        draw(cx);
    };
    let close = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| window.close_all_dialogs(cx));
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(400));
        draw(cx);
    };

    let field = cx
        .update(|window, cx| app.update(cx, |app, cx| tags::open_tag_annotation(app, window, cx)));
    draw(cx);
    assert_tab_leaves(cx, &field, "the tag annotation");
    close(cx);

    let head = app.read_with(cx, |app, _| app.commits[0].oid.clone());
    cx.update(|window, cx| {
        app.update(cx, |app, cx| recovery::prepare_amend(app, head, window, cx))
    });
    drain(cx);
    let field = app
        .read_with(cx, recovery::amend_description)
        .expect("Amend last commit opens");
    assert_tab_leaves(cx, &field, "the amended description");
    close(cx);

    let lists = cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            branch_actions::open_remote_lists(app, window, cx)
        })
    });
    draw(cx);
    for (name, field) in &lists {
        assert_tab_leaves(cx, field, name);
    }
    close(cx);

    // Last, as it leaves the repository mid-rebase: a reword paused for
    // its message, which Continue rebase edits.
    // The imported fixture has no checkout, which the rebase would take
    // for working changes.
    let root = fixture.path().join("narrow");
    for args in [
        ["config", "user.name", "Fixture"],
        ["config", "user.email", "fixture@example.invalid"],
        ["config", "commit.gpgsign", "false"],
        ["reset", "--hard", "--quiet"],
    ] {
        let status = std::process::Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env(
                crate::test_support::git_fixture::FSYNC_NONE_ENV.0,
                crate::test_support::git_fixture::FSYNC_NONE_ENV.1,
            )
            .status()
            .unwrap();
        assert!(status.success());
    }
    let repo = app.read_with(cx, |app, _| app.repository.clone().unwrap());
    let plan = repo.interactive_rebase_plan("HEAD~1").unwrap();
    let mut steps = plan.steps();
    steps[0].action = RebaseAction::Reword;
    repo.execute(&WriteCommand::InteractiveRebase(Arc::new(
        InteractiveRebaseCommand::Start {
            plan,
            steps,
            acknowledge_published: false,
        },
    )))
    .unwrap();
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.prepare_interactive_rebase_continue(window, cx)
        })
    });
    drain(cx);
    let field = app
        .read_with(cx, interactive_rebase::rebase_message)
        .expect("Continue rebase opens with Git's message");
    assert_tab_leaves(cx, &field, "the rebase message");
    close(cx);
}

/// In a 461 × 490 window, the compact Latest and Older tooltips and the
/// Options tooltip, each wider than the window on one line, wrap inside
/// it above their controls, with the tooltip positioner's margin and the
/// popup's own on both sides. The shorter Columns tooltip keeps one line.
#[gpui::test]
async fn narrow_tooltips_wrap_inside_the_window(cx: &mut TestAppContext) {
    use gpui_kit::component::Theme;
    use std::time::Duration;

    /// gpui-base's tooltip `WINDOW_MARGIN`, kept from the viewport's
    /// edges, and its show delay.
    const POSITIONER_MARGIN: Pixels = px(4.);
    const SHOW_DELAY: Duration = Duration::from_millis(500);
    const WIDTH: f32 = 461.;

    let (_fixture, app, cx) = history_window_from(cx, &history_script(2, 40)).await;
    // The popup enters where it rests, without sliding or fading in.
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(WIDTH), px(490.)));
    draw(cx);
    let popover = cx.read(|cx| Background::from(Theme::global(cx).tokens.popover));
    let popups = move |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            let scale = window.scale_factor();
            let logical = |value: ScaledPixels| px(value.as_f32() / scale);
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| quad.background == popover)
                .map(|quad| {
                    let (origin, extent) = (quad.bounds.origin, quad.bounds.size);
                    Bounds::new(
                        point(logical(origin.x), logical(origin.y)),
                        size(logical(extent.width), logical(extent.height)),
                    )
                })
                .collect::<Vec<_>>()
        })
    };
    // The control and the popup that hovering it shows; then the pointer
    // leaves the window until the tooltip has gone.
    let hover = |cx: &mut VisualTestContext, selector: &'static str| {
        let control = cx.debug_bounds(selector).expect(selector);
        let before = popups(cx);
        cx.simulate_mouse_move(control.center(), None, Modifiers::default());
        cx.executor().advance_clock(SHOW_DELAY);
        draw(cx);
        let shown = popups(cx)
            .into_iter()
            .filter(|popup| !before.contains(popup))
            .collect::<Vec<_>>();
        cx.simulate_mouse_move(point(px(-1.), px(-1.)), None, Modifiers::default());
        cx.executor().advance_clock(SHOW_DELAY);
        draw(cx);
        assert_eq!(shown.len(), 1, "{selector} shows one tooltip: {shown:?}");
        (control, shown[0])
    };
    let (edge, device, line, one_line) = cx.update(|window, _| {
        let rem = window.rem_size();
        let inset = window.client_inset().unwrap_or_default();
        // The popup's line: `text_sm` at the default line height, which
        // the text element snaps to device pixels.
        let font = rems(0.875).to_pixels(rem);
        let line = window.pixel_snap(TextStyle::default().line_height.to_pixels(font.into(), rem));
        (
            POSITIONER_MARGIN + inset + rem * 0.75,
            px(1. / window.scale_factor()),
            line,
            // Within the vertical padding (`py_0p5`) and border.
            line + (rem * 0.125 + px(1.)) * 2.,
        )
    });
    let (_, columns) = hover(cx, "columns");
    assert!(
        (columns.size.height - one_line).abs() <= device,
        "Columns on one line of {one_line:?}: {columns:?}"
    );
    let check = |selector: &str, control: Bounds<Pixels>, popup: Bounds<Pixels>| {
        let at = format!("{selector}: {popup:?} over {control:?}");
        assert!(popup.bottom() <= control.top() + device, "above, {at}");
        assert!(
            (popup.left() - edge).abs() <= device
                && (px(WIDTH) - popup.right() - edge).abs() <= device,
            "inset by {edge:?} on both sides, {at}"
        );
        assert!(popup.size.height >= one_line + line - device, "wraps, {at}");
    };
    for selector in ["history-newest", "load-more"] {
        let (control, popup) = hover(cx, selector);
        check(selector, control, popup);
    }
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    let (control, popup) = hover(cx, "text-review-menu");
    check("text-review-menu", control, popup);
}

/// Escape closing History's Columns panel gives focus back to the
/// Columns button with its ring drawn, wherever focus had gone: a
/// control inside the panel, which the panel's closing takes away, or
/// the list where the pointer left it, since the button refuses focus on
/// a press. Left on a control of the closed panel, nothing held focus and
/// no key reached anything until a click.
#[gpui::test]
async fn escape_closing_columns_returns_focus_to_its_button(cx: &mut TestAppContext) {
    const PANEL: &str = "graph-spacing-row";
    let (_fixture, app, cx) = history_window_from(cx, history_script(4, 2)).await;
    cx.update(|_, cx| {
        crate::shortcuts::bind_keys(cx);
        crate::native_accessibility::bind_keys(cx);
        appearance::ThemeChoice::Midnight.apply(None, cx);
    });
    hold_quiet_reads_for_test(&app, cx);
    draw(cx);
    let button = |cx: &mut VisualTestContext| {
        cx.debug_bounds("columns")
            .expect("the Columns button is drawn")
    };
    let ringed = |cx: &mut VisualTestContext| {
        let columns = button(cx);
        !appearance::painted_button(cx, columns).1.is_empty()
    };
    let focused = |cx: &mut VisualTestContext| cx.update(|window, cx| window.focused(cx));
    let next = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| window.focus_next(cx));
        draw(cx);
    };
    // A whole press: the keyboard's click waits for the key up.
    let enter = |cx: &mut VisualTestContext| {
        let keystroke = gpui::Keystroke::parse("enter").expect("a keystroke");
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
        draw(cx);
    };

    // Every stop the page has with the panel closed, so a new one is
    // the panel's.
    let mut page = Vec::new();
    for _ in 0..256 {
        next(cx);
        let Some(now) = focused(cx) else {
            continue;
        };
        if page.contains(&now) {
            break;
        }
        page.push(now);
    }

    // Opened from the keyboard, focus moved on into the panel.
    for _ in 0..256 {
        if ringed(cx) {
            break;
        }
        next(cx);
    }
    assert!(ringed(cx), "Tab reaches the Columns button");
    enter(cx);
    assert!(cx.debug_bounds(PANEL).is_some(), "Enter opens the panel");
    let mut inside = None;
    for _ in 0..256 {
        next(cx);
        if let Some(now) = focused(cx)
            && !page.contains(&now)
        {
            inside = Some(now);
            break;
        }
    }
    let inside = inside.expect("Tab reaches a control in the panel");
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(cx.debug_bounds(PANEL).is_none(), "Escape closes the panel");
    assert_ne!(
        focused(cx),
        Some(inside),
        "focus left the panel's gone control"
    );
    assert!(ringed(cx), "from inside the panel: the button's ring");

    // A press on the button closes the panel around a control inside
    // it: that control goes, and a press leaves focus where it is.
    enter(cx);
    assert!(cx.debug_bounds(PANEL).is_some(), "Enter opens the panel");
    let mut inside = None;
    for _ in 0..256 {
        next(cx);
        if let Some(now) = focused(cx)
            && !page.contains(&now)
        {
            inside = Some(now);
            break;
        }
    }
    let inside = inside.expect("Tab reaches a control in the panel");
    let center = button(cx).center();
    cx.simulate_click(center, Modifiers::default());
    draw(cx);
    assert!(
        cx.debug_bounds(PANEL).is_none(),
        "the press closes the panel"
    );
    assert_ne!(focused(cx), Some(inside), "focus left the gone control");
    assert!(ringed(cx), "a press that closes it: the button's ring");

    // Opened from the keyboard, focus still on the button.
    enter(cx);
    assert!(cx.debug_bounds(PANEL).is_some(), "Enter opens the panel");
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(cx.debug_bounds(PANEL).is_none(), "Escape closes the panel");
    assert!(ringed(cx), "from the button: its ring stays");

    // Opened by the pointer, focus on the list.
    let list = app.read_with(cx, |app, _| app.focus.clone());
    cx.update(|window, cx| window.focus(&list, cx));
    draw(cx);
    assert!(!ringed(cx), "the list holds focus");
    let center = button(cx).center();
    cx.simulate_click(center, Modifiers::default());
    draw(cx);
    assert!(
        cx.debug_bounds(PANEL).is_some(),
        "the press opens the panel"
    );
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(cx.debug_bounds(PANEL).is_none(), "Escape closes the panel");
    assert!(ringed(cx), "from the pointer: the button's ring");

    // A text field holds focus: Escape closes the panel around it and
    // leaves it the focus, its own Escape being the field's.
    let search = app.read_with(cx, |app, cx| {
        gpui_kit::Focusable::focus_handle(app.search.read(cx), cx)
    });
    cx.simulate_click(center, Modifiers::default());
    draw(cx);
    assert!(
        cx.debug_bounds(PANEL).is_some(),
        "the press opens the panel"
    );
    cx.update(|window, cx| window.focus(&search, cx));
    draw(cx);
    draw(cx);
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(cx.debug_bounds(PANEL).is_none(), "Escape closes the panel");
    assert_eq!(focused(cx), Some(search), "the field keeps focus");
    assert!(!ringed(cx), "the button takes no focus from a field");

    // With History no longer drawn, the panel and its button are not
    // either: Escape closes the panel and goes on to Back.
    let columns = app.read_with(cx, |app, _| app.columns_focus.clone());
    cx.simulate_click(center, Modifiers::default());
    draw(cx);
    assert!(
        cx.debug_bounds(PANEL).is_some(),
        "the press opens the panel"
    );
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_commit(1, window, cx)));
    settle(&app, cx).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    assert!(
        cx.debug_bounds("columns").is_none(),
        "Compare draws no button"
    );
    let files = app.read_with(cx, |app, _| app.file_focus.clone());
    cx.update(|window, cx| window.focus(&files, cx));
    draw(cx);
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(
        app.read_with(cx, |app, _| !app.column_menu),
        "Escape closes the hidden panel"
    );
    assert!(
        app.read_with(cx, |app, _| app.mode == WorkspaceMode::History),
        "the same Escape goes on to Back"
    );
    assert_ne!(
        focused(cx),
        Some(columns),
        "no frame drew the button, so it took no focus"
    );
}

/// Hide whitespace, Context and Reset stay reachable from the keyboard
/// in the Options menu, with their buttons' disabled states; the menu
/// itself opens from the keyboard.
#[gpui::test]
async fn narrow_review_options_act_from_the_menu(cx: &mut TestAppContext) {
    use crate::text_review::Options;

    let (_fixture, app, cx) = history_window_from(cx, &history_script(2, 40)).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
    assert!(cx.debug_bounds("hide-whitespace-changes").is_none());
    let options = |cx: &mut VisualTestContext| app.read_with(cx, |app, _| app.review.options);
    let menu_open = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            window
                .context_stack()
                .iter()
                .any(|context| context.contains("PopupMenu"))
        })
    };
    let open = |cx: &mut VisualTestContext| {
        let menu = cx
            .debug_bounds("text-review-menu")
            .expect("the Options menu button");
        cx.simulate_click(menu.center(), Modifiers::default());
        draw(cx);
        assert!(menu_open(cx));
    };
    // Down selects the first enabled item, each further Down the next
    // enabled one, wrapping; Enter chooses it.
    let choose = |cx: &mut VisualTestContext, downs: usize| {
        for _ in 0..downs {
            cx.simulate_keystrokes("down");
        }
        cx.simulate_keystrokes("enter");
    };

    // With the original diff, Reset review is disabled: the third Down
    // passes over it back to Hide whitespace.
    open(cx);
    choose(cx, 3);
    settle(&app, cx).await;
    let hidden = Options {
        hide_whitespace: true,
        context: 3,
    };
    assert_eq!(options(cx), hidden);

    // The Options button follows the arrows in the tab order, just before
    // the diff, and Enter opens its menu.
    cx.update(|window, cx| {
        let editor = app.read(cx).patch_editor.clone().expect("a unified diff");
        let focus = editor.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
    });
    draw(cx);
    cx.update(|window, cx| window.focus_prev(cx));
    draw(cx);
    cx.update(|window, _| {
        assert!(
            window
                .context_stack()
                .iter()
                .any(|context| context.contains("Popover")),
            "focus on the Options trigger: {:?}",
            window.context_stack()
        )
    });
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert!(menu_open(cx), "Enter opens the Options menu");
    // Opened from the keyboard, the menu starts on its first enabled
    // item, so one Down reaches More context.
    choose(cx, 1);
    settle(&app, cx).await;
    assert_eq!(
        options(cx),
        Options {
            context: 12,
            ..hidden
        }
    );

    // Context steps to its last value, where it is disabled: the second
    // Down passes over it to Reset review.
    for context in [48, 192] {
        open(cx);
        choose(cx, 2);
        settle(&app, cx).await;
        assert_eq!(options(cx), Options { context, ..hidden });
    }
    open(cx);
    choose(cx, 2);
    settle(&app, cx).await;
    assert_eq!(options(cx), Options::default());
}

/// In Changes, before a working file is chosen, the preview's sentence
/// keeps to one line at the default text size in a 640 × 680 window,
/// where "Select a changed file in the right panel, or return to
/// history." left "history." alone on its second line; at every other
/// interface size its last line keeps at least two words. The room is
/// the empty state's own, measured in the window; the lines are the
/// bundled interface font's, laid out as the window lays them out.
#[cfg(target_os = "linux")]
#[gpui::test]
async fn the_choose_a_file_sentence_keeps_its_words_together_at_640_px(cx: &mut TestAppContext) {
    let (fixture, app, cx) = history_window(cx).await;
    std::fs::write(fixture.path().join("narrow/notes.txt"), "edited\n").unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    settle(&app, cx).await;
    cx.simulate_resize(size(px(640.), px(680.)));
    app.read_with(cx, |app, _| {
        assert!(app.mode == WorkspaceMode::Working);
        assert!(app.working_selected.is_none(), "no working file is chosen");
    });
    let lines_at = |cx: &mut VisualTestContext, interface: u8| {
        cx.update(|window, cx| appearance::apply_text_sizes(interface, 12, window, cx));
        draw(cx);
        let state = cx
            .debug_bounds("empty-state")
            .expect("the preview's empty state");
        // The sentence lies inside the state's 1.5 rem padding and is at
        // most 600 px wide.
        let padding = cx.update(|window, _| window.rem_size() * 1.5);
        let room = (state.size.width - padding * 2.).min(px(600.));
        (
            interface_lines(
                CHOOSE_A_FILE,
                appearance::ui_text(12.),
                FontWeight::NORMAL,
                room,
            ),
            room,
        )
    };
    let (lines, room) = lines_at(cx, 13);
    assert_eq!(lines.len(), 1, "{lines:?} in {room:?}");
    for interface in 11..=18 {
        let (lines, room) = lines_at(cx, interface);
        let last = lines.last().unwrap();
        assert!(
            last.split_whitespace().count() >= 2,
            "{interface} pt: {lines:?} in {room:?}"
        );
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A list focused from the keyboard keeps its accent ring, whole on all
/// four sides, while the pointer moves over the window: GPUI's
/// `focus_visible` dropped the ring at the first pointer movement, though
/// the list kept focus. A pointer press ends the ring, as a click never
/// marked a list, and the next key shows it again. History, the
/// changed-file list and Working Changes' list all behave so, and
/// History's left side shows: the navigation divider was painted over it.
#[gpui::test]
async fn a_keyboard_focused_list_keeps_its_ring_while_the_pointer_moves(cx: &mut TestAppContext) {
    let (fixture, app, cx) = history_window(cx).await;
    // A local edit, so Working Changes lists a file.
    std::fs::write(fixture.path().join("narrow/notes.txt"), "edited\n").unwrap();
    cx.simulate_resize(size(px(1480.), px(980.)));
    cx.update(|_, cx| crate::appearance::ThemeChoice::Midnight.apply(None, cx));
    draw(cx);
    assert!(cx.debug_bounds("history-sidebar").is_some());
    let (ring, edge) = cx.update(|_, cx| {
        let p = palette(cx);
        let solid = |color| Some(gpui_kit::Background::from(gpui_kit::Hsla::from(rgb(color))));
        ([solid(p.accent); 4], [solid(p.border); 4])
    });
    let focus_by_key = |cx: &mut VisualTestContext, handle: FocusHandle| {
        cx.update(|window, cx| window.focus(&handle, cx));
        cx.simulate_keystrokes("down");
        draw(cx);
    };
    let move_pointer = |cx: &mut VisualTestContext, list: &'static str| {
        let bounds = cx.debug_bounds(list).expect(list);
        for position in [bounds.center(), bounds.center() + point(px(30.), px(10.))] {
            cx.simulate_mouse_move(position, None, Modifiers::default());
            draw(cx);
        }
    };
    let (history, files) = app.read_with(cx, |app, _| (app.focus.clone(), app.file_focus.clone()));
    for (handle, list) in [(history, "history-pane"), (files.clone(), "files-pane")] {
        assert_eq!(painted_sides(cx, list), edge, "{list} at rest");
        focus_by_key(cx, handle.clone());
        assert_eq!(painted_sides(cx, list), ring, "{list} focused by a key");
        move_pointer(cx, list);
        assert!(
            cx.update(|window, _| handle.is_focused(window)),
            "{list} keeps focus"
        );
        assert_eq!(
            painted_sides(cx, list),
            ring,
            "{list} keeps its ring as the pointer moves"
        );
    }

    // A press in the list's empty space below its row keeps focus there
    // and ends the ring; a key shows it again.
    let files_list = cx.debug_bounds("files-pane").unwrap();
    let below = point(files_list.center().x, files_list.bottom() - px(6.));
    cx.simulate_mouse_down(below, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(below, MouseButton::Left, Modifiers::default());
    draw(cx);
    assert!(cx.update(|window, _| files.is_focused(window)));
    assert_eq!(painted_sides(cx, "files-pane"), edge, "pressed");
    move_pointer(cx, "files-pane");
    assert_eq!(painted_sides(cx, "files-pane"), edge, "pressed, then moved");
    cx.simulate_keystrokes("down");
    draw(cx);
    assert_eq!(
        painted_sides(cx, "files-pane"),
        ring,
        "a key after the press"
    );

    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    settle(&app, cx).await;
    focus_by_key(cx, files.clone());
    assert_eq!(painted_sides(cx, "working-pane"), ring, "Working Changes");
    move_pointer(cx, "working-pane");
    assert!(cx.update(|window, _| files.is_focused(window)));
    assert_eq!(
        painted_sides(cx, "working-pane"),
        ring,
        "Working Changes keeps its ring as the pointer moves"
    );
}

/// History's commit list draws its ring whole, on all four sides of the
/// part of the list the window shows, where the table runs sideways past
/// that part, as narrow History's Author, Date and SHA do under the
/// inspector: at 461 × 490 and 640 × 680, at 13 and 18 pt, with the
/// table at its start and scrolled to its end. The list's own edge ran
/// with the table, so its right side lay beyond the viewport, and its
/// left side too once the table scrolled.
#[gpui::test]
async fn narrow_history_draws_its_ring_whole(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &references_script(2)).await;
    cx.update(|_, cx| crate::appearance::ThemeChoice::Midnight.apply(None, cx));
    let (ring, edge) = cx.update(|_, cx| {
        let p = palette(cx);
        let solid = |color| Some(gpui_kit::Background::from(gpui_kit::Hsla::from(rgb(color))));
        ([solid(p.accent); 4], [solid(p.border); 4])
    });
    let (focus, elsewhere) = app.read_with(cx, |app, _| (app.focus.clone(), app.app_focus.clone()));
    let scroll = app.read_with(cx, |app, _| app.history_horizontal.clone());
    // The part of the list inside History's column.
    let shown = |cx: &mut VisualTestContext| {
        let list = cx.debug_bounds("history-pane").unwrap();
        let view = cx.debug_bounds("history-scope-toolbar").unwrap();
        (
            Bounds::from_corners(
                point(list.left().max(view.left()), list.top()),
                point(list.right().min(view.right()), list.bottom()),
            ),
            list,
        )
    };
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        for (width, height) in [(461., 490.), (640., 680.)] {
            cx.simulate_resize(size(px(width), px(height)));
            cx.update(|window, cx| window.focus(&elsewhere, cx));
            draw(cx);
            let at = format!("{width} × {height} at {text} pt");
            assert!(
                app.read_with(cx, |app, _| app.history_column_layout().narrow),
                "narrow {at}"
            );
            let (bounds, list) = shown(cx);
            assert!(
                list.right() > bounds.right() + px(100.),
                "the table runs past the viewport {at}: {list:?}"
            );
            assert_eq!(painted_sides_of(cx, bounds), edge, "at rest {at}");
            cx.update(|window, cx| window.focus(&focus, cx));
            cx.simulate_keystrokes("down");
            draw(cx);
            assert_eq!(painted_sides_of(cx, bounds), ring, "focused by a key {at}");

            scroll.set_offset(point(-scroll.max_offset().x, px(0.)));
            draw(cx);
            let (scrolled, list) = shown(cx);
            assert!(
                list.left() < scrolled.left() - px(100.),
                "the table scrolled to its end {at}: {list:?}"
            );
            assert_eq!(scrolled, bounds, "{at}");
            assert_eq!(
                painted_sides_of(cx, scrolled),
                ring,
                "scrolled to the table's end {at}"
            );
            scroll.set_offset(point(px(0.), px(0.)));
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// While an operation runs, the toolbar's Push, a primary Button, rests
/// on the neutral fill the disabled Fetch and Pull beside it take,
/// `subtle`, as the composer's disabled commit button does: the primary
/// drew a 15% tint of the accent, grey #2a292f in Omarchy Retro-82's navy
/// toolbar.
#[gpui::test]
async fn disabled_primary_actions_rest_on_the_neutral_fill(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &history_script(2, 40)).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    settle(&app, cx).await;
    cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.operation_busy = Some("Fetching remote…");
            cx.notify()
        })
    });
    let palettes = crate::appearance::test_palettes()
        .into_iter()
        .filter(|(name, _)| ["Midnight", "Braden", "Omarchy retro-82"].contains(&name.as_str()))
        .collect::<Vec<_>>();
    assert!(palettes.len() >= 2);
    for (name, palette) in palettes {
        cx.update(|window, cx| palette.apply(palette.is_light(), Some(window), cx));
        draw(cx);
        let neutral =
            gpui_kit::Background::from(gpui_kit::Hsla::from(gpui_kit::rgb(palette.subtle)));
        for selector in ["fetch", "pull", "push", "commit-staged"] {
            assert_eq!(
                painted_fills(cx, selector),
                vec![neutral],
                "{name} disabled {selector}"
            );
        }
    }
}

/// Disabled, the commit action rests on the neutral fill, which is the
/// composer's own `subtle` (#edf1f7 on #edf1f7 in Braden, #131a25 on
/// #131a25 in Midnight, 1.000:1), so it drew only its dim label, "Set
/// your commit identity" under a heading of the same words. In every
/// palette it keeps its shape with the toolkit's disabled edge, 1.5:1 or
/// more off the composer and its own fill, and it keeps the composer's
/// width and its 36 px height.
#[gpui::test]
async fn the_disabled_commit_stands_off_the_composer(cx: &mut TestAppContext) {
    use crate::appearance::custom::contrast;
    let (_fixture, app, cx) = history_window_from(cx, &history_script(2, 40)).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    settle(&app, cx).await;
    cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.operation_busy = Some("Fetching remote…");
            cx.notify()
        })
    });
    let solid = |fill: gpui_kit::Background| {
        let color = fill.as_solid().expect("a solid fill").to_rgb();
        let channel = |value: f32| (value * 255.).round() as u32;
        (channel(color.r) << 16) | (channel(color.g) << 8) | channel(color.b)
    };
    let mut failures = Vec::new();
    for (name, palette) in crate::appearance::test_palettes() {
        cx.update(|window, cx| palette.apply(palette.is_light(), Some(window), cx));
        draw(cx);
        let [surface] = painted_fills(cx, "commit-composer")[..] else {
            panic!("{name}: the composer paints one fill");
        };
        let surface = solid(surface);
        let [fill] = painted_fills(cx, "commit-staged")[..] else {
            panic!("{name}: the commit action paints one fill");
        };
        let fill = solid(fill);
        let edge = palette.disabled_edge();
        let edges = painted_edges(cx, "commit-staged");
        if edges != [gpui_kit::Hsla::from(gpui_kit::rgb(edge))]
            || contrast(edge, surface) < 1.5
            || contrast(edge, fill) < 1.5
        {
            failures.push(format!(
                "{name}: fill {fill:06x} on {surface:06x} with edges {edges:?}"
            ));
        }
        let (commit, composer) = (
            cx.debug_bounds("commit-staged").unwrap(),
            cx.debug_bounds("commit-composer").unwrap(),
        );
        assert_eq!(
            commit.size.height,
            crate::appearance::ui_size(36.),
            "{name}"
        );
        assert_eq!(
            composer.right() - commit.right(),
            commit.left() - composer.left(),
            "{name}: {commit:?} spans {composer:?}"
        );
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Disabled, the toolbar's Fetch, Pull and Push rest on the neutral
/// `subtle`, which stands only 1.046:1 off Midnight's toolbar (#131a25 on
/// #171e2b), so there they drew only their dim labels. In every palette,
/// full and compact, a disabled action keeps its shape with the toolkit's
/// disabled edge, 1.5:1 or more off the toolbar and its own fill; an
/// available one draws no edge, and none moves between the two, the edge
/// laid over its bounds.
#[gpui::test]
async fn disabled_git_actions_keep_their_shape_on_the_toolbar(cx: &mut TestAppContext) {
    use crate::appearance::custom::contrast;
    const ACTIONS: [&str; 3] = ["fetch", "pull", "push"];
    let (fixture, app, cx) = history_window_from(cx, &history_script(3, 3)).await;
    track_a_local_origin(fixture.path(), &app, cx).await;
    let solid = |fill: gpui_kit::Background| {
        let color = fill.as_solid().expect("a solid fill").to_rgb();
        let channel = |value: f32| (value * 255.).round() as u32;
        (channel(color.r) << 16) | (channel(color.g) << 8) | channel(color.b)
    };
    let busy = |cx: &mut VisualTestContext, busy: bool| {
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.operation_busy = busy.then_some("Fetching remote…");
                cx.notify()
            })
        });
        draw(cx);
        // A write's busy look waits a moment.
        cx.executor()
            .advance_clock(crate::workspace::BUSY_LOOK_DELAY);
        draw(cx);
    };
    // Each action's bounds in the window: the busy look moves nothing
    // above the toolbar either.
    let placed =
        |cx: &mut VisualTestContext| ACTIONS.map(|action| cx.debug_bounds(action).expect(action));
    let mut failures = Vec::new();
    for (window, compact) in [
        (size(px(1480.), px(980.)), false),
        (size(px(461.), px(400.)), true),
    ] {
        cx.simulate_resize(window);
        for (name, palette) in crate::appearance::test_palettes() {
            cx.update(|window, cx| palette.apply(palette.is_light(), Some(window), cx));
            busy(cx, false);
            assert_eq!(predicted_chrome(&app, cx).1.is_compact(), compact);
            let at = format!("{name}, compact {compact}");
            let available = placed(cx);
            for action in ACTIONS {
                let edges = painted_edges(cx, action);
                if !edges.is_empty() {
                    failures.push(format!("{at}: available {action} with edges {edges:?}"));
                }
            }
            busy(cx, true);
            let [surface] = painted_fills(cx, "git-actions")[..] else {
                panic!("{at}: the toolbar paints one fill");
            };
            let surface = solid(surface);
            let disabled = placed(cx);
            for ((action, place), now) in ACTIONS.into_iter().zip(available).zip(disabled) {
                assert_eq!(now, place, "{at}: disabled {action} moves");
                let [fill] = painted_fills(cx, action)[..] else {
                    panic!("{at}: disabled {action} paints one fill");
                };
                let fill = solid(fill);
                let edge = palette.disabled_edge();
                let edges = painted_edges(cx, action);
                if edges != [gpui_kit::Hsla::from(gpui_kit::rgb(edge))]
                    || contrast(edge, surface) < 1.5
                    || contrast(edge, fill) < 1.5
                {
                    failures.push(format!(
                        "{at}: {action} {fill:06x} on {surface:06x} with edges {edges:?}"
                    ));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// A pressed ghost Button takes the shared controls' pressed layer, the
/// palette's `selected` over the panel, as a selected one keeps it.
#[gpui::test]
async fn pressed_ghost_buttons_take_the_selected_layer(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &history_script(2, 40)).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    for theme in [
        crate::appearance::ThemeChoice::Midnight,
        crate::appearance::ThemeChoice::Daylight,
    ] {
        cx.update(|_, cx| theme.apply(None, cx));
        let pressed = cx.update(|_, cx| {
            let p = palette(cx);
            gpui_kit::Background::from(gpui_kit::Hsla::from(appearance::gpui_rgba(
                p.control_fill(p.selected),
            )))
        });
        // The previous-change arrow held down.
        cx.simulate_resize(size(px(461.), px(490.)));
        draw(cx);
        let arrow = cx
            .debug_bounds("previous-text-change")
            .expect("the arrow")
            .center();
        cx.simulate_mouse_move(arrow, None, Modifiers::default());
        cx.simulate_mouse_down(arrow, MouseButton::Left, Modifiers::default());
        draw(cx);
        assert_eq!(
            painted_fills(cx, "previous-text-change"),
            vec![pressed],
            "{theme:?} pressed arrow"
        );
        cx.simulate_mouse_up(arrow, MouseButton::Left, Modifiers::default());
        draw(cx);
    }
}

/// The narrow review row's change arrows are the kit's ghost Buttons.
/// Hovered and enabled they take the shared controls' hover fill, the
/// palette's hover step over the panel; disabled, they paint none.
#[gpui::test]
async fn narrow_review_arrows_lift_on_hover(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &history_script(2, 40)).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    cx.simulate_resize(size(px(461.), px(490.)));
    let fills = painted_fills;
    let hover_over = |cx: &mut VisualTestContext, selector: &'static str| {
        let center = cx.debug_bounds(selector).expect(selector).center();
        cx.simulate_mouse_move(center, None, Modifiers::default());
        draw(cx);
    };
    let away = |cx: &mut VisualTestContext| {
        cx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::default());
        draw(cx);
    };
    for theme in [
        crate::appearance::ThemeChoice::Midnight,
        crate::appearance::ThemeChoice::Daylight,
    ] {
        cx.update(|_, cx| theme.apply(None, cx));
        draw(cx);
        let hover = cx.update(|_, cx| {
            let p = palette(cx);
            gpui_kit::Background::from(gpui_kit::Hsla::from(appearance::gpui_rgba(
                p.control_fill(p.hover),
            )))
        });
        for selector in ["previous-text-change", "next-text-change"] {
            away(cx);
            assert_eq!(fills(cx, selector), vec![], "{theme:?} {selector} at rest");
            hover_over(cx, selector);
            assert_eq!(
                fills(cx, selector),
                vec![hover],
                "{theme:?} {selector} hovered"
            );
        }
    }
    // While an operation runs the arrows refuse at once but look
    // disabled only once it looks busy (`workspace::BusyLook`).
    cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.operation_busy = Some("Fetching remote…");
            cx.notify()
        })
    });
    let hover = cx.update(|_, cx| {
        let p = palette(cx);
        gpui_kit::Background::from(gpui_kit::Hsla::from(appearance::gpui_rgba(
            p.control_fill(p.hover),
        )))
    });
    for selector in ["previous-text-change", "next-text-change"] {
        away(cx);
        hover_over(cx, selector);
        assert_eq!(
            fills(cx, selector),
            vec![hover],
            "{selector} hovered before the operation looks busy"
        );
    }
    cx.executor()
        .advance_clock(crate::workspace::BUSY_LOOK_DELAY);
    cx.executor().run_until_parked();
    for selector in ["previous-text-change", "next-text-change"] {
        away(cx);
        hover_over(cx, selector);
        assert_eq!(fills(cx, selector), vec![], "disabled {selector} hovered");
    }
}

/// The Options menu's toggle is a check menu item in its state, and its
/// commands stay plain menu items. Reset review is announced disabled
/// while there is nothing to reset, as its button is, and available once
/// an option changes: the AccessKit node each item writes, which the kit
/// names in its debug selector.
#[gpui::test]
async fn review_options_menu_announces_its_toggle_checked(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &history_script(2, 40)).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
    let open = |cx: &mut VisualTestContext| {
        let menu = cx
            .debug_bounds("text-review-menu")
            .expect("the Options menu button");
        cx.simulate_click(menu.center(), Modifiers::default());
        draw(cx);
    };
    let items = |cx: &mut VisualTestContext, checked: bool| {
        let (shown, other) = if checked {
            ("True", "False")
        } else {
            ("False", "True")
        };
        let reset = |disabled: bool| {
            format!(
                "menu-item: Reset review · MenuItem{}",
                if disabled { " disabled" } else { "" }
            )
        };
        for item in [
            format!("menu-item: Hide whitespace · MenuItemCheckBox {shown}"),
            "menu-item: More context, 3 lines shown · MenuItem".into(),
            // Nothing to reset until an option changes.
            reset(!checked),
        ] {
            assert!(cx.debug_bounds(item.clone().leak()).is_some(), "{item}");
        }
        for item in [
            format!("menu-item: Hide whitespace · MenuItemCheckBox {other}"),
            "menu-item: More context, 3 lines shown · MenuItem disabled".into(),
            reset(checked),
        ] {
            assert!(cx.debug_bounds(item.clone().leak()).is_none(), "not {item}");
        }
        // The caption the 461 px row has no room for closes the menu as
        // text in secondary text, not as a fourth, unavailable item, and
        // says what the review shows rather than titling an empty group.
        let caption = if checked {
            "Review filter active · exact source retained"
        } else {
            "Showing the original Git diff"
        };
        // It reads as a heading by the section labels' 11 px medium, not
        // by colour alone.
        let muted = cx.update(|_, cx| gpui_kit::component::Theme::global(cx).muted_foreground);
        for entry in [
            format!("menu-item: {caption} · Label"),
            format!("menu-label: {caption} · {:?}", gpui::Rgba::from(muted)),
            crate::native_accessibility::menu_tests::menu_label_style(
                caption,
                appearance::ui_text(appearance::SECTION_LABEL_TEXT),
                FontWeight::MEDIUM,
            ),
        ] {
            assert!(cx.debug_bounds(entry.clone().leak()).is_some(), "{entry}");
        }
        let item = format!("menu-item: {caption} · MenuItem disabled");
        assert!(cx.debug_bounds(item.clone().leak()).is_none(), "not {item}");
    };
    open(cx);
    items(cx, false);
    cx.simulate_keystrokes("down enter");
    settle(&app, cx).await;
    assert!(app.read_with(cx, |app, _| app.review.options.hide_whitespace));
    open(cx);
    items(cx, true);
}

/// The context control leads with what it does and shows the context
/// each hunk has now, "More context (3 lines)", in the full row and in
/// the narrow Options menu. The button's accessible name says both in
/// words, and each step relabels it until the last disables it.
#[gpui::test]
async fn context_control_says_what_it_does_and_how_much(cx: &mut TestAppContext) {
    use crate::text_review::{Options, context_button};
    let (_fixture, app, cx) = history_window_from(cx, &history_script(2, 40)).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    cx.simulate_resize(size(px(1200.), px(680.)));
    draw(cx);
    assert!(
        cx.debug_bounds("text-review-menu").is_none(),
        "the full row"
    );
    // A small button is its `text_sm` label with `px_2` on either side.
    let button_width = |cx: &mut VisualTestContext, label: &str| {
        cx.update(|window, _| {
            let rem = window.rem_size();
            line_widths(&[(label, rem * 0.875)], window) + rem
        })
    };
    for (context, label, name) in [
        (3, "More context (3 lines)", "More context, 3 lines shown"),
        (
            12,
            "More context (12 lines)",
            "More context, 12 lines shown",
        ),
        (
            48,
            "More context (48 lines)",
            "More context, 48 lines shown",
        ),
        (
            192,
            "More context (192 lines)",
            "More context, 192 lines shown",
        ),
    ] {
        assert_eq!(
            app.read_with(cx, |app, _| app.review.options.context),
            context
        );
        let button = cx.debug_bounds("expand-text-context").expect("the button");
        let width = button_width(cx, label);
        assert!(
            (button.size.width - width).abs() < px(1.),
            "{label:?} takes {width:?}, the button {button:?}"
        );
        let options = Options {
            context,
            ..Options::default()
        };
        let nodes = crate::worktrees::ring_room_tests::row_nodes(
            cx,
            vec![context_button(options, false, false)],
        );
        let [node] = nodes.as_slice() else {
            panic!("one node, not {nodes:?}");
        };
        assert_eq!(node.role(), gpui::accesskit::Role::Button);
        assert_eq!(node.label(), Some(name));
        assert_eq!(node.is_disabled(), context == 192, "{name}");
        cx.simulate_click(button.center(), Modifiers::default());
        settle(&app, cx).await;
    }
    assert_eq!(app.read_with(cx, |app, _| app.review.options.context), 192);

    // The narrow row's Options menu names the item as the button does,
    // in words, while it shows the button's label.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.set_text_review(Options::default(), window, cx)
        })
    });
    settle(&app, cx).await;
    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
    let menu = cx
        .debug_bounds("text-review-menu")
        .expect("the Options menu");
    cx.simulate_click(menu.center(), Modifiers::default());
    draw(cx);
    assert!(
        cx.debug_bounds("menu-item: More context, 3 lines shown · MenuItem")
            .is_some(),
        "the item takes the button's accessible name"
    );
    assert!(
        cx.debug_bounds("menu-item: More context (3 lines) · MenuItem")
            .is_none(),
        "not its visible label"
    );
}

/// "Showing the original Git diff" and the other captions start where
/// the buttons' labels do when they wrap to a line of their own.
#[gpui::test]
async fn review_caption_aligns_with_the_button_labels(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &history_script(2, 40)).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    // The longer caption no longer fits beside the full row.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.set_text_review(
                crate::text_review::Options {
                    hide_whitespace: true,
                    context: 3,
                },
                window,
                cx,
            )
        })
    });
    settle(&app, cx).await;
    let inset = cx.update(|window, _| window.rem_size() * 0.5);
    cx.simulate_resize(size(px(1160.), px(680.)));
    draw(cx);
    // The full row, its caption on a line of its own: the column holds
    // the row as it first appears, with "Showing the original Git diff",
    // but not with the longer caption.
    let column = cx.debug_bounds("preview-content").unwrap().size.width;
    let needed = crate::text_review::OPTIONS_ROW
        .with(|cache| cache.borrow().as_ref().map(|(_, labels)| *labels))
        .expect("the row's laid-out labels")
        + cx.update(|window, _| window.rem_size() * 7.75);
    assert!(column >= needed, "column {column:?}, row {needed:?}");
    assert!(cx.debug_bounds("hide-whitespace-changes").is_some());
    assert!(cx.debug_bounds("text-review-menu").is_none());
    let first = cx.debug_bounds("previous-text-change").unwrap();
    let caption = cx.debug_bounds("text-review-caption").unwrap();
    assert!(
        caption.top() >= first.bottom(),
        "the caption wraps: {caption:?}"
    );
    assert_eq!(
        caption.left(),
        first.left() + inset,
        "caption {caption:?}, first button {first:?}"
    );
}
