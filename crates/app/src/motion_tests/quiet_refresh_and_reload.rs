use super::super::*;
use super::helpers::*;
use crate::views::tests::draw;
use crate::views::tests::fixture_git;
use crate::views::tests::history_script;
use crate::views::tests::history_window_from;
use crate::workspace::refusals::Refusal;
use core::prelude::v1::test;

/// Asks for a quiet read as the local watcher does when a file is saved
/// outside the app, through the repository's subscription, or as the
/// status bar's Refresh does with `refresh`, and notifies, as any other
/// change in the window would, which a keyboard's menu follows.
fn quiet_read_asked(app: &Entity<GitTurtle>, cx: &mut VisualTestContext, refresh: bool) {
    if refresh {
        cx.update(|window, cx| app.update(cx, |app, cx| app.retry_automatic_refresh(window, cx)));
    } else {
        // The subscription is made on the operation thread.
        app.read_with(cx, |app, _| app.operations.drain());
        cx.executor().run_until_parked();
        app.update(cx, |app, _| {
            app.automatic
                .report_local_change(crate::local_refresh::LocalChange {
                    worktree: true,
                    ..Default::default()
                })
        });
        cx.executor().run_until_parked();
    }
    assert!(
        app.read_with(cx, |app, _| app.automatic.quiet_read_requested()),
        "a quiet read was asked for"
    );
    app.update(cx, |_, cx| cx.notify());
    next_frame(cx);
}

/// A working row's menu, opened as `opening` opens it, stays refused
/// once a write that reloads the repository quietly ends, as Create
/// branch does, until that reload lands, held here: built again as the
/// write ended, its items acted on what the window showed before the
/// write, as a commit's Revert offered a commit an Undo had just taken
/// away. A quiet read the watcher asks for, as a file saved outside the
/// app brings, or the status bar's Refresh asks for refuses nothing.
async fn a_row_menu_waits_for_its_writes_reload(cx: &mut TestAppContext, opening: Opening) {
    let (_fixture, app, cx) = six_files_for_menus(cx).await;
    open_row_menu(&app, cx, "gamma.txt", opening);
    let delete = |cx: &mut VisualTestContext| offered(cx, "Delete untracked file…");
    assert_eq!(delete(cx), Some(true), "{opening:?}: at rest");
    hold_quiet_reads(&app, cx, true);
    let write = held(
        &app,
        cx,
        gitturtle_core::WriteCommand::CreateBranch {
            name: "side-q9".into(),
            start_point: None,
        },
    );
    assert_eq!(delete(cx), Some(false), "{opening:?}: while the write runs");
    release(&app, write, cx).await;
    next_frame(cx);
    assert!(
        app.read_with(cx, |app, _| app.operation_busy.is_none()),
        "the write ended"
    );
    assert_eq!(
        delete(cx),
        Some(false),
        "{opening:?}: refused until the write's reload lands"
    );
    hold_quiet_reads(&app, cx, false);
    assert_eq!(
        delete(cx),
        Some(true),
        "{opening:?}: available once it lands"
    );
    for (source, refresh) in [("the watcher", false), ("Refresh", true)] {
        hold_quiet_reads(&app, cx, true);
        quiet_read_asked(&app, cx, refresh);
        assert_eq!(
            delete(cx),
            Some(true),
            "{opening:?}: a quiet read {source} asks for refuses nothing"
        );
        hold_quiet_reads(&app, cx, false);
        assert_eq!(delete(cx), Some(true), "{opening:?}: after {source}'s read");
    }
}

#[gpui::test]
async fn a_right_click_menu_waits_for_its_writes_reload(cx: &mut TestAppContext) {
    a_row_menu_waits_for_its_writes_reload(cx, Opening::RightClick).await;
}

#[gpui::test]
async fn a_keyboard_menu_waits_for_its_writes_reload(cx: &mut TestAppContext) {
    a_row_menu_waits_for_its_writes_reload(cx, Opening::Keyboard).await;
}

/// A working row's menu, opened as `opening` opens it, stays refused
/// once a Stage of its file ends, until the status read the Stage asks
/// for as it ends lands, held here, as a write's quiet reload is waited
/// for (`a_row_menu_waits_for_its_writes_reload`). Built again as the
/// Stage ended, from the status the window still showed, it offered
/// Delete untracked file… for the file the Stage had just added, until
/// the read landed and built it once more.
async fn a_row_menu_waits_for_its_writes_status_read(cx: &mut TestAppContext, opening: Opening) {
    let (_fixture, app, cx) = six_files_for_menus(cx).await;
    open_row_menu(&app, cx, "gamma.txt", opening);
    let delete = |cx: &mut VisualTestContext| offered(cx, "Delete untracked file…");
    assert_eq!(delete(cx), Some(true), "{opening:?}: at rest");
    let write = held(
        &app,
        cx,
        gitturtle_core::WriteCommand::Stage {
            paths: vec![PathBuf::from("gamma.txt")],
        },
    );
    assert_eq!(delete(cx), Some(false), "{opening:?}: while the Stage runs");
    // The status read the Stage asks for as it ends waits behind this.
    let status = app.update(cx, |app, _| app.operations.hold());
    drop(write);
    let write = app
        .update(cx, |app, _| app.operation_task.take())
        .expect("the write");
    write.await;
    cx.executor().run_until_parked();
    next_frame(cx);
    assert!(
        app.read_with(cx, |app, _| app.operation_busy.is_none()
            && app.status_task.is_some()),
        "{opening:?}: the Stage ended, and its status read is held"
    );
    assert_eq!(
        delete(cx),
        Some(false),
        "{opening:?}: refused until the Stage's status read lands"
    );
    drop(status);
    crate::views::tests::settle(&app, cx).await;
    crate::path_filter::filters_land(&app, cx);
    next_frame(cx);
    assert_eq!(
        app.read_with(cx, |app, _| app.work_status.as_ref().and_then(|status| {
            status
                .entries
                .iter()
                .find(|entry| entry.path == std::path::Path::new("gamma.txt"))
                .map(|entry| entry.untracked)
        })),
        Some(false),
        "{opening:?}: gamma is staged"
    );
    assert_eq!(
        delete(cx),
        None,
        "{opening:?}: nothing offers to delete gamma once the read lands"
    );
}

#[gpui::test]
async fn a_right_click_menu_waits_for_its_writes_status_read(cx: &mut TestAppContext) {
    a_row_menu_waits_for_its_writes_status_read(cx, Opening::RightClick).await;
}

#[gpui::test]
async fn a_keyboard_menu_waits_for_its_writes_status_read(cx: &mut TestAppContext) {
    a_row_menu_waits_for_its_writes_status_read(cx, Opening::Keyboard).await;
}

/// A working row's keyboard menu stays refused once a Stage ends and
/// Refresh, pressed while the status read the Stage asked for runs,
/// reads the status again in its place, until that new read lands, both
/// held here, and offers its items once it has. Replaced unmarked, the
/// Stage's read was no longer counted, and the menu was built again from
/// the status the window still showed, offering its items, before
/// either read had landed.
#[gpui::test]
async fn a_keyboard_menu_waits_for_a_refresh_in_place_of_its_writes_status_read(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, cx) = six_files_for_menus(cx).await;
    open_row_menu(&app, cx, "gamma.txt", Opening::Keyboard);
    let delete = |cx: &mut VisualTestContext| offered(cx, "Delete untracked file…");
    assert_eq!(delete(cx), Some(true), "at rest");
    let write = held(
        &app,
        cx,
        gitturtle_core::WriteCommand::Stage {
            paths: vec![PathBuf::from("zeta.txt")],
        },
    );
    assert_eq!(delete(cx), Some(false), "while the Stage runs");
    // The status read the Stage asks for as it ends, and the one Refresh
    // asks for in its place, wait behind this.
    let status = app.update(cx, |app, _| app.operations.hold());
    drop(write);
    let write = app
        .update(cx, |app, _| app.operation_task.take())
        .expect("the write");
    write.await;
    cx.executor().run_until_parked();
    next_frame(cx);
    let asked = app.read_with(cx, |app, _| {
        assert!(
            app.operation_busy.is_none() && app.status_task.is_some(),
            "the Stage ended, and its status read is held"
        );
        app.work_generation
    });
    assert_eq!(
        delete(cx),
        Some(false),
        "refused while the Stage's status read runs"
    );
    // Refresh's shortcut, pressed in the menu, reaches the window.
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-r"
    } else {
        "ctrl-r"
    });
    cx.executor().run_until_parked();
    next_frame(cx);
    assert!(
        app.read_with(cx, |app, _| app.work_generation != asked
            && app.status_task.is_some()),
        "Refresh read the status again in place of the Stage's read, held too"
    );
    assert_eq!(
        delete(cx),
        Some(false),
        "refused until the read that replaced the Stage's lands"
    );
    assert!(focus_in_keyed_menu(&app, cx), "focus stays in the menu");
    drop(status);
    crate::views::tests::settle(&app, cx).await;
    crate::path_filter::filters_land(&app, cx);
    next_frame(cx);
    assert!(
        app.read_with(cx, |app, _| app.status_task.is_none()
            && !app.write_unsettled()),
        "the read that replaced the Stage's landed"
    );
    assert_eq!(delete(cx), Some(true), "available once it lands");
}

/// Reads the working state again quietly, as the local watcher does
/// after a change outside the app, and lands the read but not the rows
/// it brings, which a hold on the filter's thread keeps preparing.
fn quietly_read_while_rows_held(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) {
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
    for _ in 0..8 {
        if !app.read_with(cx, |app, _| app.automatic.quiet_read_requested()) {
            break;
        }
        app.read_with(cx, |app, _| app.worker.wait_idle());
        cx.executor().run_until_parked();
    }
    next_frame(cx);
    assert!(
        app.read_with(cx, |app, _| app.working_paths.pending),
        "the read landed and its rows are being prepared"
    );
}

