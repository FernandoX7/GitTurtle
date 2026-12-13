use super::super::*;
use crate::views::tests::draw;
use crate::views::tests::history_script;
use crate::workspace::refusals::Refusal;

pub(super) async fn open_history_window_populated<'a>(
    cx: &'a mut TestAppContext,
    staged: &[(&str, &[u8])],
    unstaged: &[(&str, &[u8])],
    window_size: Size<Pixels>,
) -> (
    tempfile::TempDir,
    Entity<GitTurtle>,
    &'a mut VisualTestContext,
) {
    use gpui_kit::component::Root;
    cx.executor().allow_parking();
    crate::views::tests::init_app(cx);
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().join("narrow");
    crate::test_support::git_fixture::import_fast_import_repo(
        &root,
        history_script(40, 3).as_bytes(),
    )
    .unwrap();
    crate::test_support::git_fixture::populate_working_tree(&root, staged, unstaged).unwrap();
    let captured: Rc<RefCell<Option<Entity<GitTurtle>>>> = Default::default();
    let observed = captured.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let app = cx.new(|cx| {
            GitTurtle::new(
                Some(root),
                Preferences::default(),
                repository_tabs::Session::default(),
                activity::State::default(),
                recovery_drafts::State::default(),
                window,
                cx,
            )
        });
        *captured.borrow_mut() = Some(app.clone());
        Root::new(app, window, cx)
    });
    let app = observed.borrow_mut().take().unwrap();
    cx.simulate_resize(window_size);
    crate::views::tests::settle(&app, cx).await;
    app.read_with(cx, |app, _| app.file_paths.drain());
    crate::views::tests::land_recent_saves_for_test(&app, cx);
    assert_eq!(
        app.read_with(cx, |app, _| app
            .profile
            .as_ref()
            .map(|profile| (profile.name.clone(), profile.email.clone()))),
        Some(("Fixture".to_owned(), "fixture@example.invalid".to_owned())),
        "the app reads the fixture's own identity, never the caller's"
    );
    (fixture, app, cx)
}

/// A 1480 × 980 window in Working Changes on a fixture with alpha.txt and
/// beta.txt staged and notes.txt edited, so its rows are Staged 2, alpha,
/// beta, Unstaged 1 and notes, under reduced motion where `reduce`.
pub(super) async fn working(
    cx: &mut TestAppContext,
    reduce: bool,
) -> (tempfile::TempDir, Entity<GitTurtle>, &mut VisualTestContext) {
    let (fixture, app, cx) = open_history_window_populated(
        cx,
        &[("alpha.txt", b"alpha\n"), ("beta.txt", b"beta\n")],
        &[("notes.txt", b"edited\n")],
        size(px(1480.), px(980.)),
    )
    .await;
    cx.update(|_, cx| cx.set_reduce_motion(reduce));
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    rows_arrived(&app, cx).await;
    draw(cx);
    assert_eq!(app.read_with(cx, |app, _| app.working_rows.len()), 5);
    // The list shows every row, so each one's place can be compared.
    let pane = cx.debug_bounds("working-pane").unwrap();
    assert!(row(cx, 4).bottom() <= pane.bottom(), "{pane:?}");
    (fixture, app, cx)
}

/// Waits for the status read and the rows it produces, without moving
/// the clock.
pub(super) async fn rows_arrived(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) {
    for _ in 0..8 {
        cx.executor().run_until_parked();
        let tasks = app.update(cx, |app, _| {
            [app.task.take(), app.status_task.take()]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
        });
        for task in tasks {
            task.await;
        }
        // The rows are built on the path filter's own thread, which
        // `run_until_parked` cannot wait for.
        app.update(cx, |app, _| app.file_paths.executor().drain());
        cx.executor().run_until_parked();
        if !app.read_with(cx, |app, _| {
            app.working_paths.pending || app.status_task.is_some()
        }) {
            break;
        }
    }
}

/// Clicks the Stage or Unstage control of the row at `position` and
/// waits for the write and the rows it produces.
pub(super) async fn toggle(app: &Entity<GitTurtle>, cx: &mut VisualTestContext, position: usize) {
    let selector: &'static str = format!("working-stage-{position}").leak();
    let control = cx.debug_bounds(selector).expect(selector);
    cx.simulate_click(control.center(), Modifiers::default());
    let write = app
        .update(cx, |app, _| app.operation_task.take())
        .expect("the write");
    write.await;
    rows_arrived(app, cx).await;
}

pub(super) fn row(cx: &mut VisualTestContext, position: usize) -> Bounds<Pixels> {
    let selector: &'static str = format!("working-row-{position}").leak();
    cx.debug_bounds(selector).expect(selector)
}