/// A working row's right-click menu is built again once for each change
/// it follows, by the window or by its row: once as a write starts,
/// once as it ends, once for the status read the write asks for, as the
/// read's rows land rather than as the read does, and once as its
/// file's status changes outside the app. Waiting for the filter's rows
/// through a write, it is built again once for each change of the
/// reason its refused items state: as the write starts, as it looks
/// busy, as it ends, and as a newer status lands and its rows become
/// why, with no write starting or ending; not as the write's reload
/// lands, and once as the rows do. Built again from the file and the
/// write's state together, by its row, and for the write as well, by
/// the window, it was built twice as each write started, and twice more
/// as the read landed, before its rows.
#[gpui::test]
async fn a_right_click_working_menu_is_built_once_per_change(cx: &mut TestAppContext) {
    use crate::working_selection::Preparation;
    let (_fixture, app, cx) = six_files_for_menus(cx).await;
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    open_row_menu(&app, cx, "gamma.txt", Opening::RightClick);
    let menu = cx
        .update(|_, cx| crate::native_accessibility::open_pointer_menus(cx))
        .pop()
        .expect("gamma's menu")
        .entity_id();
    // How often the menu has been built again since the last count, as
    // the window or its row builds it.
    let mut counted = crate::native_accessibility::pointer_menu_builds(menu);
    let mut built = move || {
        let builds = crate::native_accessibility::pointer_menu_builds(menu);
        builds - std::mem::replace(&mut counted, builds)
    };
    let delete = |cx: &mut VisualTestContext| offered(cx, "Delete untracked file…");
    let write = held(
        &app,
        cx,
        gitturtle_core::WriteCommand::Stage {
            paths: vec![PathBuf::from("zeta.txt")],
        },
    );
    next_frame(cx);
    assert_eq!(built(), 1, "built once as the write starts");
    assert_eq!(delete(cx), Some(false), "while the write runs");
    // The status read the Stage asks for as it ends waits behind this.
    let status = app.update(cx, |app, _| app.operations.hold());
    drop(write);
    let write = app
        .update(cx, |app, _| app.operation_task.take())
        .expect("the write");
    write.await;
    cx.executor().run_until_parked();
    next_frame(cx);
    assert!(
        app.read_with(cx, |app, _| app.operation_busy.is_none()
            && app.status_task.is_some()),
        "the write ended, and its status read is held"
    );
    assert_eq!(built(), 1, "built once as the write ends");
    // The read lands; the rows it brings wait behind this. It is
    // answered and handled where the window handles it, not taken and
    // awaited, which would leave no read in flight before it landed.
    let rows = app.update(cx, |app, _| app.file_paths.executor().hold());
    drop(status);
    app.read_with(cx, |app, _| app.operations.drain());
    cx.executor().run_until_parked();
    next_frame(cx);
    assert!(
        app.read_with(cx, |app, _| !app.write_unsettled()
            && app.working_paths.pending),
        "the read landed, and its rows are held"
    );
    assert_eq!(built(), 0, "not built while its rows are prepared");
    drop(rows);
    crate::path_filter::filters_land(&app, cx);
    next_frame(cx);
    assert_eq!(built(), 1, "built once as its rows land");
    assert_eq!(delete(cx), Some(true), "once the rows land");
    // Every quiet read the window has asked for lands before gamma
    // changes outside the app, so only the read that change asks for
    // reads it. One asked for earlier, as the rescan the watcher's setup
    // asks for as it lands, which each read the test starts puts back to
    // wait, ran on a slow host as the test changed gamma: it read gamma
    // added but not yet edited, and its rows, drawn before those of the
    // read the change asked for, took gamma's Unstaged row away for a
    // frame, and the row's open menu with it, so that menu was never
    // built again (macOS, Quality run 42394566783).
    quiet_reads_land(&app, cx);
    fixture_git(&repository, &["add", "gamma.txt"]);
    std::fs::write(repository.join("gamma.txt"), "gamma\nedited\n").unwrap();
    quietly_refreshed(&app, cx);
    next_frame(cx);
    assert_eq!(built(), 1, "built once as gamma's status changes");
    assert_eq!(
        offered(cx, "Discard changes…"),
        Some(true),
        "for gamma's edit"
    );
    // The filter's rows wait behind this; gamma matches its query.
    let waiting = |cx: &mut VisualTestContext, reason: &str| {
        offered(
            cx,
            &format!(
                "Discard changes…, available when {} finishes",
                reason.trim_end_matches('…')
            ),
        )
    };
    let rows = app.update(cx, |app, _| app.file_paths.executor().hold());
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.working_filter
                .update(cx, |input, cx| input.set_value("a", window, cx));
            app.filter_working_paths(window, cx);
        })
    });
    next_frame(cx);
    assert_eq!(built(), 0, "not built as the filter's rows are prepared");
    let write = app.update(cx, |app, _| app.operations.hold());
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.write(
                gitturtle_core::WriteCommand::CreateBranch {
                    name: "side-q9".into(),
                    start_point: None,
                },
                "Creating branch…",
                window,
                cx,
            )
        })
    });
    next_frame(cx);
    assert!(
        app.read_with(cx, |app, _| app.operation_busy.is_some()
            && app.operation_shown().is_none()),
        "the write runs, and does not look busy yet"
    );
    assert_eq!(built(), 1, "built once as the write starts");
    assert_eq!(waiting(cx, "filtering…"), Some(false), "for the filter");
    cx.executor()
        .advance_clock(crate::workspace::BUSY_LOOK_DELAY);
    cx.executor().run_until_parked();
    next_frame(cx);
    assert!(
        app.read_with(cx, |app, _| app.operation_shown().is_some()
            && app.working_paths.pending),
        "the write looks busy, and the filter's rows are still prepared"
    );
    assert_eq!(built(), 1, "built once as the write looks busy");
    assert_eq!(
        waiting(cx, "creating branch…"),
        Some(false),
        "naming the write"
    );
    drop(write);
    let write = app
        .update(cx, |app, _| app.operation_task.take())
        .expect("the write");
    write.await;
    cx.executor().run_until_parked();
    next_frame(cx);
    assert!(
        app.read_with(cx, |app, _| app.operation_busy.is_none()
            && app.working_paths.pending),
        "the write ended, and the filter's rows are still prepared"
    );
    assert_eq!(built(), 1, "built once as the write ends");
    assert_eq!(
        waiting(cx, "filtering…"),
        Some(false),
        "for the filter again"
    );
    quiet_reads_land(&app, cx);
    next_frame(cx);
    assert!(
        app.read_with(cx, |app, _| !app.write_unsettled()
            && app.working_paths.pending
            && app.working_paths.preparation == Preparation::Filter),
        "the write's reload landed, and the filter's rows are still prepared"
    );
    assert_eq!(built(), 0, "not built as the write's reload lands");
    std::fs::write(repository.join("omega.txt"), "omega\n").unwrap();
    quietly_read_while_rows_held(&app, cx);
    assert!(
        app.read_with(cx, |app, _| !app.write_unsettled()
            && app.working_paths.preparation == Preparation::Status),
        "the filter prepares the newer status's rows, and no write is unsettled"
    );
    assert_eq!(
        built(),
        1,
        "built once as the newer status's rows become why"
    );
    assert_eq!(
        waiting(cx, "refreshing…"),
        Some(false),
        "for the newer status"
    );
    drop(rows);
    crate::path_filter::filters_land(&app, cx);
    next_frame(cx);
    assert_eq!(built(), 1, "built once as the rows land");
    assert_eq!(
        offered(cx, "Discard changes…"),
        Some(true),
        "once the rows land"
    );
}

/// A working row's right-click menu waits for the rows a status read
/// brings: a Stage of zeta ends after gamma, untracked as the menu
/// opened, was added and edited outside the app, and the Stage's read
/// lands with its rows held. The menu keeps its items refused as the
/// write left them, rather than offering Delete untracked file… for the
/// file as the previous rows, still drawn, show it, and once the rows
/// land it offers Discard changes…. A menu opened on the previous rows
/// while new ones are prepared refuses its items, as a click on those
/// rows refuses, each saying why ("Refreshing…"), until the rows land
/// and build it again; it once showed them refused with no reason.
/// Built again as the read landed, the menu offered Delete untracked
/// file… for a file the read had found added, until the rows landed.
#[gpui::test]
async fn a_right_click_working_menu_waits_for_its_rows(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = six_files_for_menus(cx).await;
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    open_row_menu(&app, cx, "gamma.txt", Opening::RightClick);
    let delete = |cx: &mut VisualTestContext| offered_plainly(cx, "Delete untracked file…");
    let discard = |cx: &mut VisualTestContext| offered_plainly(cx, "Discard changes…");
    let write = held(
        &app,
        cx,
        gitturtle_core::WriteCommand::Stage {
            paths: vec![PathBuf::from("zeta.txt")],
        },
    );
    assert_eq!(
        offered(cx, "Delete untracked file…"),
        Some(false),
        "while the Stage runs"
    );
    assert_eq!(delete(cx), None, "naming the Stage");
    fixture_git(&repository, &["add", "gamma.txt"]);
    std::fs::write(repository.join("gamma.txt"), "gamma\nedited\n").unwrap();
    let rows = app.update(cx, |app, _| app.file_paths.executor().hold());
    // The Stage ends and its status read lands where the window handles
    // it, the read not taken and awaited.
    drop(write);
    let write = app
        .update(cx, |app, _| app.operation_task.take())
        .expect("the write");
    write.await;
    app.read_with(cx, |app, _| app.operations.drain());
    cx.executor().run_until_parked();
    next_frame(cx);
    assert!(
        app.read_with(cx, |app, _| !app.write_unsettled()
            && app.working_paths.pending),
        "the Stage and its read landed, and its rows are held"
    );
    assert_eq!(
        offered(cx, "Delete untracked file…"),
        Some(false),
        "refused while the rows are prepared, not offered for gamma as the previous rows show it"
    );
    assert_eq!(discard(cx), None, "built from the previous rows no more");
    drop(rows);
    crate::path_filter::filters_land(&app, cx);
    next_frame(cx);
    assert_eq!(
        discard(cx),
        Some(true),
        "for gamma's edit once its rows land"
    );
    assert_eq!(delete(cx), None, "once its rows land");
    cx.simulate_keystrokes("escape");
    next_frame(cx);
    // Opened on the previous rows while a new file's rows are prepared.
    let gamma: &'static str = format!(
        "working-row-{}",
        position_of(&app, cx, "gamma.txt", ChangeArea::Unstaged)
    )
    .leak();
    let rows = app.update(cx, |app, _| app.file_paths.executor().hold());
    std::fs::write(repository.join("omega.txt"), "omega\n").unwrap();
    quietly_read_while_rows_held(&app, cx);
    right_click(cx, gamma);
    assert_eq!(
        offered(cx, "Discard changes…, available when refreshing finishes"),
        Some(false),
        "a menu opened on rows being replaced refuses its items, each saying why"
    );
    assert_eq!(discard(cx), None, "none refused with nothing to say why");
    drop(rows);
    crate::path_filter::filters_land(&app, cx);
    next_frame(cx);
    assert_eq!(discard(cx), Some(true), "available once the rows land");
    cx.simulate_keystrokes("escape");
    next_frame(cx);
}

/// A working row's menu, opened as `opening` opens it at rest, keeps
/// its items while the rows of a newer status are prepared, and is
/// built again at once, every item refused and saying why, as a write
/// starts meanwhile: "Refreshing…", for the rows, since the write shows
/// none of its busy look yet; once the rows land it is built from them,
/// refusing what the write refuses, and once the write's reload lands it
/// offers its items again. Waiting for the rows, it kept offering Delete
/// untracked file… through the write until the rows landed.
async fn a_row_menu_refuses_a_write_started_while_its_rows_are_prepared(
    cx: &mut TestAppContext,
    opening: Opening,
) {
    let (_fixture, app, cx) = six_files_for_menus(cx).await;
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    open_row_menu(&app, cx, "gamma.txt", opening);
    let delete = |cx: &mut VisualTestContext| offered_plainly(cx, "Delete untracked file…");
    // Until the held write looks busy, the rows are why.
    let waiting = |cx: &mut VisualTestContext| {
        offered(
            cx,
            "Delete untracked file…, available when refreshing finishes",
        )
    };
    assert_eq!(delete(cx), Some(true), "{opening:?}: at rest");
    let rows = app.update(cx, |app, _| app.file_paths.executor().hold());
    std::fs::write(repository.join("omega.txt"), "omega\n").unwrap();
    quietly_read_while_rows_held(&app, cx);
    assert_eq!(
        delete(cx),
        Some(true),
        "{opening:?}: kept as it was built while the rows are prepared"
    );
    let write = held(
        &app,
        cx,
        gitturtle_core::WriteCommand::CreateBranch {
            name: "side-q9".into(),
            start_point: None,
        },
    );
    assert!(
        app.read_with(cx, |app, _| app.operation_busy.is_some()
            && app.working_paths.pending),
        "{opening:?}: a write runs while the rows are prepared"
    );
    assert_eq!(
        waiting(cx),
        Some(false),
        "{opening:?}: refused at once as the write starts, saying why"
    );
    assert_eq!(delete(cx), None, "{opening:?}: offered no more");
    drop(rows);
    crate::path_filter::filters_land(&app, cx);
    next_frame(cx);
    assert_eq!(
        offered(cx, "Delete untracked file…"),
        Some(false),
        "{opening:?}: built from the new rows, refused while the write runs"
    );
    assert_eq!(delete(cx), None, "{opening:?}: naming the write");
    assert_eq!(waiting(cx), None, "{opening:?}: the rows have landed");
    release(&app, write, cx).await;
    quiet_reads_land(&app, cx);
    crate::path_filter::filters_land(&app, cx);
    next_frame(cx);
    assert_eq!(
        delete(cx),
        Some(true),
        "{opening:?}: offered once the write's reload lands"
    );
}

#[gpui::test]
async fn a_right_click_menu_refuses_a_write_started_while_its_rows_are_prepared(
    cx: &mut TestAppContext,
) {
    a_row_menu_refuses_a_write_started_while_its_rows_are_prepared(cx, Opening::RightClick).await;
}

#[gpui::test]
async fn a_keyboard_menu_refuses_a_write_started_while_its_rows_are_prepared(
    cx: &mut TestAppContext,
) {
    a_row_menu_refuses_a_write_started_while_its_rows_are_prepared(cx, Opening::Keyboard).await;
}

/// What the rows a Working row's menu waits for are prepared for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Cause {
    /// The filter's query.
    Filter,
    /// A newer status, as a quiet read lands it.
    Status,
}

/// A working row's menu waiting for rows being prepared for `cause`
/// refuses every item, each stating why at its row's end
/// (`working_rows_wait`): "Filtering…" for the filter's query, as the
/// list says "Filtering working paths…" until its first rows land, and
/// "Refreshing…" for a newer status; while a write started meanwhile
/// runs, `through_write`, what the rows are for until the write looks
/// busy, `BUSY_LOOK_DELAY` after the rows began to be prepared, and
/// then the write, by the label it runs under, as Fetch, Pull and Push
/// name it, built again as it looks busy, and once more what the rows
/// are for as it ends, built again then. Named as it started, the write
/// was named inside the delay in which a write that lands sooner shows
/// none of its busy look. A right-click's menu opens on the rows
/// being prepared; a keyboard's, which Shift-F10 on those rows does not
/// open, opens at rest and keeps its items until a write starts. Once
/// the rows land, and any write's reload, it offers its items. Every
/// item once said "Refreshing…", for a filter's rows too and through a
/// write, though the Changes header says so only while a status is read.
async fn a_waiting_row_menu_states_why_by_its_cause(
    cx: &mut TestAppContext,
    opening: Opening,
    cause: Cause,
    through_write: bool,
) {
    let at = format!("{opening:?}, {cause:?}");
    let (_fixture, app, cx) = six_files_for_menus(cx).await;
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let gamma: &'static str = format!(
        "working-row-{}",
        position_of(&app, cx, "gamma.txt", ChangeArea::Unstaged)
    )
    .leak();
    let waiting = |cx: &mut VisualTestContext, reason: &str| {
        offered(
            cx,
            &format!(
                "Delete untracked file…, available when {} finishes",
                reason.trim_end_matches('…')
            ),
        )
    };
    let delete = |cx: &mut VisualTestContext| offered_plainly(cx, "Delete untracked file…");
    if let Opening::Keyboard = opening {
        open_row_menu(&app, cx, "gamma.txt", opening);
        assert_eq!(delete(cx), Some(true), "{at}: at rest");
    }
    let rows = app.update(cx, |app, _| app.file_paths.executor().hold());
    if cause == Cause::Filter {
        // Every file but epsilon matches.
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.working_filter
                    .update(cx, |input, cx| input.set_value("a", window, cx));
                app.filter_working_paths(window, cx);
            })
        });
        next_frame(cx);
    } else {
        std::fs::write(repository.join("omega.txt"), "omega\n").unwrap();
        quietly_read_while_rows_held(&app, cx);
    }
    assert!(
        app.read_with(cx, |app, _| app.working_paths.pending),
        "{at}: the rows are prepared"
    );
    let reason = if cause == Cause::Filter {
        "filtering…"
    } else {
        "refreshing…"
    };
    match opening {
        Opening::RightClick => {
            right_click(cx, gamma);
            assert_eq!(
                waiting(cx, reason),
                Some(false),
                "{at}: opened on rows being prepared, refused, saying {reason:?}"
            );
            assert_eq!(
                delete(cx),
                None,
                "{at}: none refused with nothing to say why"
            );
        }
        Opening::Keyboard => assert_eq!(
            delete(cx),
            Some(true),
            "{at}: kept as it was built while the rows are prepared"
        ),
    }
    if through_write {
        let write = app.update(cx, |app, _| app.operations.hold());
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.write(
                    gitturtle_core::WriteCommand::CreateBranch {
                        name: "side-q9".into(),
                        start_point: None,
                    },
                    "Creating branch…",
                    window,
                    cx,
                )
            })
        });
        next_frame(cx);
        assert!(
            app.read_with(cx, |app, _| app.operation_busy.is_some()
                && app.operation_shown().is_none()),
            "{at}: the write runs, and does not look busy yet"
        );
        assert_eq!(
            waiting(cx, reason),
            Some(false),
            "{at}: built again as the write starts, saying {reason:?} until it looks busy"
        );
        assert_eq!(
            waiting(cx, "creating branch…"),
            None,
            "{at}: not named before it looks busy"
        );
        assert_eq!(delete(cx), None, "{at}: offered no more");
        cx.executor()
            .advance_clock(crate::workspace::BUSY_LOOK_DELAY);
        cx.executor().run_until_parked();
        next_frame(cx);
        assert!(
            app.read_with(cx, |app, _| app.operation_shown().is_some()
                && app.working_paths.pending),
            "{at}: the write looks busy, and the rows are still prepared"
        );
        assert_eq!(
            waiting(cx, "creating branch…"),
            Some(false),
            "{at}: built again as the write looks busy, naming it"
        );
        assert_eq!(waiting(cx, reason), None, "{at}: the write is why");
        // The write ends while the rows are still prepared.
        drop(write);
        let task = app
            .update(cx, |app, _| app.operation_task.take())
            .expect("the write");
        task.await;
        cx.executor().run_until_parked();
        next_frame(cx);
        assert!(
            app.read_with(cx, |app, _| app.operation_busy.is_none()
                && app.working_paths.pending),
            "{at}: the write ended, and the rows are still prepared"
        );
        assert_eq!(
            waiting(cx, reason),
            Some(false),
            "{at}: built again as the write ends, saying {reason:?}"
        );
        assert_eq!(
            waiting(cx, "creating branch…"),
            None,
            "{at}: the ended write is not named"
        );
    }
    drop(rows);
    crate::path_filter::filters_land(&app, cx);
    if through_write {
        quiet_reads_land(&app, cx);
        crate::path_filter::filters_land(&app, cx);
    }
    next_frame(cx);
    assert_eq!(delete(cx), Some(true), "{at}: offered once the rows land");
    cx.simulate_keystrokes("escape");
    next_frame(cx);
}