pub(super) fn flying(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) -> Option<usize> {
    app.read_with(cx, |app, _| match &app.working_travel {
        RowTravel::Flying { position, .. } => Some(*position),
        _ => None,
    })
}

/// Advances the executor's clock by `ms` and draws the frames it asks for.
pub(super) fn advance(cx: &mut VisualTestContext, ms: u64) {
    cx.executor().advance_clock(Duration::from_millis(ms));
    cx.executor().run_until_parked();
    draw(cx);
}

/// `actual` is the slot `expected`, to within layout's rounding.
pub(super) fn assert_slot(at: &str, actual: Bounds<Pixels>, expected: Bounds<Pixels>) {
    for (part, actual, expected) in [
        ("top", actual.top(), expected.top()),
        ("left", actual.left(), expected.left()),
        ("width", actual.size.width, expected.size.width),
        ("height", actual.size.height, expected.size.height),
    ] {
        assert!(
            (actual - expected).abs() < px(0.01),
            "{at}: {part} {actual:?}, expected {expected:?}"
        );
    }
}

/// A left press and release at `position`, counted by the platform as
/// click number `count` of a run; `simulate_click` always counts one.
pub(super) fn counted_click(cx: &mut VisualTestContext, position: Point<Pixels>, count: usize) {
    cx.update(|window, cx| {
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                position,
                modifiers: Modifiers::default(),
                button: gpui::MouseButton::Left,
                click_count: count,
                first_mouse: false,
            }),
            cx,
        );
        window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                position,
                modifiers: Modifiers::default(),
                button: gpui::MouseButton::Left,
                click_count: count,
            }),
            cx,
        );
    });
}

/// Whether the file `name` has staged and unstaged changes.
pub(super) fn staged_and_unstaged(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    name: &str,
) -> Option<(bool, bool)> {
    app.read_with(cx, |app, _| {
        app.work_status.as_ref().and_then(|status| {
            status
                .entries
                .iter()
                .find(|entry| entry.path == Path::new(name))
                .map(|entry| {
                    (
                        entry.staged.is_some(),
                        entry.unstaged.is_some() || entry.untracked,
                    )
                })
        })
    })
}

/// Finishes the write a press may have started, the rows it produces and
/// the flight it may have started.
pub(super) async fn press_lands(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) {
    if let Some(write) = app.update(cx, |app, _| app.operation_task.take()) {
        write.await;
    }
    rows_arrived(app, cx).await;
    advance(cx, ROW_TRAVEL.as_millis() as u64);
}

/// One press of the Stage or Unstage of the row at `position`, whose
/// write lands and puts a heading's `action` under the pointer, which
/// has not moved since. Returns that pointer.
pub(super) async fn heading_action_under_a_still_pointer(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    position: usize,
    action: &'static str,
) -> Point<Pixels> {
    let selector: &'static str = format!("working-stage-{position}").leak();
    let pointer = cx.debug_bounds(selector).expect(selector).center();
    counted_click(cx, pointer, 1);
    let after_click = app.read_with(cx, |app, _| {
        (
            app.still_pointer
                .as_ref()
                .map(|s| (s.at, s.position, s.area, s.moved)),
            app.operation_busy,
            app.operation_task.is_some(),
        )
    });
    press_lands(app, cx).await;
    assert!(
        app.read_with(cx, |app, _| app.still_over_moved_rows()),
        "the rows moved under the still pointer (position={position}, action={action}, pointer={pointer:?}, mouse={:?}, after_click={after_click:?}, still={:?}, busy={:?}, op_err={:?}, read_err={:?}, pending={}, quiet={}, rows={})",
        cx.update(|window, _| window.mouse_position()),
        app.read_with(cx, |app, _| app
            .still_pointer
            .as_ref()
            .map(|s| (s.at, s.position, s.area, s.moved))),
        app.read_with(cx, |app, _| app.operation_busy),
        app.read_with(cx, |app, _| app
            .operation_error
            .as_ref()
            .map(|e| e.banner())),
        app.read_with(cx, |app, _| app.working_read_failure.clone()),
        app.read_with(cx, |app, _| app.working_paths.pending),
        app.read_with(cx, |app, _| app.automatic.quiet_read_running()),
        app.read_with(cx, |app, _| app.working_rows.len()),
    );
    let arrived = cx.debug_bounds(action).expect(action);
    assert!(
        arrived.contains(&pointer),
        "{action} {arrived:?} arrives under the pointer {pointer:?}"
    );
    pointer
}