#[gpui::test]
async fn a_right_click_menu_waiting_for_filtered_rows_says_filtering(cx: &mut TestAppContext) {
    a_waiting_row_menu_states_why_by_its_cause(cx, Opening::RightClick, Cause::Filter, false).await;
}

#[gpui::test]
async fn a_right_click_menu_waiting_for_a_newer_status_says_refreshing(cx: &mut TestAppContext) {
    a_waiting_row_menu_states_why_by_its_cause(cx, Opening::RightClick, Cause::Status, false).await;
}

#[gpui::test]
async fn a_right_click_menu_waiting_through_a_write_names_the_write(cx: &mut TestAppContext) {
    a_waiting_row_menu_states_why_by_its_cause(cx, Opening::RightClick, Cause::Status, true).await;
}

#[gpui::test]
async fn a_keyboard_menu_waiting_for_filtered_rows_names_a_write_then_says_filtering(
    cx: &mut TestAppContext,
) {
    a_waiting_row_menu_states_why_by_its_cause(cx, Opening::Keyboard, Cause::Filter, true).await;
}

#[gpui::test]
async fn a_keyboard_menu_waiting_for_a_newer_status_names_a_write_then_says_refreshing(
    cx: &mut TestAppContext,
) {
    a_waiting_row_menu_states_why_by_its_cause(cx, Opening::Keyboard, Cause::Status, true).await;
}

/// A working row's menu waiting for the filter's rows, each item saying
/// "Filtering…", is built again as a newer status lands meanwhile, as a
/// file added outside the app brings: the rows the filter then prepares
/// are that status's, and each item says "Refreshing…" until they land
/// (`working_rows_wait`). A right-click's menu opens on the filter's
/// rows; a keyboard's opens at rest and waits with them once a write
/// that starts and ends meanwhile has built it again. Either kept saying
/// "Filtering…" until the rows landed, since the status's landing starts
/// no write and ends none.
async fn a_waiting_row_menu_follows_a_newer_status_under_the_filter(
    cx: &mut TestAppContext,
    opening: Opening,
) {
    use crate::working_selection::Preparation;
    let at = format!("{opening:?}");
    let (_fixture, app, cx) = six_files_for_menus(cx).await;
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let gamma: &'static str = format!(
        "working-row-{}",
        position_of(&app, cx, "gamma.txt", ChangeArea::Unstaged)
    )
    .leak();
    let waiting = |cx: &mut VisualTestContext, reason: &str| {
        offered(
            cx,
            &format!(
                "Delete untracked file…, available when {} finishes",
                reason.trim_end_matches('…')
            ),
        )
    };
    let delete = |cx: &mut VisualTestContext| offered(cx, "Delete untracked file…");
    if let Opening::Keyboard = opening {
        open_row_menu(&app, cx, "gamma.txt", opening);
        assert_eq!(delete(cx), Some(true), "{at}: at rest");
    }
    let rows = app.update(cx, |app, _| app.file_paths.executor().hold());
    // Every file but epsilon matches.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.working_filter
                .update(cx, |input, cx| input.set_value("a", window, cx));
            app.filter_working_paths(window, cx);
        })
    });
    next_frame(cx);
    match opening {
        Opening::RightClick => right_click(cx, gamma),
        Opening::Keyboard => {
            let write = held(
                &app,
                cx,
                gitturtle_core::WriteCommand::CreateBranch {
                    name: "side-q9".into(),
                    start_point: None,
                },
            );
            drop(write);
            let task = app
                .update(cx, |app, _| app.operation_task.take())
                .expect("the write");
            task.await;
            cx.executor().run_until_parked();
            quiet_reads_land(&app, cx);
            next_frame(cx);
        }
    }
    assert!(
        app.read_with(cx, |app, _| !app.write_unsettled()
            && app.working_paths.pending
            && app.working_paths.preparation == Preparation::Filter),
        "{at}: the filter's rows are prepared, and no write is unsettled"
    );
    assert_eq!(
        waiting(cx, "filtering…"),
        Some(false),
        "{at}: waiting for the filter's rows, saying so"
    );
    std::fs::write(repository.join("omega.txt"), "omega\n").unwrap();
    quietly_read_while_rows_held(&app, cx);
    assert!(
        app.read_with(cx, |app, _| !app.write_unsettled()
            && app.working_paths.preparation == Preparation::Status),
        "{at}: the filter prepares the newer status's rows, and no write is unsettled"
    );
    assert_eq!(
        waiting(cx, "refreshing…"),
        Some(false),
        "{at}: built again for the newer status's rows, saying so"
    );
    assert_eq!(
        waiting(cx, "filtering…"),
        None,
        "{at}: the filter's own rows are no longer why"
    );
    drop(rows);
    crate::path_filter::filters_land(&app, cx);
    next_frame(cx);
    assert_eq!(delete(cx), Some(true), "{at}: offered once the rows land");
    cx.simulate_keystrokes("escape");
    next_frame(cx);
}

#[gpui::test]
async fn a_right_click_menu_waiting_for_filtered_rows_follows_a_newer_status(
    cx: &mut TestAppContext,
) {
    a_waiting_row_menu_follows_a_newer_status_under_the_filter(cx, Opening::RightClick).await;
}

#[gpui::test]
async fn a_keyboard_menu_waiting_for_filtered_rows_follows_a_newer_status(cx: &mut TestAppContext) {
    a_waiting_row_menu_follows_a_newer_status_under_the_filter(cx, Opening::Keyboard).await;
}

/// A Checkout of the branch already out: it changes nothing, and
/// reloads the repository quietly as it ends, as every write that can
/// move a ref does (`refresh_after_write`).
fn checkout_main() -> gitturtle_core::WriteCommand {
    gitturtle_core::WriteCommand::Checkout {
        branch: "main".into(),
    }
}

/// A navigator branch's keyboard menu stays refused once a write that
/// reloads the repository quietly ends, until that reload lands, held
/// here, as a working row's menu does
/// (`a_row_menu_waits_for_its_writes_reload`): built again as the write
/// ended, Branch actions… acted on a branch a delete had just removed.
#[gpui::test]
async fn a_keyboard_branch_menu_waits_for_its_writes_reload(cx: &mut TestAppContext) {
    let (fixture, app, cx) = clean_history_for_menus(cx).await;
    let main = app.read_with(cx, |app, _| {
        app.nav_rows.iter().position(|row| {
            matches!(row, crate::NavRow::Branch(branch, _)
                if app.branches[*branch].name == "main")
        })
    });
    let main = main.expect("main in the navigator");
    let item = ["Branch actions…"];
    open_keyed_menu(&app, cx, KeyedRow::Branch(main), "shift-f10").await;
    keyed_items(&app, cx, &item, true, "main at rest");
    hold_quiet_reads(&app, cx, true);
    let write = held(&app, cx, checkout_main());
    keyed_items(&app, cx, &item, false, "while the write runs");
    release(&app, write, cx).await;
    next_frame(cx);
    assert!(
        app.read_with(cx, |app, _| app.operation_busy.is_none()),
        "the write ended"
    );
    keyed_items(&app, cx, &item, false, "until the write's reload lands");
    hold_quiet_reads(&app, cx, false);
    keyed_items(&app, cx, &item, true, "once it lands");
    close_keyed_menu(&app, cx, "the branch's menu");
    drop(fixture);
}

/// The branch picker's menu, an AppDropdown opened as a write that
/// reloads the repository quietly runs, stays refused once the write
/// ends, until that reload lands, held here, as a row's menu does.
#[gpui::test]
async fn the_branch_picker_waits_for_its_writes_reload(cx: &mut TestAppContext) {
    const FIND: &str = "Find or create a branch…";
    let (fixture, app, cx) = clean_history_for_menus(cx).await;
    hold_quiet_reads(&app, cx, true);
    let write = held(&app, cx, checkout_main());
    press(cx, "current-branch");
    assert_eq!(offered(cx, FIND), Some(false), "while the write runs");
    release(&app, write, cx).await;
    next_frame(cx);
    assert_eq!(
        offered(cx, FIND),
        Some(false),
        "the picker's menu waits for the write's reload"
    );
    hold_quiet_reads(&app, cx, false);
    assert_eq!(
        offered(cx, FIND),
        Some(true),
        "the picker's menu once the reload lands"
    );
    cx.simulate_keystrokes("escape");
    next_frame(cx);
    drop(fixture);
}

/// Blame opened once a write has ended, before its quiet reload lands,
/// holds the reload off until it closes: a write closes Blame as it
/// starts, and Blame's own read puts a reload that runs back to wait
/// (`cancel_automatic_read`), as the reload held here waits. The reload
/// refuses nothing meanwhile, so the branch picker's menu offers its
/// items while Blame stays open, and closing Blame runs it. Counted
/// while it waited, the reload left every menu that follows writes
/// refused, with nothing to say why, for as long as Blame stayed open,
/// and after it closed until the next local change, which alone started
/// the reload.
#[gpui::test]
async fn blame_held_open_across_a_write_refuses_nothing(cx: &mut TestAppContext) {
    const FIND: &str = "Find or create a branch…";
    let (fixture, app, cx) = clean_history_for_menus(cx).await;
    hold_quiet_reads(&app, cx, true);
    let write = held(&app, cx, checkout_main());
    release(&app, write, cx).await;
    next_frame(cx);
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_blame(0, window, cx)));
    crate::views::tests::settle(&app, cx).await;
    // Blame now holds the reload as the hold did.
    hold_quiet_reads(&app, cx, false);
    assert_eq!(
        app.read_with(cx, |app, _| (
            app.operation_busy.is_none(),
            app.blame.is_visible(),
            app.automatic.quiet_read_requested()
        )),
        (true, true, true),
        "the write ended, Blame stays open, and the write's reload waits for it"
    );
    press(cx, "current-branch");
    assert_eq!(
        offered(cx, FIND),
        Some(true),
        "the picker's menu offers its items while Blame holds the reload"
    );
    cx.simulate_keystrokes("escape");
    next_frame(cx);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.close_blame(window, cx);
        })
    });
    next_frame(cx);
    quiet_reads_land(&app, cx);
    assert!(
        !app.read_with(cx, |app, _| app.automatic.quiet_read_requested()),
        "closing Blame ran the write's reload"
    );
    drop(fixture);
}