/// What a write's rows put under the pointer that pressed for it
/// ([`arrived_under_a_still_pointer`]).
#[derive(Clone, Copy, Debug)]
pub(super) enum Arrived {
    /// Stage all, where delta's row stood as its Stage was pressed.
    StageAll,
    /// Delta's Stage, where epsilon's row stood as its Stage was pressed.
    ARowsStage,
    /// A row's Unstage, where Stage all stood as it was pressed.
    ARowsUnstage,
    /// Unstage all, where the top row of a scrolled list stood as its
    /// Stage was pressed
    /// ([`a_double_clicks_second_press_on_unstage_all_writes_nothing`]).
    UnstageAll,
}

/// A 1480 × 1400 window at display scale `scale` in which one press
/// started a write whose rows put `arrived` under the pointer, which has
/// not moved since. Returns where the pointer rests and the selector of
/// the control that arrived there.
pub(super) async fn arrived_under_a_still_pointer(
    cx: &mut TestAppContext,
    arrived: Arrived,
    scale: f32,
) -> (
    tempfile::TempDir,
    Entity<GitTurtle>,
    &mut VisualTestContext,
    Point<Pixels>,
    &'static str,
) {
    let (fixture, app, cx) = match arrived {
        Arrived::UnstageAll => long_list(cx, 2, 60).await,
        _ => six_files(cx).await,
    };
    // These still-pointer suites test explicit clicks, not native filesystem
    // watcher events; stop the watcher and drain pending setup work so
    // delayed FSEvents notifications cannot race with setup clicks.
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    app.update(cx, |app, _| app.automatic.reset());
    let _ = app
        .read_with(cx, |app, _| app.operations.submit_read(|| Ok(())))
        .await;
    let (_, palette) = crate::appearance::test_palettes().remove(0);
    cx.update(|window, cx| palette.apply(palette.is_light(), Some(window), cx));
    // Tall enough that six files' rows are all in view. A resize takes
    // the test display's scale, so the scale is set after it.
    cx.simulate_resize(size(px(1480.), px(1400.)));
    cx.update(|window, _| window.set_scale_factor(scale));
    draw(cx);
    assert_eq!(cx.update(|window, _| window.scale_factor()), scale);
    let pointer = match arrived {
        // [Staged 2, alpha, beta, Unstaged 4, delta, epsilon, gamma, zeta]
        Arrived::StageAll => heading_action_under_a_still_pointer(&app, cx, 4, "stage-all").await,
        Arrived::ARowsStage => {
            let pointer = cx
                .debug_bounds("working-stage-5")
                .expect("epsilon's Stage")
                .center();
            counted_click(cx, pointer, 1);
            press_lands(&app, cx).await;
            pointer
        }
        Arrived::ARowsUnstage => {
            // Near the right end of the labelled Stage all, where the
            // row's narrower Unstage arrives, with room around it.
            let stage_all = cx.debug_bounds("stage-all").expect("Stage all");
            let pointer = point(stage_all.right() - px(10.), stage_all.center().y);
            unstage_under_a_still_pointer(&app, cx, pointer).await;
            pointer
        }
        // [Staged 2, f00, f01, Unstaged 60, f02…f61]
        Arrived::UnstageAll => {
            scroll_list(&app, cx, 4);
            let cursor_row = row(cx, 4).center();
            cx.simulate_click(cursor_row, Modifiers::default());
            rows_arrived(&app, cx).await;
            draw(cx);
            heading_action_under_a_still_pointer(&app, cx, 4, "unstage-all").await
        }
    };
    draw(cx);
    assert!(
        app.read_with(cx, |app, _| app.still_over_moved_rows()),
        "{arrived:?}: the rows moved under the still pointer"
    );
    let (selector, _) = control_under(cx, pointer);
    (fixture, app, cx, pointer, selector)
}

/// The write control of the Working list drawn under `pointer`, a
/// heading's Stage all or Unstage all or a row's Stage or Unstage: its
/// selector and its bounds.
pub(super) fn control_under(
    cx: &mut VisualTestContext,
    pointer: Point<Pixels>,
) -> (&'static str, Bounds<Pixels>) {
    ["stage-all".to_owned(), "unstage-all".to_owned()]
        .into_iter()
        .chain((0..64).map(|position| format!("working-stage-{position}")))
        .find_map(|selector| {
            let selector: &'static str = selector.leak();
            cx.debug_bounds(selector)
                .filter(|control| control.contains(&pointer))
                .map(|control| (selector, control))
        })
        .unwrap_or_else(|| panic!("no write control is drawn under {pointer:?}"))
}

/// One press of Stage all at `pointer`: every file joins Staged and a
/// file's row, with its Unstage, takes the heading's place under the
/// pointer, which has not moved since. Delta's row where the list shows
/// every row; in a shorter list the row that showing the confirming
/// heading brings there. Returns that file.
pub(super) async fn unstage_under_a_still_pointer(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    pointer: Point<Pixels>,
) -> String {
    // [Staged 2, alpha, beta, Unstaged 4, delta, epsilon, gamma, zeta]
    counted_click(cx, pointer, 1);
    press_lands(app, cx).await;
    // [Staged 6, alpha, beta, delta, epsilon, gamma, zeta, Unstaged 0]
    let position = (1..7)
        .find(|position| {
            let selector: &'static str = format!("working-stage-{position}").leak();
            cx.debug_bounds(selector)
                .is_some_and(|unstage| unstage.contains(&pointer))
        })
        .unwrap_or_else(|| panic!("no file's Unstage arrives under {pointer:?}"));
    let file = app.read_with(cx, |app, _| {
        let status = app.work_status.as_ref().expect("a status");
        match app.working_rows[position] {
            workspace::WorkingRow::File(index, ChangeArea::Staged) => {
                status.entries[index].path.display().to_string()
            }
            _ => panic!("row {position} is no Staged file"),
        }
    });
    assert_eq!(
        staged_and_unstaged(app, cx, &file),
        Some((true, false)),
        "the first press staged {file}"
    );
    file
}

/// A 1480 × 1400 window in Changes on `staged` staged files and
/// `unstaged` new ones after them, f00.txt and on, in rows Staged, its
/// files, Unstaged, its files; more than the list shows.
pub(super) async fn long_list(
    cx: &mut TestAppContext,
    staged: usize,
    unstaged: usize,
) -> (tempfile::TempDir, Entity<GitTurtle>, &mut VisualTestContext) {
    let files: Vec<(String, Vec<u8>)> = (0..staged + unstaged)
        .map(|file| {
            let name = format!("f{file:02}.txt");
            let bytes = format!("{name}\n").into_bytes();
            (name, bytes)
        })
        .collect();
    let staged_entries: Vec<(&str, &[u8])> = files[..staged]
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
        .collect();
    let unstaged_entries: Vec<(&str, &[u8])> = files[staged..]
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
        .collect();
    let (fixture, app, cx) = open_history_window_populated(
        cx,
        &staged_entries,
        &unstaged_entries,
        size(px(1480.), px(1400.)),
    )
    .await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    rows_arrived(&app, cx).await;
    draw(cx);
    assert_eq!(
        app.read_with(cx, |app, _| app.working_rows.len()),
        staged + unstaged + 2
    );
    (fixture, app, cx)
}

/// Scrolls the Working list so that its top row is `top`, as the person
/// scrolling it does, leaving the cursor where it is.
pub(super) fn scroll_list(app: &Entity<GitTurtle>, cx: &mut VisualTestContext, top: usize) {
    app.update(cx, |app, _| {
        app.working_scroll
            .scroll_to_item_strict(top, ScrollStrategy::Top)
    });
    draw(cx);
    draw(cx);
}

/// Where one frame laid the list and the composer out, inside their
/// borders, and whether it drew the probe line above them
/// (`workspace::WorkingProbe`), under `at`.
pub(super) struct Frame {
    pub(super) at: String,
    pub(super) line: bool,
    pub(super) list: Bounds<Pixels>,
    pub(super) composer: Bounds<Pixels>,
    /// The focus ring the list drew, on its edge or around a row's
    /// control, if any.
    pub(super) ring: Option<&'static str>,
}

/// The frames the window drew since the last call, as the probe recorded
/// them, under `at`.
pub(super) fn recorded(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    at: &str,
) -> Vec<Frame> {
    let drawn = cx.read(|cx| std::mem::take(&mut *app.read(cx).working_probe.frames.borrow_mut()));
    drawn
        .into_iter()
        .enumerate()
        .map(|(again, frame)| {
            let at = match again {
                0 => at.to_owned(),
                again => format!("{at}, drawn again ({again})"),
            };
            Frame {
                line: frame.line,
                list: frame.list.unwrap_or_else(|| panic!("{at}: the list")),
                composer: frame
                    .composer
                    .unwrap_or_else(|| panic!("{at}: the composer")),
                ring: frame.ring,
                at,
            }
        })
        .collect()
}