/// A project row's keyboard menu in the project pane offers Open
/// project as soon as a write ends: opening another project reads
/// nothing the write's quiet reload brings, so it does not wait for that
/// reload as other menus do; on Settings, where no quiet read runs, the
/// reload waits for the window's return and refuses nothing meanwhile.
/// Read from `write_unsettled`, Open project stayed refused after the
/// write until the reload landed, and on Settings until the window
/// returned to the repository.
#[gpui::test]
async fn a_project_row_waits_for_no_writes_reload(cx: &mut TestAppContext) {
    const OPEN: &str = "Open project";
    let (fixture, app, cx) = clean_history_for_menus(cx).await;
    app.read_with(cx, |app, _| app.preferences_writer.drain());
    app.update(cx, |app, cx| {
        let mut library = crate::project_library::ProjectLibrary::default();
        library.remember(std::path::Path::new("/projects/alpha"));
        app.set_project_library(library);
        app.settings.project_pane = true;
        cx.notify();
    });
    next_frame(cx);
    let open_menu = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.move_project_cursor(true, true, window, cx);
                window.focus(&app.project_pane.focus, cx);
            })
        });
        next_frame(cx);
        cx.simulate_keystrokes("shift-f10");
        cx.executor().run_until_parked();
        next_frame(cx);
        assert!(
            offered(cx, OPEN).is_some(),
            "Shift-F10 opened the project's menu"
        );
    };
    open_menu(cx);
    assert_eq!(offered(cx, OPEN), Some(true), "at rest");
    hold_quiet_reads(&app, cx, true);
    let write = held(&app, cx, checkout_main());
    assert_eq!(offered(cx, OPEN), Some(false), "while the write runs");
    release(&app, write, cx).await;
    next_frame(cx);
    assert!(
        app.read_with(cx, |app, _| app.operation_busy.is_none()
            && app.automatic.quiet_read_requested()),
        "the write ended, and its reload is held"
    );
    assert_eq!(
        offered(cx, OPEN),
        Some(true),
        "once the write ends, before its reload lands"
    );
    hold_quiet_reads(&app, cx, false);
    cx.simulate_keystrokes("escape");
    next_frame(cx);

    // A write that ends while Settings is shown.
    let write = held(&app, cx, checkout_main());
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_settings(window, cx)));
    next_frame(cx);
    release(&app, write, cx).await;
    next_frame(cx);
    assert!(
        app.read_with(cx, |app, _| app.page == AppPage::Settings
            && app.operation_busy.is_none()
            && app.automatic.quiet_read_requested()),
        "the write ended on Settings, and its reload waits for the repository"
    );
    assert!(
        !app.read_with(cx, |app, _| app.write_unsettled()),
        "a reload that waits for the window's return refuses nothing"
    );
    open_menu(cx);
    assert_eq!(
        offered(cx, OPEN),
        Some(true),
        "on Settings once the write ends"
    );
    cx.simulate_keystrokes("escape");
    next_frame(cx);
    cx.update(|window, cx| app.update(cx, |app, cx| app.return_from_page(window, cx)));
    next_frame(cx);
    quiet_reads_land(&app, cx);
    assert!(
        !app.read_with(cx, |app, _| app.automatic.quiet_read_requested()),
        "returning to the repository ran the write's reload"
    );
    drop(fixture);
}

/// Lets the quiet reload a write asked for as it ended, held until now,
/// start, and leaves it running.
fn reload_runs(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.automatic.hold_quiet_reads(false);
            app.try_automatic_refresh(window, cx);
        })
    });
    assert!(
        app.read_with(cx, |app, _| app.automatic.quiet_read_running()),
        "the write's reload runs"
    );
}

/// Asserts that a selection's read runs, which has put the write's
/// reload back to wait for it (`cancel_automatic_read`).
fn selection_holds_the_reload(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) {
    assert!(
        app.read_with(cx, |app, _| app.loading.is_some()
            && !app.automatic.quiet_read_running()
            && app.automatic.quiet_read_requested()),
        "the selection's read runs, and the write's reload waits for it"
    );
}

/// A commit selected while a write's quiet reload runs puts the reload
/// back to wait for the selection's read, which starts it again as it
/// lands; menus stay refused throughout. Down, Up and Shift-F10 on HEAD,
/// pressed as an Undo's reload ran, once opened HEAD's menu offering
/// Revert, Cherry-pick, Amend and Undo of the commit the Undo had just
/// taken away: a reload waiting for a selection's read refused nothing,
/// as one an open inspection holds does, so the menu's items were
/// available, refused once the read landed and the reload ran, and
/// available again, its cursor reset at each.
#[gpui::test]
async fn a_commit_selected_as_a_writes_reload_runs_keeps_menus_refused(cx: &mut TestAppContext) {
    let (fixture, app, cx) = clean_history_for_menus(cx).await;
    let head = app.read_with(cx, |app, _| {
        let head = app
            .work_status
            .as_ref()
            .and_then(|status| status.head.clone());
        app.commits
            .iter()
            .position(|commit| Some(&commit.oid) == head.as_ref())
            .expect("HEAD in History")
    });
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.show_history(window, cx);
            app.select_commit(head, window, cx);
            app.pane = Pane::History;
        })
    });
    crate::views::tests::settle(&app, cx).await;
    hold_quiet_reads(&app, cx, true);
    let write = held(&app, cx, checkout_main());
    release(&app, write, cx).await;
    next_frame(cx);
    let list = app.read_with(cx, |app, _| app.focus.clone());
    cx.update(|window, cx| list.focus(window, cx));
    next_frame(cx);
    reload_runs(&app, cx);
    // Each key is taken at once, before the selection's read can land.
    cx.update(|window, cx| {
        for key in ["down", "up", "shift-f10"] {
            window.dispatch_keystroke(
                Keystroke::parse_with_os(key, crate::shortcuts::host_os()).expect("a keystroke"),
                cx,
            );
        }
    });
    next_frame(cx);
    selection_holds_the_reload(&app, cx);
    assert!(
        app.read_with(cx, |app, _| app.selected_commit == Some(head)
            && app.commit_menu.is_some()),
        "Down and Up came back to HEAD, and Shift-F10 opened its menu"
    );
    keyed_items(
        &app,
        cx,
        &COMMIT_ITEMS,
        false,
        "while the selection's read holds the write's reload",
    );
    // Held, the reload the landing read starts waits here rather than
    // landing on the reader's thread while the read is settled.
    app.update(cx, |app, _| app.automatic.hold_quiet_reads(true));
    crate::views::tests::settle(&app, cx).await;
    assert!(
        app.read_with(cx, |app, _| app.loading.is_none()
            && app.automatic.quiet_read_requested()),
        "the selection's read landed, and the write's reload waits to run again"
    );
    keyed_items(
        &app,
        cx,
        &COMMIT_ITEMS,
        false,
        "once the selection's read lands, before the write's reload",
    );
    hold_quiet_reads(&app, cx, false);
    keyed_items(
        &app,
        cx,
        &COMMIT_ITEMS,
        true,
        "once the write's reload lands",
    );
    close_keyed_menu(&app, cx, "HEAD's menu");
    drop(fixture);
}

/// A working row selected while a write's quiet reload runs, as a click
/// on another row after a Commit, puts the reload back to wait for the
/// row's read; the row's menu, opened as `opening` opens it before that
/// read lands, stays refused until the reload lands. It was built from
/// the row's entry as the write had left it, before the reload, as a
/// just-committed file's Delete untracked file… or Discard changes….
async fn a_row_selected_as_a_writes_reload_runs_keeps_its_menu_refused(
    cx: &mut TestAppContext,
    opening: Opening,
) {
    const DELETE: &str = "Delete untracked file…";
    let (_fixture, app, cx) = six_files_for_menus(cx).await;
    hold_quiet_reads(&app, cx, true);
    let write = held(
        &app,
        cx,
        gitturtle_core::WriteCommand::CreateBranch {
            name: "side-q9".into(),
            start_point: None,
        },
    );
    release(&app, write, cx).await;
    next_frame(cx);
    let selector: &'static str = format!(
        "working-row-{}",
        position_of(&app, cx, "gamma.txt", ChangeArea::Unstaged)
    )
    .leak();
    let row = cx.debug_bounds(selector).expect(selector);
    let list = app.read_with(cx, |app, _| app.file_focus.clone());
    reload_runs(&app, cx);
    // The click and the menu are taken at once, before the row's read
    // can land.
    let press = |window: &mut Window, cx: &mut App, button, position| {
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                position,
                modifiers: Modifiers::default(),
                button,
                click_count: 1,
                first_mouse: false,
            }),
            cx,
        );
        window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                position,
                modifiers: Modifiers::default(),
                button,
                click_count: 1,
            }),
            cx,
        );
    };
    cx.update(|window, cx| {
        press(window, cx, gpui::MouseButton::Left, row.center());
        list.focus(window, cx);
    });
    next_frame(cx);
    cx.update(|window, cx| match opening {
        Opening::RightClick => press(
            window,
            cx,
            gpui::MouseButton::Right,
            point(row.left() + px(16.), row.center().y),
        ),
        Opening::Keyboard => {
            window.dispatch_keystroke(Keystroke::parse("shift-f10").expect("a keystroke"), cx);
        }
    });
    next_frame(cx);
    next_frame(cx);
    selection_holds_the_reload(&app, cx);
    assert!(
        app.read_with(cx, |app, _| app
            .working_selected
            .and_then(|(index, _)| app.work_status.as_ref()?.entries.get(index))
            .is_some_and(
                |entry| entry.path.as_os_str() == std::ffi::OsStr::new("gamma.txt")
            )),
        "{opening:?}: the click selected gamma"
    );
    assert_eq!(
        offered(cx, DELETE),
        Some(false),
        "{opening:?}: refused while the row's read holds the write's reload"
    );
    crate::views::tests::settle(&app, cx).await;
    quiet_reads_land(&app, cx);
    crate::path_filter::filters_land(&app, cx);
    next_frame(cx);
    assert_eq!(
        offered(cx, DELETE),
        Some(true),
        "{opening:?}: available once the write's reload lands"
    );
    cx.simulate_keystrokes("escape");
    next_frame(cx);
}