/// A 1480 × 980 window in Changes with six edited files, alpha and beta
/// staged, as the native reviews' fixture has them: [Staged 2, alpha,
/// beta, Unstaged 4, delta, epsilon, gamma, zeta].
pub(super) async fn six_files(
    cx: &mut TestAppContext,
) -> (tempfile::TempDir, Entity<GitTurtle>, &mut VisualTestContext) {
    let (fixture, app, cx) = open_history_window_populated(
        cx,
        &[("alpha.txt", b"alpha\n"), ("beta.txt", b"beta\n")],
        &[
            ("gamma.txt", b"gamma\n"),
            ("delta.txt", b"delta\n"),
            ("epsilon.txt", b"epsilon\n"),
            ("zeta.txt", b"zeta\n"),
        ],
        size(px(1480.), px(980.)),
    )
    .await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    rows_arrived(&app, cx).await;
    draw(cx);
    assert_eq!(app.read_with(cx, |app, _| app.working_rows.len()), 8);
    (fixture, app, cx)
}

/// The row of `name` in `area`, in the list as drawn.
pub(super) fn position_of(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    name: &str,
    area: ChangeArea,
) -> usize {
    app.read_with(cx, |app, _| {
        let status = app.work_status.as_ref().expect("a status");
        app.actionable_working_rows()
            .iter()
            .position(|row| {
                matches!(row, workspace::WorkingRow::File(index, at)
                    if *at == area && status.entries[*index].path.as_os_str() == std::ffi::OsStr::new(name))
            })
            .unwrap_or_else(|| panic!("{name} in {area:?}"))
    })
}

/// Whether the last frame drew the busy look: the progress label,
/// Cancel, "Refreshing…", the tab's "· working", Stage all or Unstage
/// all, which stay available through the writes below, in the disabled
/// colour, the branch picker or the Git profile picker dimmed, or the
/// commit action reading "Working…".
pub(super) fn looks_busy(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) -> Vec<&'static str> {
    let disabled = cx.update(|_, cx| gpui_kit::component::Theme::global(cx).disabled_foreground());
    let mut drawn = Vec::new();
    if cx.debug_bounds("operation-progress").is_some() {
        drawn.push("the progress label");
    }
    if cx.debug_bounds("cancel-git-operation").is_some() {
        drawn.push("Cancel");
    }
    if cx.debug_bounds("working-refreshing").is_some() {
        drawn.push("Refreshing…");
    }
    if app.read_with(cx, |app, _| {
        app.repository_tabs
            .tabs
            .iter()
            .any(|tab| app.tab_label(tab).0.ends_with(" · working"))
    }) {
        drawn.push("the tab's · working");
    }
    for (control, text) in [
        ("Stage all", "stage-all/rest/text"),
        ("Unstage all", "unstage-all/rest/text"),
    ] {
        if crate::appearance::drawn_color(text) == Some(disabled) {
            drawn.push(control);
        }
    }
    for (control, key) in [
        ("the branch picker", "current-branch"),
        ("the profile picker", "profile-button"),
    ] {
        let refusal =
            crate::workspace::refusals::get(key).unwrap_or_else(|| panic!("{control} is drawn"));
        if refusal.dimmed {
            drawn.push(control);
        }
    }
    if app.read_with(cx, |app, cx| app.commit_action_label(cx)) == "Working…" {
        drawn.push("Commit's Working…");
    }
    drawn
}