#[gpui::test]
async fn a_row_selected_as_a_writes_reload_runs_keeps_its_right_click_menu_refused(
    cx: &mut TestAppContext,
) {
    a_row_selected_as_a_writes_reload_runs_keeps_its_menu_refused(cx, Opening::RightClick).await;
}

#[gpui::test]
async fn a_row_selected_as_a_writes_reload_runs_keeps_its_keyboard_menu_refused(
    cx: &mut TestAppContext,
) {
    a_row_selected_as_a_writes_reload_runs_keeps_its_menu_refused(cx, Opening::Keyboard).await;
}

/// A write that ends while Settings is shown leaves its quiet reload
/// waiting for the repository, and returning there through the
/// repository's own tab, as its entry in the tab strip, the tab menu,
/// the tab's shortcut and opening the project again do
/// (`switch_repository_tab`), starts it, as Back does
/// (`return_from_page`). It once waited for the next local change or a
/// regained focus, every menu that follows writes refused meanwhile.
#[gpui::test]
async fn returning_through_the_active_tab_runs_a_writes_reload(cx: &mut TestAppContext) {
    const FIND: &str = "Find or create a branch…";
    let (fixture, app, cx) = clean_history_for_menus(cx).await;
    let write = held(&app, cx, checkout_main());
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_settings(window, cx)));
    next_frame(cx);
    release(&app, write, cx).await;
    next_frame(cx);
    assert!(
        app.read_with(cx, |app, _| app.page == AppPage::Settings
            && app.operation_busy.is_none()
            && app.automatic.quiet_read_requested()),
        "the write ended on Settings, and its reload waits for the repository"
    );
    let tab = app.read_with(cx, |app, _| {
        app.repository_tabs.active.expect("the repository's tab")
    });
    cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(tab, window, cx)));
    next_frame(cx);
    assert!(
        app.read_with(cx, |app, _| app.page == AppPage::Repository
            && app.automatic.quiet_read_running()),
        "back on the repository through its tab, the write's reload runs"
    );
    quiet_reads_land(&app, cx);
    next_frame(cx);
    press(cx, "current-branch");
    assert_eq!(
        offered(cx, FIND),
        Some(true),
        "the picker's menu once the reload lands"
    );
    cx.simulate_keystrokes("escape");
    next_frame(cx);
    drop(fixture);
}

/// The page the window leaves the repository for: Settings, or the hub.
#[derive(Clone, Copy, Debug)]
enum Away {
    Settings,
    Projects,
}

/// Leaves the repository for `away`, as its button does, and draws the
/// page, which takes focus on its first control.
fn leave_for(app: &Entity<GitTurtle>, cx: &mut VisualTestContext, away: Away) {
    cx.update(|window, cx| {
        app.update(cx, |app, cx| match away {
            Away::Settings => app.show_settings(window, cx),
            Away::Projects => app.show_projects(window, cx),
        })
    });
    next_frame(cx);
    assert!(
        app.read_with(cx, |app, _| app.page != AppPage::Repository),
        "{away:?}: the repository is hidden"
    );
}

/// Returns to the repository through its own tab, as its entry in the
/// tab strip does (`switch_repository_tab`), and draws the frames focus
/// returns in.
fn return_through_the_tab(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) {
    let tab = app.read_with(cx, |app, _| {
        app.repository_tabs.active.expect("the repository's tab")
    });
    cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(tab, window, cx)));
    next_frame(cx);
    next_frame(cx);
    assert!(
        app.read_with(cx, |app, _| app.page == AppPage::Repository),
        "back on the repository through its tab"
    );
}

/// Focuses `focus`, which names `what`, leaves the repository for
/// Settings and then for the hub, and returns each time through the
/// repository's own tab: focus is back on `focus` each time, as Back
/// puts it back (`resume_repository_page`).
fn focus_returns_through_the_tab(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    focus: &FocusHandle,
    what: &str,
) {
    let focused = |cx: &mut VisualTestContext| cx.update(|window, _| focus.is_focused(window));
    for away in [Away::Settings, Away::Projects] {
        cx.update(|window, cx| window.focus(focus, cx));
        next_frame(cx);
        assert!(focused(cx), "{what}: focused before the window leaves");
        leave_for(app, cx, away);
        assert!(!focused(cx), "{what}: {away:?} took focus as it opened");
        return_through_the_tab(app, cx);
        assert!(
            focused(cx),
            "{what}: focus returned from {away:?} through the repository's tab"
        );
    }
}

/// Returning through the repository's own tab, from Settings or the
/// hub, puts focus back on History's commit list where it was as the
/// window left, as Back does (`resume_repository_page`).
#[gpui::test]
async fn returning_through_the_active_tab_puts_history_focus_back(cx: &mut TestAppContext) {
    let (fixture, app, cx) = clean_history_for_menus(cx).await;
    let list = app.read_with(cx, |app, _| app.focus.clone());
    focus_returns_through_the_tab(&app, cx, &list, "History's commit list");
    drop(fixture);
}

/// Returning through the repository's own tab puts focus back in
/// Working's commit description where it was as the window left, its
/// exact field rather than the list (`resume_repository_page`): without
/// the return, focus stayed on the Settings or hub control the window
/// had left, which no longer draws.
#[gpui::test]
async fn returning_through_the_active_tab_puts_the_commit_editors_focus_back(
    cx: &mut TestAppContext,
) {
    let (fixture, app, cx) = six_files_for_menus(cx).await;
    let description = app.read_with(cx, |app, cx| app.commit_message.read(cx).focus_handle(cx));
    focus_returns_through_the_tab(&app, cx, &description, "the commit description");
    drop(fixture);
}

/// Returning through the repository's own tab puts focus back in the
/// Find field of Working's preview where it was as the window left,
/// not on the preview's editor or the list (`resume_repository_page`).
#[gpui::test]
async fn returning_through_the_active_tab_puts_find_focus_back(cx: &mut TestAppContext) {
    let (fixture, app, cx) = six_files_for_menus(cx).await;
    crate::views::tests::settle(&app, cx).await;
    let editor = app.read_with(cx, |app, cx| {
        app.patch_editor
            .as_ref()
            .expect("alpha's preview has its editor")
            .focus_handle(cx)
    });
    cx.update(|window, cx| window.focus(&editor, cx));
    next_frame(cx);
    #[cfg(target_os = "macos")]
    cx.simulate_keystrokes("cmd-f");
    #[cfg(not(target_os = "macos"))]
    cx.simulate_keystrokes("ctrl-f");
    next_frame(cx);
    let find = cx
        .update(|window, cx| window.focused(cx))
        .expect("Find takes focus");
    assert!(
        !cx.update(|window, _| editor.is_focused(window)),
        "Find's field holds focus, not the editor"
    );
    focus_returns_through_the_tab(&app, cx, &find, "the preview's Find field");
    drop(fixture);
}

/// A working row's preview that lands while Settings is shown builds no
/// editor, the page hidden (`receive`); returning through the
/// repository's own tab builds it, as Back does
/// (`resume_repository_page`), so the preview is drawn without the row
/// being chosen again.
#[gpui::test]
async fn returning_through_the_active_tab_builds_a_preview_that_landed_meanwhile(
    cx: &mut TestAppContext,
) {
    let (fixture, app, cx) = six_files_for_menus(cx).await;
    crate::views::tests::settle(&app, cx).await;
    let gamma = app.read_with(cx, |app, _| {
        app.work_status
            .as_ref()
            .expect("a status")
            .entries
            .iter()
            .position(|entry| entry.path.as_os_str() == std::ffi::OsStr::new("gamma.txt"))
            .expect("gamma's entry")
    });
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.select_working(gamma, ChangeArea::Unstaged, window, cx);
            app.show_settings(window, cx);
        })
    });
    crate::views::tests::settle(&app, cx).await;
    assert!(
        app.read_with(cx, |app, _| app.page == AppPage::Settings
            && app.working_selected == Some((gamma, ChangeArea::Unstaged))
            && app.content.is_some()
            && app.patch_editor.is_none()),
        "gamma's preview landed on Settings and built no editor"
    );
    return_through_the_tab(&app, cx);
    assert!(
        app.read_with(cx, |app, _| app.patch_editor.is_some()),
        "back through the tab, gamma's preview has its editor"
    );
    drop(fixture);
}

/// A working row's side selected with nothing to show stops the
/// window's reads (`invalidate_read`), a write's running quiet reload
/// with them, and starts that reload again, as History's file filter
/// hiding the selected file and Working rows landing without the
/// selected row do. With no read of its own to start it, the reload once
/// waited for the next local change, every menu that follows writes
/// refused meanwhile.
#[gpui::test]
async fn a_selection_with_nothing_to_show_runs_a_writes_reload_again(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = six_files_for_menus(cx).await;
    hold_quiet_reads(&app, cx, true);
    let write = held(
        &app,
        cx,
        gitturtle_core::WriteCommand::CreateBranch {
            name: "side-q9".into(),
            start_point: None,
        },
    );
    release(&app, write, cx).await;
    next_frame(cx);
    reload_runs(&app, cx);
    let gamma = app.read_with(cx, |app, _| {
        app.work_status
            .as_ref()
            .expect("a status")
            .entries
            .iter()
            .position(|entry| entry.path.as_os_str() == std::ffi::OsStr::new("gamma.txt"))
            .expect("gamma's entry")
    });
    // gamma is untracked: its Staged side has nothing to show.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.select_working(gamma, ChangeArea::Staged, window, cx)
        })
    });
    assert!(
        app.read_with(cx, |app, _| app.working_selected.is_none()),
        "nothing to show, nothing selected"
    );
    assert!(
        app.read_with(cx, |app, _| app.automatic.quiet_read_running()
            && app.write_unsettled()),
        "the write's reload runs again, and menus wait for it"
    );
    quiet_reads_land(&app, cx);
    crate::path_filter::filters_land(&app, cx);
    assert!(
        !app.read_with(cx, |app, _| app.write_unsettled()),
        "menus are offered once the reload lands"
    );
}