/// What each of `keys` was last built with (`workspace::refusing`).
pub(super) fn refusals_of(keys: &[&'static str]) -> Vec<(&'static str, Option<Refusal>)> {
    keys.iter()
        .map(|key| (*key, crate::workspace::refusals::get(key)))
        .collect()
}

/// Draws a frame, as the window would after a notify.
pub(super) fn next_frame(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
}

/// Starts a Stage all and holds it, as a slow write.
pub(super) fn held_write(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
) -> crate::operations::Held {
    held(app, cx, gitturtle_core::WriteCommand::StageAll)
}

/// Starts `command` and holds it, as a slow write.
pub(super) fn held(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    command: gitturtle_core::WriteCommand,
) -> crate::operations::Held {
    let held = app.update(cx, |app, _| app.operations.hold());
    cx.update(|window, cx| app.update(cx, |app, cx| app.write(command, "Working…", window, cx)));
    next_frame(cx);
    held
}

/// Lets the held write finish and its reads settle.
pub(super) async fn release(
    app: &Entity<GitTurtle>,
    held: crate::operations::Held,
    cx: &mut VisualTestContext,
) {
    drop(held);
    let write = app
        .update(cx, |app, _| app.operation_task.take())
        .expect("the write");
    write.await;
    crate::views::tests::settle(app, cx).await;
}

/// Clicks the control `selector` draws, and draws the frame after it.
pub(super) fn press(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx.debug_bounds(selector).expect(selector);
    cx.simulate_click(bounds.center(), Modifiers::default());
    next_frame(cx);
}

/// Opens the right-click menu of the row `selector` draws, near its
/// leading edge, and draws it.
pub(super) fn right_click(cx: &mut VisualTestContext, selector: &'static str) {
    let row = cx.debug_bounds(selector).expect(selector);
    let pointer = point(row.left() + px(16.), row.center().y);
    cx.simulate_mouse_move(pointer, None, Modifiers::default());
    cx.simulate_mouse_down(pointer, gpui::MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(pointer, gpui::MouseButton::Right, Modifiers::default());
    cx.executor().run_until_parked();
    next_frame(cx);
    next_frame(cx);
}

/// Whether the open menu offers `item` by its command alone, with
/// nothing to say why where it is disabled: drawn available, drawn
/// disabled, or not drawn so.
pub(super) fn offered_plainly(cx: &mut VisualTestContext, item: &str) -> Option<bool> {
    let drawn = |cx: &mut VisualTestContext, role: &str| {
        cx.debug_bounds(format!("menu-item: {item} · {role}").leak())
            .is_some()
    };
    if drawn(cx, "MenuItem") {
        Some(true)
    } else if drawn(cx, "MenuItem disabled") {
        Some(false)
    } else {
        None
    }
}

/// Whether the open menu offers `item`: drawn available, drawn
/// disabled, by its command alone or stating the write it waits for
/// (`native_accessibility::waiting_item`), or not drawn.
pub(super) fn offered(cx: &mut VisualTestContext, item: &str) -> Option<bool> {
    let drawn = |cx: &mut VisualTestContext, name: &str, role: &str| {
        cx.debug_bounds(format!("menu-item: {name} · {role}").leak())
            .is_some()
    };
    let waiting = crate::native_accessibility::waiting_names::of(item);
    if drawn(cx, item, "MenuItem") {
        Some(true)
    } else if drawn(cx, item, "MenuItem disabled")
        || waiting.is_some_and(|name| drawn(cx, &name, "MenuItem disabled"))
    {
        Some(false)
    } else {
        None
    }
}

/// Refreshes the working state, as the local watcher would after a
/// change outside the app, and draws the frame after it.
pub(super) async fn refreshed(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    crate::views::tests::settle(app, cx).await;
    next_frame(cx);
}

/// The rows `keyboard_row_menus_follow_writes_and_pauses` opens a menu
/// on from the keyboard.
#[derive(Clone, Copy, Debug)]
pub(super) enum KeyedRow {
    /// HEAD's row in History, whose menu adds Amend and Undo.
    Commit,
    /// A navigator branch, by its row.
    Branch(usize),
    /// A navigator worktree, by its row, whose menu holds three items.
    Worktree(usize),
    /// extra.txt's untracked row in Changes.
    Working,
}

impl KeyedRow {
    /// The items its menu holds that a write refuses.
    pub(super) fn items(self) -> &'static [&'static str] {
        match self {
            Self::Commit => &COMMIT_ITEMS,
            Self::Branch(_) => &["Branch actions…"],
            Self::Worktree(_) => &WORKTREE_ITEMS,
            Self::Working => &["Ignore…", "Delete untracked file…"],
        }
    }
}

/// A worktree's menu: every item a write refuses.
pub(super) const WORKTREE_ITEMS: [&str; 3] = [
    "Worktree actions…",
    "Remove worktree…",
    "Force remove worktree…",
];

/// HEAD's menu: every item a write or a paused integration refuses.
pub(super) const COMMIT_ITEMS: [&str; 4] = [
    "Revert this commit…",
    "Cherry-pick this commit…",
    "Amend last commit…",
    "Undo last local commit…",
];

/// Selects `row`, focuses its list or tree, and opens its menu with
/// `key`.
pub(super) async fn open_keyed_menu(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    row: KeyedRow,
    key: &str,
) {
    match row {
        KeyedRow::Commit | KeyedRow::Branch(_) | KeyedRow::Worktree(_) => {
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.show_history(window, cx);
                    let head = app
                        .work_status
                        .as_ref()
                        .and_then(|status| status.head.clone());
                    let head = app
                        .commits
                        .iter()
                        .position(|commit| Some(&commit.oid) == head.as_ref())
                        .expect("HEAD in History");
                    app.select_commit(head, window, cx);
                    app.pane = Pane::History;
                })
            });
            crate::views::tests::settle(app, cx).await;
            cx.update(|window, cx| {
                app.update(cx, |app, cx| match row {
                    KeyedRow::Branch(row) | KeyedRow::Worktree(row) => {
                        app.nav_cursor = Some(row);
                        window.focus(&app.nav_focus, cx);
                    }
                    _ => window.focus(&app.focus, cx),
                })
            });
        }
        KeyedRow::Working => {
            cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
            rows_arrived(app, cx).await;
            draw(cx);
            let position = position_of(app, cx, "extra.txt", ChangeArea::Unstaged);
            let bounds = cx
                .debug_bounds(format!("working-row-{position}").leak())
                .expect("extra.txt's row");
            cx.simulate_click(bounds.center(), Modifiers::default());
            let list = app.read_with(cx, |app, _| app.file_focus.clone());
            cx.update(|window, cx| list.focus(window, cx));
        }
    }
    next_frame(cx);
    cx.simulate_keystrokes(key);
    next_frame(cx);
    let opened = app.read_with(cx, |app, _| match row {
        KeyedRow::Commit => app.commit_menu.is_some(),
        KeyedRow::Branch(_) | KeyedRow::Worktree(_) => app.nav_menu.is_some(),
        KeyedRow::Working => app.file_menu.is_some(),
    });
    assert!(opened, "{key} opened {row:?}'s menu");
}