/// Ends a write that reloads the repository quietly as it ends, as
/// Create branch does, its reload held from starting.
async fn writes_reload_waits(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) {
    hold_quiet_reads(app, cx, true);
    let write = held(
        app,
        cx,
        gitturtle_core::WriteCommand::CreateBranch {
            name: "side-q9".into(),
            start_point: None,
        },
    );
    release(app, write, cx).await;
    crate::path_filter::filters_land(app, cx);
    next_frame(cx);
    assert!(
        app.read_with(cx, |app, _| app.write_unsettled()
            && !app.automatic.quiet_read_running()),
        "the write ended, and its reload waits"
    );
}

/// Starts the write's reload, held until now, with the path filter's
/// newest answer already waiting on the window's thread, where it lands
/// first, as the reload runs. The filter's lane is a thread
/// `run_until_parked` cannot wait for: drained before the reload starts,
/// its answer is queued on the window's thread ahead of the reload's.
fn filter_lands_as_the_reload_runs(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) {
    app.read_with(cx, |app, _| app.file_paths.drain());
    reload_runs(app, cx);
    cx.executor().run_until_parked();
}

/// Working rows that land without the selected row, as a path filter
/// that leaves its file out, stop the window's reads (`invalidate_read`),
/// a write's running quiet reload with them, and start that reload
/// again. Nothing else started it: it waited for the next local change,
/// every menu that follows writes refused meanwhile.
#[gpui::test]
async fn working_rows_without_the_selection_run_a_writes_reload_again(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = six_files_for_menus(cx).await;
    writes_reload_waits(&app, cx).await;
    assert!(
        app.read_with(cx, |app, _| app.working_selected.is_some()),
        "alpha is selected"
    );
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.working_filter
                .update(cx, |input, cx| input.set_value("zeta", window, cx));
            app.filter_working_paths(window, cx);
        })
    });
    filter_lands_as_the_reload_runs(&app, cx);
    assert!(
        app.read_with(cx, |app, _| app.working_selected.is_none()
            && !app.working_paths.pending),
        "the rows landed without alpha's"
    );
    quiet_reads_land(&app, cx);
    crate::path_filter::filters_land(&app, cx);
    assert!(
        !app.read_with(cx, |app, _| app.write_unsettled()),
        "the reload ran again and landed, and menus are offered"
    );
}

/// History's file filter that hides the selected file stops the
/// window's reads (`invalidate_read`), a write's running quiet reload
/// with them, and starts that reload again. Nothing else started it: it
/// waited for the next local change, every menu that follows writes
/// refused meanwhile.
#[gpui::test]
async fn a_file_filter_hiding_the_selection_runs_a_writes_reload_again(cx: &mut TestAppContext) {
    let (fixture, app, cx) = clean_history_for_menus(cx).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_commit(1, window, cx)));
    crate::views::tests::settle(&app, cx).await;
    writes_reload_waits(&app, cx).await;
    assert!(
        app.read_with(cx, |app, _| app.mode == WorkspaceMode::History
            && app.selected_file == Some(0)),
        "the commit's file is highlighted in History"
    );
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.file_filter
                .update(cx, |input, cx| input.set_value("absent", window, cx));
            app.change_file_filter(window, cx);
        })
    });
    filter_lands_as_the_reload_runs(&app, cx);
    assert!(
        app.read_with(cx, |app, _| app.selected_file.is_none()
            && !app.file_paths.pending),
        "the filter landed and hid the file"
    );
    quiet_reads_land(&app, cx);
    assert!(
        !app.read_with(cx, |app, _| app.write_unsettled()),
        "the reload ran again and landed, and menus are offered"
    );
    drop(fixture);
}

/// A read the worker drops unanswered, with no newer read in its place,
/// ends all the same: the window stops loading and starts the quiet
/// reads it held off, a write's reload among them. Left loading, it held
/// that reload off until another read ran, every menu that follows
/// writes refused meanwhile.
#[gpui::test]
async fn a_read_dropped_unanswered_runs_a_writes_reload(cx: &mut TestAppContext) {
    let (fixture, app, cx) = clean_history_for_menus(cx).await;
    writes_reload_waits(&app, cx).await;
    let reader = app.read_with(cx, |app, _| app.worker.hold());
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.automatic.hold_quiet_reads(false);
            app.select_commit(1, window, cx);
        })
    });
    assert!(
        app.read_with(cx, |app, _| app.loading.is_some()
            && !app.automatic.quiet_read_running()),
        "the selection's read waits on the held reader, and the reload waits for it"
    );
    // Dropped unanswered, as a cancel that leaves the read's generation
    // as it was drops it.
    app.read_with(cx, |app, _| app.worker.cancel());
    drop(reader);
    cx.executor().run_until_parked();
    assert!(
        app.read_with(cx, |app, _| app.loading.is_none()),
        "the dropped read ended"
    );
    quiet_reads_land(&app, cx);
    assert!(
        !app.read_with(cx, |app, _| app.write_unsettled()),
        "the reload ran and landed, and menus are offered"
    );
    drop(fixture);
}

/// Shift-F10 in an open right-click menu, on a History commit, a
/// navigator branch or a working row, opens no keyboard's menu beside
/// it: one menu is open at a time, and the right-click menu, the row's
/// already, keeps the keys and stays until Escape returns focus to its
/// list or tree. Drawn inside its row, the menu passed the key on to the
/// list or tree, which opened its cursor row's menu and focused it; the
/// next frame the right-click menu took focus back and the keyboard's
/// menu closed, both drawn for that frame.
#[gpui::test]
async fn shift_f10_in_a_right_click_menu_opens_no_second_menu(cx: &mut TestAppContext) {
    let (fixture, app, cx) = history_window_from(cx, history_script(40, 3)).await;
    cx.simulate_resize(size(px(1480.), px(980.)));
    cx.update(|_, cx| {
        crate::shortcuts::bind_keys(cx);
        crate::native_accessibility::bind_keys(cx);
    });
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    fixture_git(&repository, &["reset", "-q", "--hard"]);
    refreshed(&app, cx).await;
    let branch = app.read_with(cx, |app, _| {
        app.nav_rows
            .iter()
            .position(|row| matches!(row, crate::NavRow::Branch(..)))
            .expect("a branch in the navigator")
    });
    // The navigator's cursor on it, where its keyboard menu would open.
    app.update(cx, |app, _| app.nav_cursor = Some(branch));
    let branch: &'static str = format!("nav-row-{branch}").leak();
    // Whether the navigator's, History's or a file list's keyboard menu
    // opened at all: a test window draws as each key's work settles, so
    // one that closed in the frame after it would be gone by then.
    let opened = std::rc::Rc::new(std::cell::Cell::new(false));
    let _opened = cx.update(|_, cx| {
        let opened = opened.clone();
        cx.observe(&app, move |app, cx| {
            let app = app.read(cx);
            if app.nav_menu.is_some() || app.commit_menu.is_some() || app.file_menu.is_some() {
                opened.set(true);
            }
        })
    });
    let (history, navigator, files) = app.read_with(cx, |app, _| {
        (
            app.focus.clone(),
            app.nav_focus.clone(),
            app.file_focus.clone(),
        )
    });
    let rows = [
        ("history-row-0", "Revert this commit…", history),
        (branch, "Branch actions…", navigator),
        ("working", "Delete untracked file…", files),
    ];
    for (row, item, list) in rows {
        let row = if row == "working" {
            // An untracked file in Changes.
            std::fs::write(repository.join("extra.txt"), "extra\n").unwrap();
            cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
            rows_arrived(&app, cx).await;
            draw(cx);
            let position = position_of(&app, cx, "extra.txt", ChangeArea::Unstaged);
            let row: &'static str = format!("working-row-{position}").leak();
            // Selected, where its keyboard menu would open.
            let bounds = cx.debug_bounds(row).expect(row);
            cx.simulate_click(bounds.center(), Modifiers::default());
            row
        } else {
            row
        };
        let focused = |cx: &mut VisualTestContext| cx.update(|window, _| list.is_focused(window));
        cx.update(|window, cx| list.focus(window, cx));
        next_frame(cx);
        right_click(cx, row);
        assert_eq!(offered(cx, item), Some(true), "{row}: its menu opened");
        assert!(!focused(cx), "{row}: the menu holds focus");
        opened.set(false);
        cx.simulate_keystrokes("shift-f10");
        next_frame(cx);
        assert!(!opened.get(), "{row}: Shift-F10 opened no keyboard's menu");
        assert_eq!(
            offered(cx, item),
            Some(true),
            "{row}: the right-click menu stays"
        );
        assert!(!focused(cx), "{row}: the menu keeps the keys");
        cx.simulate_keystrokes("escape");
        cx.executor().run_until_parked();
        next_frame(cx);
        assert_eq!(offered(cx, item), None, "{row}: Escape closed the menu");
        assert!(focused(cx), "{row}: focus is back on its list or tree");
    }
    drop(fixture);
}

/// A right-click menu, once closed, is let go with its observers, by
/// Escape or by a resize: a write that starts and ends after it builds
/// it again no more. Kept with its row, a closed menu was built again on
/// every write's start and end, and dismissed again on every resize,
/// until its row was right-clicked again or stopped being drawn.
#[gpui::test]
async fn a_closed_right_click_menu_is_let_go(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = six_files(cx).await;
    for closing in ["Escape", "a resize"] {
        right_click(cx, "working-row-4");
        let menu = cx
            .update(|_, cx| crate::native_accessibility::open_pointer_menus(cx))
            .pop()
            .unwrap_or_else(|| panic!("{closing}: the open menu"));
        // How often the menu is built again, held weakly.
        let built = std::rc::Rc::new(std::cell::Cell::new(0));
        let _built = cx.update(|_, cx| {
            let built = built.clone();
            cx.observe(&menu.upgrade().expect("the menu"), move |_, _| {
                built.set(built.get() + 1)
            })
        });
        if closing == "Escape" {
            cx.simulate_keystrokes("escape");
        } else {
            let viewport = cx.update(|window, _| window.viewport_size());
            cx.simulate_resize(size(viewport.width - px(40.), viewport.height - px(40.)));
        }
        cx.executor().run_until_parked();
        next_frame(cx);
        assert_eq!(
            offered(cx, "Delete untracked file…"),
            None,
            "{closing}: closed"
        );
        assert!(
            menu.upgrade().is_none(),
            "{closing}: the closed menu is let go"
        );
        built.set(0);
        let held = held_write(&app, cx);
        next_frame(cx);
        release(&app, held, cx).await;
        next_frame(cx);
        assert_eq!(
            built.get(),
            0,
            "{closing}: a write after it builds the closed menu again no more"
        );
        assert!(
            cx.update(|_, cx| crate::native_accessibility::open_pointer_menus(cx))
                .is_empty(),
            "{closing}: no menu is recorded open"
        );
    }
}

/// The Settings page's identity fields and actions wait for a write's
/// busy look too: they refuse at once, the fields read-only, and dim,
/// with Save reading "Working…", only once the write has run 200 ms. The
/// page, a view of its own, is drawn again when the look shows.
#[gpui::test]
async fn settings_identity_dims_only_once_a_write_looks_busy(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, history_script(4, 1)).await;
    cx.simulate_resize(size(px(1480.), px(980.)));
    // The page is a view of its own, drawn again only when what it shows
    // changes.
    crate::workspace::refusals::forget();
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.show_settings(window, cx);
            app.identity_name_for_test()
                .update(cx, |input, cx| input.set_value("Another Name", window, cx));
        })
    });
    draw(cx);
    let controls = [
        "settings-field-Name",
        "settings-field-Email",
        "save-repository-identity",
        "settings-manage-profiles",
    ];
    let states = |announced, dimmed| {
        controls
            .iter()
            .map(|key| (*key, Some(Refusal { announced, dimmed })))
            .collect::<Vec<_>>()
    };
    assert_eq!(refusals_of(&controls), states(false, false), "at rest");
    let held = held_write(&app, cx);
    assert_eq!(
        refusals_of(&controls),
        states(true, false),
        "the write starts"
    );
    cx.executor()
        .advance_clock(crate::workspace::BUSY_LOOK_DELAY);
    cx.executor().run_until_parked();
    next_frame(cx);
    assert_eq!(
        refusals_of(&controls),
        states(true, true),
        "once the write looks busy"
    );
    release(&app, held, cx).await;
}

/// After gamma's Stage moves its row, epsilon's row takes its place under
/// the pointer, which has not moved: epsilon's Stage draws no hover fill
/// and no tooltip shows there, as while the person never moved to it.
/// Nor does any control's that was under the pointer: the pressed one's
/// "Stage gamma.txt", requested before the rows moved, whether the press
/// came at once, while that tooltip waited out its delay or while it
/// showed, once appeared over epsilon's row about a second after the
/// press and stayed until the pointer moved; and gamma's own control in
/// Staged, which starts its flight under the pointer, said "Staged".
/// Once the pointer has moved, 6 px from where it rested, epsilon's Stage
/// lights up and its own tooltip shows. A pointer that leaves for Fetch before the rows land
/// is not still: Fetch's tooltip shows there, where hiding the window's
/// tooltip as the rows landed once cancelled it for good.
#[gpui::test]
async fn a_still_pointer_lights_nothing_the_rows_moved_under_it(cx: &mut TestAppContext) {
    // How long the pointer rests on gamma's Stage before pressing it:
    // not at all, less than the tooltip's 500 ms delay, and past it; and
    // whether it then leaves the list for Fetch before the rows land.
    for (rest, leaves) in [
        (None, false),
        (Some(300), false),
        (Some(600), false),
        (None, true),
    ] {
        let (_fixture, app, cx) = six_files(cx).await;
        let (_, palette) = crate::appearance::test_palettes().remove(0);
        cx.update(|window, cx| palette.apply(palette.is_light(), Some(window), cx));
        // Tall enough that every row is in view.
        cx.simulate_resize(size(px(1480.), px(1300.)));
        draw(cx);
        let repository = app.read_with(cx, |app, _| app.path.clone());
        let tooltip = |name: &str, area: ChangeArea| -> &'static str {
            format!(
                "{}/tooltip/rest",
                workspace::confirmations::file(&repository, Path::new(name), area).control()
            )
            .leak()
        };
        let (gamma, epsilon) = (
            tooltip("gamma.txt", ChangeArea::Unstaged),
            tooltip("epsilon.txt", ChangeArea::Unstaged),
        );
        // Every tooltip, whatever its control: the kit's rounded popup
        // on the popover fill, at whatever opacity its fade has reached,
        // apart from what rests on that fill before the press (the
        // fields; a row, which may take the same fill, is square).
        let popover: Hsla = cx.read(|cx| *gpui_kit::component::Theme::global(cx).tokens.popover);
        let popups = |cx: &mut VisualTestContext| -> Vec<Bounds<ScaledPixels>> {
            cx.update(|window, _| {
                window
                    .painted_quads()
                    .into_iter()
                    .filter(|quad| {
                        quad.corner_radii.top_left > ScaledPixels(0.)
                            && quad.background.as_solid().is_some_and(|fill| {
                                fill.a > 0.
                                    && Hsla {
                                        a: popover.a,
                                        ..fill
                                    } == popover
                            })
                    })
                    .map(|quad| quad.bounds)
                    .collect()
            })
        };
        let resting = popups(cx);
        let tooltips = |cx: &mut VisualTestContext| {
            popups(cx)
                .into_iter()
                .filter(|popup| !resting.contains(popup))
                .count()
        };
        let fills = |cx: &mut VisualTestContext| {
            let control = cx.debug_bounds("working-stage-6").expect("row 6's Stage");
            crate::appearance::painted_button(cx, control).0
        };
        // [Staged 2, alpha, beta, Unstaged 4, delta, epsilon, gamma, zeta]
        assert_eq!(position_of(&app, cx, "gamma.txt", ChangeArea::Unstaged), 6);
        let pointer = cx.debug_bounds("working-stage-6").unwrap().center();
        if let Some(rest) = rest {
            cx.simulate_mouse_move(pointer, None, Modifiers::default());
            draw(cx);
            advance(cx, rest);
            let showing = rest > 500;
            assert_eq!(
                (cx.debug_bounds(gamma).is_some(), tooltips(cx)),
                (showing, usize::from(showing)),
                "{rest} ms on gamma's Stage"
            );
        }
        if leaves {
            let fetch = cx.debug_bounds("fetch").expect("Fetch").center();
            cx.simulate_click(pointer, Modifiers::default());
            cx.simulate_mouse_move(fetch, None, Modifiers::default());
            draw(cx);
            let write = app
                .update(cx, |app, _| app.operation_task.take())
                .expect("the write");
            write.await;
            rows_arrived(&app, cx).await;
            advance(cx, ROW_TRAVEL.as_millis() as u64);
            advance(cx, 500);
            assert_eq!(tooltips(cx), 1, "Fetch's tooltip under the pointer");
            continue;
        }
        toggle(&app, cx, 6).await;
        advance(cx, ROW_TRAVEL.as_millis() as u64);
        assert_eq!(flying(&app, cx), None);
        // [Staged 3, alpha, beta, gamma, Unstaged 3, delta, epsilon, zeta]
        assert_eq!(
            position_of(&app, cx, "epsilon.txt", ChangeArea::Unstaged),
            6
        );
        assert!(
            cx.debug_bounds("working-stage-6")
                .unwrap()
                .contains(&pointer)
        );
        assert_eq!(fills(cx), [], "{rest:?}: no hover under the still pointer");
        for after in [400, 800, 1200, 1600] {
            advance(cx, 400);
            assert_eq!(tooltips(cx), 0, "{rest:?}: no tooltip {after} ms on");
        }

        cx.simulate_mouse_move(pointer + point(px(6.), px(0.)), None, Modifiers::default());
        draw(cx);
        assert_eq!(
            fills(cx).len(),
            1,
            "{rest:?}: the moved pointer lights it up"
        );
        advance(cx, 1000);
        assert_eq!(
            (cx.debug_bounds(epsilon).is_some(), tooltips(cx)),
            (true, 1),
            "{rest:?}: and shows its own tooltip"
        );
    }
}

/// Under reduced motion the row is in its slot in the first frame the
/// new rows draw, and nothing departs or flies.
#[gpui::test]
async fn reduced_motion_shows_the_final_place_at_once(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working(cx, true).await;
    toggle(&app, cx, 4).await;
    app.read_with(cx, |app, _| {
        assert!(matches!(app.working_travel, RowTravel::Idle));
    });
    draw(cx);
    let beta = row(cx, 2);
    assert_slot(
        "the first frame",
        row(cx, 3),
        Bounds::new(point(beta.left(), beta.bottom()), beta.size),
    );
}

/// A Stage that fails leaves its row where it was and nothing waiting: a
/// later refresh that finds the file staged from outside the app moves
/// the row at once, since only the user's own Stage or Unstage travels.
#[gpui::test]
async fn only_a_finished_stage_moves_a_row(cx: &mut TestAppContext) {
    let (fixture, app, cx) = working(cx, false).await;
    let root = fixture.path().join("narrow");
    let lock = root.join(".git").join("index.lock");
    std::fs::write(&lock, "").unwrap();
    toggle(&app, cx, 4).await;
    app.read_with(cx, |app, _| {
        assert!(app.operation_error.is_some() || app.error.is_some());
        assert!(matches!(app.working_travel, RowTravel::Idle));
    });
    assert_eq!(
        app.read_with(cx, |app, _| app.working_paths.staged_count),
        2
    );
    std::fs::remove_file(&lock).unwrap();
    fixture_git(&root, &["add", "notes.txt"]);
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    rows_arrived(&app, cx).await;
    assert_eq!(
        app.read_with(cx, |app, _| app.working_paths.staged_count),
        3
    );
    assert_eq!(flying(&app, cx), None);
    draw(cx);
    let beta = row(cx, 2);
    assert_slot(
        "after the refresh",
        row(cx, 3),
        Bounds::new(point(beta.left(), beta.bottom()), beta.size),
    );
}