/// Whether the open keyboard's menu holds focus.
pub(super) fn focus_in_keyed_menu(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| {
        let app = app.read(cx);
        [&app.commit_menu, &app.nav_menu, &app.file_menu]
            .into_iter()
            .flatten()
            .any(|menu| menu.has_focus(window, cx))
    })
}

/// Asserts that the open menu draws each of `items` available, or
/// disabled, with focus in the menu.
pub(super) fn keyed_items(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    items: &[&str],
    available: bool,
    when: &str,
) {
    for item in items {
        assert_eq!(
            offered(cx, item),
            Some(available),
            "{when}: {item} {}",
            if available { "available" } else { "disabled" }
        );
    }
    assert!(
        focus_in_keyed_menu(app, cx),
        "{when}: focus stays in the menu"
    );
}

/// Escape closes the open keyboard's menu.
pub(super) fn close_keyed_menu(app: &Entity<GitTurtle>, cx: &mut VisualTestContext, when: &str) {
    cx.simulate_keystrokes("escape");
    cx.executor().run_until_parked();
    next_frame(cx);
    assert!(
        app.read_with(cx, |app, _| app.commit_menu.is_none()
            && app.nav_menu.is_none()
            && app.file_menu.is_none()),
        "{when}: Escape closed the menu"
    );
}

/// Lets every quiet read the window has asked for land: each runs on
/// the window's reader, a thread `run_until_parked` cannot wait for.
pub(super) fn quiet_reads_land(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) {
    for _ in 0..8 {
        if !app.read_with(cx, |app, _| app.automatic.quiet_read_requested()) {
            return;
        }
        app.read_with(cx, |app, _| app.worker.wait_idle());
        cx.executor().run_until_parked();
    }
    panic!("a quiet read asked for never ran");
}

/// How a working row's menu opens: a right-click on the row, or
/// Shift-F10 on the list's cursor row.
#[derive(Clone, Copy, Debug)]
pub(super) enum Opening {
    RightClick,
    Keyboard,
}

/// The working row menus' Ignore…, which an untracked file's row offers.
pub(super) const IGNORE_ITEM: &str = "menu-item: Ignore… · MenuItem";

/// Reads the working state again as the local watcher does after a
/// change outside the app, quietly, and draws the frame after its rows
/// land. A Refresh reads it aloud, selecting the working file again,
/// which moves focus to the list. The read runs on the window's reader,
/// a thread `run_until_parked` cannot wait for.
pub(super) fn quietly_refreshed(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) {
    quietly_read(
        app,
        cx,
        crate::local_refresh::LocalChange {
            worktree: true,
            ..Default::default()
        },
    );
}

/// Runs the quiet read `change` asks for and draws the frame after its
/// rows land.
pub(super) fn quietly_read(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    change: crate::local_refresh::LocalChange,
) {
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.queue_automatic_refresh(change, window, cx)
        })
    });
    for _ in 0..8 {
        if !app.read_with(cx, |app, _| app.automatic.quiet_read_requested()) {
            break;
        }
        app.read_with(cx, |app, _| app.worker.wait_idle());
        cx.executor().run_until_parked();
    }
    assert!(
        !app.read_with(cx, |app, _| app.automatic.quiet_read_requested()),
        "the quiet read ran"
    );
    crate::path_filter::filters_land(app, cx);
    next_frame(cx);
}

/// Opens the menu of `name`'s Unstaged row as `opening` opens it, the
/// list focused and, from the keyboard, its cursor on the row. Returns
/// the row's bounds and its menu's Ignore…'s.
pub(super) fn open_row_menu(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    name: &str,
    opening: Opening,
) -> (Bounds<Pixels>, Bounds<Pixels>) {
    open_row_menu_showing(app, cx, name, opening, IGNORE_ITEM)
}

/// [`open_row_menu`] for a menu that draws `item`, whose bounds it
/// returns with the row's.
pub(super) fn open_row_menu_showing(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    name: &str,
    opening: Opening,
    item: &'static str,
) -> (Bounds<Pixels>, Bounds<Pixels>) {
    let selector: &'static str = format!(
        "working-row-{}",
        position_of(app, cx, name, ChangeArea::Unstaged)
    )
    .leak();
    let row = cx.debug_bounds(selector).expect(selector);
    let list = app.read_with(cx, |app, _| app.file_focus.clone());
    match opening {
        Opening::RightClick => {
            cx.update(|window, cx| list.focus(window, cx));
            let pointer = point(row.left() + px(16.), row.center().y);
            cx.simulate_mouse_move(pointer, None, Modifiers::default());
            cx.simulate_mouse_down(pointer, gpui::MouseButton::Right, Modifiers::default());
            cx.simulate_mouse_up(pointer, gpui::MouseButton::Right, Modifiers::default());
        }
        Opening::Keyboard => {
            cx.simulate_click(row.center(), Modifiers::default());
            cx.update(|window, cx| list.focus(window, cx));
            next_frame(cx);
            cx.simulate_keystrokes("shift-f10");
        }
    }
    cx.executor().run_until_parked();
    next_frame(cx);
    next_frame(cx);
    let item = cx
        .debug_bounds(item)
        .unwrap_or_else(|| panic!("{opening:?}: {name}'s menu opened"));
    (row, item)
}

/// [`six_files`] in a window tall enough that every row is drawn, with
/// the app's keys bound as the app binds them (a test window binds none
/// of them) and alpha selected: [Staged 2, alpha, beta, Unstaged 4,
/// delta, epsilon, gamma, zeta].
pub(super) async fn six_files_for_menus(
    cx: &mut TestAppContext,
) -> (tempfile::TempDir, Entity<GitTurtle>, &mut VisualTestContext) {
    let (fixture, app, cx) = six_files(cx).await;
    cx.simulate_resize(size(px(1480.), px(1300.)));
    draw(cx);
    cx.update(|_, cx| {
        crate::shortcuts::bind_keys(cx);
        crate::native_accessibility::bind_keys(cx);
    });
    let alpha = cx.debug_bounds("working-row-1").expect("alpha's row");
    cx.simulate_click(alpha.center(), Modifiers::default());
    next_frame(cx);
    (fixture, app, cx)
}

/// Whether `app` runs or holds a write.
pub(super) fn writing(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) -> bool {
    app.read_with(cx, |app, _| {
        app.operation_busy.is_some() || app.operation_task.is_some()
    })
}

/// Holds quiet reads from starting, or lets them start and land. A read
/// already running is not held: it lands first, so the next quiet read
/// is one the test starts, as a write's reload. A read the window
/// started on its own, put back to wait by a fixture's refresh and a
/// commit's selection and started again as each landed, once ran on
/// through a held write in History, where a write stops no quiet read,
/// and the slow reader of a macOS host answered it only after the test
/// asserted that the write's reload waited.
pub(super) fn hold_quiet_reads(app: &Entity<GitTurtle>, cx: &mut VisualTestContext, held: bool) {
    if held {
        crate::views::tests::hold_quiet_reads_for_test(app, cx);
    } else {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.automatic.hold_quiet_reads(false);
                app.try_automatic_refresh(window, cx);
            })
        });
        for _ in 0..8 {
            if !app.read_with(cx, |app, _| app.automatic.quiet_read_requested()) {
                break;
            }
            app.read_with(cx, |app, _| app.worker.wait_idle());
            cx.executor().run_until_parked();
        }
        crate::path_filter::filters_land(app, cx);
    }
    next_frame(cx);
}

/// A History window on a clean worktree, wide enough for the action bar
/// and the navigator, with the app's keys bound. Keep the returned
/// directory until the test ends.
pub(super) async fn clean_history_for_menus(
    cx: &mut TestAppContext,
) -> (tempfile::TempDir, Entity<GitTurtle>, &mut VisualTestContext) {
    let (fixture, app, cx) =
        open_history_window_populated(cx, &[], &[], size(px(1480.), px(980.))).await;
    cx.update(|window, cx| {
        crate::shortcuts::bind_keys(cx);
        crate::native_accessibility::bind_keys(cx);
        app.update(cx, |app, cx| app.select_commit(0, window, cx));
    });
    crate::views::tests::settle(&app, cx).await;
    refreshed(&app, cx).await;
    (fixture, app, cx)
}
