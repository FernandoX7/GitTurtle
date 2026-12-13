use super::super::*;
use super::helpers::*;
use crate::native_accessibility::menu_tests::cursor_among;
use crate::views::tests::draw;
use crate::views::tests::fixture_git;
use crate::views::tests::history_script;
use crate::views::tests::history_window_from;
use core::prelude::v1::test;

/// Deletes `name` outside the app and lets the quiet refresh after it
/// take its row away.
fn delete_outside(app: &Entity<GitTurtle>, cx: &mut VisualTestContext, name: &str) {
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let rows = app.read_with(cx, |app, _| app.working_rows.len());
    std::fs::remove_file(repository.join(name)).unwrap();
    quietly_refreshed(app, cx);
    cx.executor().run_until_parked();
    next_frame(cx);
    assert_eq!(
        app.read_with(cx, |app, _| app.working_rows.len()),
        rows - 1,
        "{name}'s row went"
    );
}

/// A working row's menu, opened as `opening` opens it, belongs to its
/// file: a quiet refresh that takes an earlier file's row away, as one
/// deleted outside the app, leaves it open on its own row, drawn beside
/// the row where it now stands, and its Ignore… acts on its file. Kept
/// by the row's place among the rows, a right-click's menu passed to the
/// row after its own, and a keyboard's stayed where it opened, beside
/// whichever row moved there.
async fn a_row_menu_stays_on_its_row_as_an_earlier_row_goes(
    cx: &mut TestAppContext,
    opening: Opening,
) {
    let (_fixture, app, cx) = six_files_for_menus(cx).await;
    let list = app.read_with(cx, |app, _| app.file_focus.clone());
    let focused = |cx: &mut VisualTestContext| cx.update(|window, _| list.is_focused(window));
    // gamma's menu, then delta, before it, deleted outside the app.
    let (row, item) = open_row_menu(&app, cx, "gamma.txt", opening);
    assert!(!focused(cx), "{opening:?}: gamma's menu holds focus");
    delete_outside(&app, cx, "delta.txt");
    let selector: &'static str = format!(
        "working-row-{}",
        position_of(&app, cx, "gamma.txt", ChangeArea::Unstaged)
    )
    .leak();
    let moved = cx.debug_bounds(selector).expect(selector);
    assert!(
        (row.top() - moved.size.height - moved.top()).abs() < px(0.5),
        "{opening:?}: gamma's row {moved:?} took delta's place above {row:?}"
    );
    let drawn = cx
        .debug_bounds(IGNORE_ITEM)
        .unwrap_or_else(|| panic!("{opening:?}: gamma's menu stayed open"));
    assert!(!focused(cx), "{opening:?}: gamma's menu keeps focus");
    let (before, after) = (item.origin - row.origin, drawn.origin - moved.origin);
    assert!(
        (before.x - after.x).abs() < px(0.5) && (before.y - after.y).abs() < px(0.5),
        "{opening:?}: gamma's menu {drawn:?} beside its row {moved:?} as it opened, \
         {item:?} beside {row:?}"
    );
    // Its Ignore… acts on gamma, whose form opens once Ignore…'s review
    // of the file lands.
    cx.simulate_click(drawn.center(), Modifiers::default());
    cx.executor().run_until_parked();
    crate::ignore::tests::ignore_lands(&app, cx);
    let selected = crate::native_accessibility::written::get("ignore-selected-path")
        .and_then(|written| written.node.value().map(str::to_owned));
    assert_eq!(
        selected.as_deref(),
        Some("Selected untracked file: gamma.txt"),
        "{opening:?}: Ignore… in gamma's menu"
    );
}

/// A working row's menu, opened as `opening` opens it, closes with its
/// row when a quiet refresh takes the row away, as after its file is
/// deleted outside the app, and focus returns to the list, whose keys
/// reach it again. Kept by the row's place among the rows, a
/// right-click's menu passed to the row after its own, and a keyboard's
/// stayed open where it opened, each still offering to act on the file
/// that had gone.
async fn a_row_menu_closes_with_its_row(cx: &mut TestAppContext, opening: Opening) {
    let (_fixture, app, cx) = six_files_for_menus(cx).await;
    let list = app.read_with(cx, |app, _| app.file_focus.clone());
    let focused = |cx: &mut VisualTestContext| cx.update(|window, _| list.is_focused(window));
    let beta = app.read_with(cx, |app, _| match app.actionable_working_rows()[2] {
        workspace::WorkingRow::File(index, area) => (index, area),
        _ => panic!("beta's row"),
    });
    // epsilon's menu, on the row before gamma's, then epsilon deleted
    // outside the app.
    open_row_menu(&app, cx, "epsilon.txt", opening);
    assert!(!focused(cx), "{opening:?}: epsilon's menu holds focus");
    delete_outside(&app, cx, "epsilon.txt");
    assert_eq!(
        offered(cx, "Ignore…"),
        None,
        "{opening:?}: epsilon's menu closed with its row"
    );
    assert!(
        app.read_with(cx, |app, _| app.file_menu.is_none()),
        "{opening:?}: no keyboard's menu is open"
    );
    assert!(focused(cx), "{opening:?}: focus is back on the list");
    // A right-click selects nothing, so the cursor stays on alpha, which
    // Down leaves for beta. A keyboard's menu opened on epsilon's row,
    // the cursor's, and the cursor goes to gamma, which took its place,
    // and Down on to zeta: it once restarted at the top, so Down reached
    // beta.
    let next = match opening {
        Opening::RightClick => beta,
        Opening::Keyboard => {
            let zeta = position_of(&app, cx, "zeta.txt", ChangeArea::Unstaged);
            app.read_with(cx, |app, _| match app.actionable_working_rows()[zeta] {
                workspace::WorkingRow::File(index, area) => (index, area),
                _ => panic!("zeta's row"),
            })
        }
    };
    cx.simulate_keystrokes("down");
    next_frame(cx);
    assert_eq!(
        app.read_with(cx, |app, _| app.working_selected),
        Some(next),
        "{opening:?}: Down reached the list"
    );
}

#[gpui::test]
async fn a_right_click_menu_stays_on_its_row_as_an_earlier_row_goes(cx: &mut TestAppContext) {
    a_row_menu_stays_on_its_row_as_an_earlier_row_goes(cx, Opening::RightClick).await;
}

#[gpui::test]
async fn a_keyboard_menu_stays_on_its_row_as_an_earlier_row_goes(cx: &mut TestAppContext) {
    a_row_menu_stays_on_its_row_as_an_earlier_row_goes(cx, Opening::Keyboard).await;
}

#[gpui::test]
async fn a_right_click_menu_closes_with_its_row(cx: &mut TestAppContext) {
    a_row_menu_closes_with_its_row(cx, Opening::RightClick).await;
}

#[gpui::test]
async fn a_keyboard_menu_closes_with_its_row(cx: &mut TestAppContext) {
    a_row_menu_closes_with_its_row(cx, Opening::Keyboard).await;
}

/// A working row's menu, opened as `opening` opens it on an untracked
/// file, is built again when the file is added and edited outside the
/// app: its row stays, and its items act on the file as it now is,
/// Ignore… unavailable for a tracked file and Discard changes… in place
/// of Delete untracked file…. Built as it opened, it still offered to
/// ignore the file and to delete it, which the delete then refused.
async fn a_row_menu_follows_its_files_status(cx: &mut TestAppContext, opening: Opening) {
    let (_fixture, app, cx) = six_files_for_menus(cx).await;
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    open_row_menu(&app, cx, "gamma.txt", opening);
    assert_eq!(
        offered(cx, "Delete untracked file…"),
        Some(true),
        "{opening:?}"
    );
    // Earlier quiet reads land first, so none reads this two-step
    // change half made (`a_right_click_working_menu_is_built_once_per_change`).
    quiet_reads_land(&app, cx);
    fixture_git(&repository, &["add", "gamma.txt"]);
    std::fs::write(repository.join("gamma.txt"), "gamma\nedited\n").unwrap();
    quietly_refreshed(&app, cx);
    cx.executor().run_until_parked();
    next_frame(cx);
    assert_eq!(
        offered(cx, "Discard changes…"),
        Some(true),
        "{opening:?}: gamma's menu offers to discard its edit"
    );
    assert_eq!(offered(cx, "Delete untracked file…"), None, "{opening:?}");
    assert!(
        cx.debug_bounds("menu-item: Ignore…, untracked files only · MenuItem disabled")
            .is_some(),
        "{opening:?}: Ignore… is unavailable for a tracked file"
    );
}

#[gpui::test]
async fn a_right_click_menu_follows_its_files_status(cx: &mut TestAppContext) {
    a_row_menu_follows_its_files_status(cx, Opening::RightClick).await;
}

#[gpui::test]
async fn a_keyboard_menu_follows_its_files_status(cx: &mut TestAppContext) {
    a_row_menu_follows_its_files_status(cx, Opening::Keyboard).await;
}

/// A working row's menu, opened as `opening` opens it at 18 pt in a
/// 461 px window, where the row has no room for its Stage control and
/// the menu leads with Stage: after a quiet refresh takes an earlier
/// row away, its Stage departs from gamma's row where it now stands.
/// Holding the row's place from when it opened, it departed from zeta's.
async fn a_row_menus_stage_departs_from_its_row(cx: &mut TestAppContext, opening: Opening) {
    let (_fixture, app, cx) = six_files_for_menus(cx).await;
    cx.update(|window, cx| crate::appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(461.), px(1300.)));
    draw(cx);
    // gamma in view and selected, which the refresh keeps in view.
    let gamma = position_of(&app, cx, "gamma.txt", ChangeArea::Unstaged);
    app.update(cx, |app, _| {
        app.working_scroll
            .scroll_to_item(gamma, ScrollStrategy::Center)
    });
    next_frame(cx);
    let row = cx
        .debug_bounds(format!("working-row-{gamma}").leak())
        .expect("gamma's row in view");
    cx.simulate_click(row.center(), Modifiers::default());
    next_frame(cx);
    open_row_menu(&app, cx, "gamma.txt", opening);
    delete_outside(&app, cx, "delta.txt");
    let selector: &'static str = format!(
        "working-row-{}",
        position_of(&app, cx, "gamma.txt", ChangeArea::Unstaged)
    )
    .leak();
    let row = cx.debug_bounds(selector).expect(selector);
    let stage = cx
        .debug_bounds("menu-item: Stage · MenuItem")
        .unwrap_or_else(|| panic!("{opening:?}: the menu leads with Stage"));
    // The write held, so its rows cannot land and start the flight
    // before the departure is read: a quick one, on its own thread, once
    // did within the click's run until parked.
    let write = app.update(cx, |app, _| app.operations.hold());
    cx.simulate_click(stage.center(), Modifiers::default());
    let departed = app.read_with(cx, |app, _| match &app.working_travel {
        RowTravel::Departed(departure) => Some((departure.path.clone(), departure.top)),
        _ => None,
    });
    let Some((path, top)) = departed else {
        panic!("{opening:?}: gamma's row departed");
    };
    assert_eq!(path, Path::new("gamma.txt"), "{opening:?}");
    assert!(
        (top - row.top()).abs() < px(0.5),
        "{opening:?}: from gamma's row at {row:?}, not {top:?}"
    );
    release(&app, write, cx).await;
    crate::views::tests::settle(&app, cx).await;
    cx.update(|window, cx| crate::appearance::apply_text_sizes(13, 12, window, cx));
}

#[gpui::test]
async fn a_right_click_menus_stage_departs_from_its_row(cx: &mut TestAppContext) {
    a_row_menus_stage_departs_from_its_row(cx, Opening::RightClick).await;
}

#[gpui::test]
async fn a_keyboard_menus_stage_departs_from_its_row(cx: &mut TestAppContext) {
    a_row_menus_stage_departs_from_its_row(cx, Opening::Keyboard).await;
}

/// A working row's menu, opened as `opening` opens it, closes when its
/// row leaves the part of the list drawn, as when the list scrolls past
/// it, and focus returns to the list. A right-click's menu went with its
/// row, no longer drawn, while a keyboard's stayed, pinned to the
/// list's edge. (A refresh keeps the cursor row, a keyboard menu's row,
/// in view, so files arriving above it scroll the list rather than
/// push the row out.)
async fn a_row_menu_closes_as_its_row_leaves_the_list(cx: &mut TestAppContext, opening: Opening) {
    let (_fixture, app, cx) = six_files(cx).await;
    cx.update(|_, cx| {
        crate::shortcuts::bind_keys(cx);
        crate::native_accessibility::bind_keys(cx);
    });
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let list = app.read_with(cx, |app, _| app.file_focus.clone());
    let focused = |cx: &mut VisualTestContext| cx.update(|window, _| list.is_focused(window));
    // Eight more files after gamma, so that the list scrolls.
    for n in 1..=8 {
        std::fs::write(repository.join(format!("m{n}.txt")), "more\n").unwrap();
    }
    quietly_refreshed(&app, cx);
    open_row_menu(&app, cx, "delta.txt", opening);
    let last = app.read_with(cx, |app, _| app.working_rows.len() - 1);
    app.update(cx, |app, _| {
        app.working_scroll.scroll_to_item(last, ScrollStrategy::Top)
    });
    next_frame(cx);
    cx.executor().run_until_parked();
    next_frame(cx);
    let delta: &'static str = format!(
        "working-row-{}",
        position_of(&app, cx, "delta.txt", ChangeArea::Unstaged)
    )
    .leak();
    assert!(
        cx.debug_bounds(delta).is_none(),
        "{opening:?}: delta's row left the part of the list drawn"
    );
    assert_eq!(
        offered(cx, "Ignore…"),
        None,
        "{opening:?}: delta's menu closed"
    );
    assert!(
        app.read_with(cx, |app, _| app.file_menu.is_none()),
        "{opening:?}: no keyboard's menu is open"
    );
    assert!(focused(cx), "{opening:?}: focus is back on the list");
}

#[gpui::test]
async fn a_right_click_menu_closes_as_its_row_leaves_the_list(cx: &mut TestAppContext) {
    a_row_menu_closes_as_its_row_leaves_the_list(cx, Opening::RightClick).await;
}

#[gpui::test]
async fn a_keyboard_menu_closes_as_its_row_leaves_the_list(cx: &mut TestAppContext) {
    a_row_menu_closes_as_its_row_leaves_the_list(cx, Opening::Keyboard).await;
}

/// A working row's menu, opened as `opening` opens it on the cursor's
/// row, closes as a file deleted outside the app takes that row away,
/// and the cursor goes to the row that took its place, or to the one
/// before where the row was the last, focus back on the list. It once
/// restarted at the top, so Down selected the second row.
async fn the_cursor_goes_to_its_neighbour_as_its_row_goes_under_its_menu(
    cx: &mut TestAppContext,
    opening: Opening,
) {
    let (_fixture, app, cx) = six_files_for_menus(cx).await;
    let list = app.read_with(cx, |app, _| app.file_focus.clone());
    let selected = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| {
            let (index, area) = app.working_selected?;
            let status = app.work_status.as_ref()?;
            Some((
                status.entries[index].path.to_string_lossy().into_owned(),
                area,
            ))
        })
    };
    // Unstaged: delta, epsilon, gamma, zeta. Zeta is the last row; then
    // gamma follows epsilon.
    for (name, neighbour) in [("zeta.txt", "gamma.txt"), ("epsilon.txt", "gamma.txt")] {
        let row: &'static str = format!(
            "working-row-{}",
            position_of(&app, cx, name, ChangeArea::Unstaged)
        )
        .leak();
        let bounds = cx.debug_bounds(row).expect(row);
        cx.simulate_click(bounds.center(), Modifiers::default());
        next_frame(cx);
        let at = format!("{opening:?} on {name}");
        assert_eq!(
            selected(cx),
            Some((name.to_owned(), ChangeArea::Unstaged)),
            "{at}: the cursor's row"
        );
        open_row_menu(&app, cx, name, opening);
        delete_outside(&app, cx, name);
        next_frame(cx);
        assert_eq!(offered(cx, "Ignore…"), None, "{at}: the menu closed");
        assert_eq!(
            selected(cx),
            Some((neighbour.to_owned(), ChangeArea::Unstaged)),
            "{at}: the cursor on its neighbour, not the top"
        );
        assert!(
            cx.update(|window, _| list.is_focused(window)),
            "{at}: focus back on the list"
        );
    }
}

/// Delta, epsilon and zeta selected with Command- or Control-clicks, the
/// cursor on zeta, and zeta deleted outside the app: delta and epsilon
/// stay selected, so Stage selected acts on them, and only the cursor
/// moves, to gamma, the row before. Chosen as a click chooses, gamma
/// replaced the selection, and Stage selected acted on a file nobody
/// picked.
#[gpui::test]
async fn a_multiselection_survives_its_cursor_rows_departure(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = six_files_for_menus(cx).await;
    let click = |cx: &mut VisualTestContext, name: &str, modifiers: Modifiers| {
        let position = position_of(&app, cx, name, ChangeArea::Unstaged);
        let selector: &'static str = format!("working-row-{position}").leak();
        let row = cx.debug_bounds(selector).expect(selector);
        cx.simulate_click(row.center(), modifiers);
        cx.executor().run_until_parked();
        next_frame(cx);
    };
    let selection = |cx: &mut VisualTestContext| {
        let paths = app.read_with(cx, |app, _| app.working_copy_paths());
        let mut paths: Vec<String> = paths
            .as_deref()
            .unwrap_or("")
            .lines()
            .map(str::to_owned)
            .collect();
        paths.sort_unstable();
        paths
    };
    let cursor = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| {
            let (index, _) = app.working_selected?;
            let status = app.work_status.as_ref()?;
            Some(status.entries[index].path.to_string_lossy().into_owned())
        })
    };
    let secondary = cx.read(Modifiers::secondary_key);
    click(cx, "delta.txt", Modifiers::default());
    click(cx, "epsilon.txt", secondary);
    click(cx, "zeta.txt", secondary);
    assert_eq!(selection(cx), ["delta.txt", "epsilon.txt", "zeta.txt"]);
    assert_eq!(cursor(cx).as_deref(), Some("zeta.txt"));
    delete_outside(&app, cx, "zeta.txt");
    next_frame(cx);
    assert_eq!(
        selection(cx),
        ["delta.txt", "epsilon.txt"],
        "the files picked stay selected"
    );
    assert_eq!(
        cursor(cx).as_deref(),
        Some("gamma.txt"),
        "the cursor on zeta's neighbour"
    );
}

/// The cursor's file deleted outside the app while focus is in the
/// commit title, not the list: nothing is selected in its place, focus
/// stays in the title, and no preview is read for a neighbour. The
/// neighbour is the person's place in the list, kept only while they
/// are in it.
#[gpui::test]
async fn no_neighbour_is_chosen_while_the_list_lacks_focus(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = six_files_for_menus(cx).await;
    let position = position_of(&app, cx, "zeta.txt", ChangeArea::Unstaged);
    let selector: &'static str = format!("working-row-{position}").leak();
    let row = cx.debug_bounds(selector).expect(selector);
    cx.simulate_click(row.center(), Modifiers::default());
    cx.executor().run_until_parked();
    next_frame(cx);
    assert!(
        app.read_with(cx, |app, _| app.working_selected.is_some()),
        "zeta is the cursor's row"
    );
    let title = app.read_with(cx, |app, cx| app.commit_title.read(cx).focus_handle(cx));
    cx.update(|window, cx| window.focus(&title, cx));
    next_frame(cx);
    let previews = app.read_with(cx, |app, _| app.worker.working_previews());
    delete_outside(&app, cx, "zeta.txt");
    next_frame(cx);
    assert_eq!(
        app.read_with(cx, |app, _| app.working_selected),
        None,
        "nothing is selected in zeta's place"
    );
    assert!(
        cx.update(|window, _| title.is_focused(window)),
        "focus stays in the commit title"
    );
    assert_eq!(
        app.read_with(cx, |app, _| app.worker.working_previews()),
        previews,
        "no preview is read for a neighbour"
    );
}

/// The neighbour stays in the cursor's group. Beta, the last staged
/// file, taken out of the index and the folder outside the app, leaves
/// the cursor on alpha, the staged row before it, not on delta below the
/// Unstaged heading; alpha then taken the same way, the Staged group
/// empty, leaves it on delta, the first row of the group that followed.
#[gpui::test]
async fn the_neighbour_stays_in_the_cursors_group(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = six_files_for_menus(cx).await;
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let cursor = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| {
            let (index, area) = app.working_selected?;
            let status = app.work_status.as_ref()?;
            Some((
                status.entries[index].path.to_string_lossy().into_owned(),
                area,
            ))
        })
    };
    let position = position_of(&app, cx, "beta.txt", ChangeArea::Staged);
    let selector: &'static str = format!("working-row-{position}").leak();
    let row = cx.debug_bounds(selector).expect(selector);
    cx.simulate_click(row.center(), Modifiers::default());
    cx.executor().run_until_parked();
    next_frame(cx);
    assert_eq!(
        cursor(cx),
        Some(("beta.txt".to_owned(), ChangeArea::Staged)),
        "beta is the cursor's row"
    );
    for (gone, neighbour, area, why) in [
        (
            "beta.txt",
            "alpha.txt",
            ChangeArea::Staged,
            "the staged row before beta's",
        ),
        (
            "alpha.txt",
            "delta.txt",
            ChangeArea::Unstaged,
            "Staged empty, the first row of the group that followed",
        ),
    ] {
        fixture_git(&repository, &["rm", "-q", "-f", gone]);
        quietly_refreshed(&app, cx);
        cx.executor().run_until_parked();
        next_frame(cx);
        assert_eq!(
            cursor(cx),
            Some((neighbour.to_owned(), area)),
            "{gone} gone: {why}"
        );
    }
}

#[gpui::test]
async fn the_cursor_goes_to_its_neighbour_as_its_row_goes_under_a_right_click(
    cx: &mut TestAppContext,
) {
    the_cursor_goes_to_its_neighbour_as_its_row_goes_under_its_menu(cx, Opening::RightClick).await;
}

#[gpui::test]
async fn the_cursor_goes_to_its_neighbour_as_its_row_goes_under_a_keyboard_menu(
    cx: &mut TestAppContext,
) {
    the_cursor_goes_to_its_neighbour_as_its_row_goes_under_its_menu(cx, Opening::Keyboard).await;
}

/// A keyboard's menu on `sub/`, an untracked repository beside `sub`, a
/// tracked file whose deletion is staged, stays `sub/`'s through a quiet
/// refresh that moves both rows, which `Path` holds equal. Git lists
/// the repository only once `sub` has left the index, so the two rows
/// are in different groups; this keeps them apart through a refresh,
/// and `same_path_tells_sub_from_sub_slash` the comparison itself.
#[gpui::test]
async fn a_keyboard_menu_tells_sub_from_sub_slash(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = six_files_for_menus(cx).await;
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    std::fs::write(repository.join("sub"), "sub\n").unwrap();
    fixture_git(&repository, &["add", "sub"]);
    fixture_git(
        &repository,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "--quiet",
            "-m",
            "sub",
            "--",
            "sub",
        ],
    );
    fixture_git(&repository, &["rm", "--quiet", "sub"]);
    fixture_git(&repository, &["init", "--quiet", "sub"]);
    std::fs::write(repository.join("sub/inner.txt"), "inner\n").unwrap();
    quietly_refreshed(&app, cx);
    let (sub, slash) = (
        position_of(&app, cx, "sub", ChangeArea::Staged),
        position_of(&app, cx, "sub/", ChangeArea::Unstaged),
    );
    assert!(
        sub < slash,
        "sub in Staged, row {sub}, above sub/ in Unstaged, row {slash}"
    );
    let (row, item) = open_row_menu(&app, cx, "sub/", Opening::Keyboard);
    assert_eq!(
        offered(cx, "Delete untracked folder…, remove outside this app"),
        Some(false)
    );
    delete_outside(&app, cx, "delta.txt");
    let selector: &'static str = format!(
        "working-row-{}",
        position_of(&app, cx, "sub/", ChangeArea::Unstaged)
    )
    .leak();
    let moved = cx.debug_bounds(selector).expect(selector);
    assert_eq!(
        offered(cx, "Delete untracked folder…, remove outside this app"),
        Some(false),
        "sub/'s menu, not sub's"
    );
    assert_eq!(
        offered(cx, "Discard changes…"),
        None,
        "sub/'s menu, not sub's"
    );
    let drawn = cx.debug_bounds(IGNORE_ITEM).expect("sub/'s menu");
    let (before, after) = (item.origin - row.origin, drawn.origin - moved.origin);
    assert!(
        (before.y - after.y).abs() < px(0.5),
        "beside sub/'s row {moved:?}: {drawn:?}"
    );
}

/// Shift-F10 on a cursor row that a wheel scrolled out of the list opens
/// its menu beside the row, scrolled back into view the least it needs.
/// It opened pinned to the list's edge, beside no row.
#[gpui::test]
async fn a_keyboard_menu_opens_beside_its_row_in_view(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = six_files(cx).await;
    cx.update(|_, cx| {
        crate::shortcuts::bind_keys(cx);
        crate::native_accessibility::bind_keys(cx);
    });
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    for n in 1..=8 {
        std::fs::write(repository.join(format!("m{n}.txt")), "more\n").unwrap();
    }
    quietly_refreshed(&app, cx);
    let delta = position_of(&app, cx, "delta.txt", ChangeArea::Unstaged);
    let selector: &'static str = format!("working-row-{delta}").leak();
    let row = cx.debug_bounds(selector).expect(selector);
    cx.simulate_click(row.center(), Modifiers::default());
    let list = app.read_with(cx, |app, _| app.file_focus.clone());
    cx.update(|window, cx| list.focus(window, cx));
    let last = app.read_with(cx, |app, _| app.working_rows.len() - 1);
    app.update(cx, |app, _| {
        app.working_scroll.scroll_to_item(last, ScrollStrategy::Top)
    });
    next_frame(cx);
    assert!(cx.debug_bounds(selector).is_none(), "delta scrolled away");
    cx.simulate_keystrokes("shift-f10");
    cx.executor().run_until_parked();
    next_frame(cx);
    next_frame(cx);
    let row = cx.debug_bounds(selector).expect("delta's row in view");
    let item = cx.debug_bounds(IGNORE_ITEM).expect("delta's menu open");
    assert!(
        item.top() >= row.bottom() && item.top() < row.bottom() + row.size.height,
        "delta's menu {item:?} below its row {row:?}"
    );
}

/// A working row's menu, opened as `opening` opens it, built again for
/// its file's new status, as after gamma is added and edited outside the
/// app, is built from that status when a write starts and ends too: a
/// right-click's write rebuild used the builder the menu opened with,
/// and a keyboard's the file as the menu opened, which both brought back
/// Delete untracked file… for a tracked file.
async fn a_rebuilt_row_menu_follows_writes_with_its_new_items(
    cx: &mut TestAppContext,
    opening: Opening,
) {
    let (_fixture, app, cx) = six_files_for_menus(cx).await;
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    open_row_menu(&app, cx, "gamma.txt", opening);
    // Earlier quiet reads land first, so none reads this two-step
    // change half made (`a_right_click_working_menu_is_built_once_per_change`).
    quiet_reads_land(&app, cx);
    fixture_git(&repository, &["add", "gamma.txt"]);
    std::fs::write(repository.join("gamma.txt"), "gamma\nedited\n").unwrap();
    quietly_refreshed(&app, cx);
    assert_eq!(
        offered(cx, "Discard changes…"),
        Some(true),
        "{opening:?}: rebuilt for gamma"
    );
    let write = held(
        &app,
        cx,
        gitturtle_core::WriteCommand::Stage {
            paths: vec![PathBuf::from("zeta.txt")],
        },
    );
    next_frame(cx);
    assert_eq!(
        offered(cx, "Discard changes…"),
        Some(false),
        "{opening:?}: unavailable while the write runs"
    );
    assert_eq!(
        offered(cx, "Delete untracked file…"),
        None,
        "{opening:?}: while the write runs"
    );
    release(&app, write, cx).await;
    next_frame(cx);
    assert_eq!(
        offered(cx, "Discard changes…"),
        Some(true),
        "{opening:?}: available once the write ends"
    );
    assert_eq!(
        offered(cx, "Delete untracked file…"),
        None,
        "{opening:?}: once the write ends"
    );
}

#[gpui::test]
async fn a_rebuilt_right_click_menu_follows_writes_with_its_new_items(cx: &mut TestAppContext) {
    a_rebuilt_row_menu_follows_writes_with_its_new_items(cx, Opening::RightClick).await;
}

#[gpui::test]
async fn a_rebuilt_keyboard_menu_follows_writes_with_its_new_items(cx: &mut TestAppContext) {
    a_rebuilt_row_menu_follows_writes_with_its_new_items(cx, Opening::Keyboard).await;
}

/// The items of gamma's menu, by the names each is drawn and announced
/// with: available, refused, or refused with the condition it waits for.
const GAMMA_ITEMS: [&str; 4] = [
    "Ignore…",
    "Ignore…, untracked files only",
    "Delete untracked file…",
    "Discard changes…",
];

/// A working row's menu, opened as `opening` opens it, its keyboard's
/// cursor moved down to Delete untracked file…, keeps the cursor on that
/// item as a Stage of another file starts and ends: while the write
/// refuses every item the cursor stays on Delete untracked file…, which
/// states what it waits for, and once the write's rows land it is on it,
/// able to act. Moved up to Ignore…,
/// which gamma added and edited outside the app can no longer take, it
/// stays on Ignore…, which says why it is unavailable ("Untracked files
/// only"), and Ignore… can act there once gamma is untracked again.
/// Each build once sent a right-click's cursor away and a
/// keyboard's back to Ignore…, so Enter just after the write chose
/// another item than the one the keys had reached; later the refused
/// Ignore… sent it to Discard changes…, where Enter offered to discard
/// gamma's changes.
async fn a_row_menu_keeps_its_cursor_across_a_write(cx: &mut TestAppContext, opening: Opening) {
    let (_fixture, app, cx) = six_files_for_menus(cx).await;
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    open_row_menu(&app, cx, "gamma.txt", opening);
    // A right-click's menu opens with no cursor, a keyboard's with it
    // on Stage, the first of its items.
    cx.simulate_keystrokes(match opening {
        Opening::RightClick => "down down down",
        Opening::Keyboard => "down down",
    });
    next_frame(cx);
    assert_eq!(
        cursor_among(cx, &GAMMA_ITEMS),
        ["Delete untracked file…"],
        "{opening:?}: the keys moved the cursor down"
    );
    let write = held(
        &app,
        cx,
        gitturtle_core::WriteCommand::Stage {
            paths: vec![PathBuf::from("delta.txt")],
        },
    );
    next_frame(cx);
    assert_eq!(
        offered(cx, "Delete untracked file…"),
        Some(false),
        "{opening:?}: refused while the write runs"
    );
    let waiting = crate::native_accessibility::waiting_names::of("Delete untracked file…")
        .expect("Delete untracked file… states what it waits for");
    assert_eq!(
        cursor_among(cx, &[GAMMA_ITEMS.as_slice(), &[waiting.as_str()]].concat()),
        [waiting.as_str()],
        "{opening:?}: the cursor stays on its item while the write refuses it"
    );
    release(&app, write, cx).await;
    next_frame(cx);
    assert_eq!(
        offered(cx, "Delete untracked file…"),
        Some(true),
        "{opening:?}: available once the write ends"
    );
    assert_eq!(
        cursor_among(cx, &GAMMA_ITEMS),
        ["Delete untracked file…"],
        "{opening:?}: the cursor is back on its item once the write ends"
    );

    cx.simulate_keystrokes("up");
    next_frame(cx);
    assert_eq!(
        cursor_among(cx, &GAMMA_ITEMS),
        ["Ignore…"],
        "{opening:?}: Up moved the cursor to Ignore…"
    );
    // Earlier quiet reads land first, so none reads this two-step
    // change half made (`a_right_click_working_menu_is_built_once_per_change`).
    quiet_reads_land(&app, cx);
    fixture_git(&repository, &["add", "gamma.txt"]);
    std::fs::write(repository.join("gamma.txt"), "gamma\nedited\n").unwrap();
    quietly_refreshed(&app, cx);
    assert_eq!(
        offered(cx, "Discard changes…"),
        Some(true),
        "{opening:?}: rebuilt for gamma"
    );
    assert_eq!(
        cursor_among(cx, &GAMMA_ITEMS),
        ["Ignore…, untracked files only"],
        "{opening:?}: Ignore… refused, the cursor stays on it as it says why"
    );
    fixture_git(&repository, &["reset", "-q", "--", "gamma.txt"]);
    quietly_refreshed(&app, cx);
    assert_eq!(
        offered(cx, "Delete untracked file…"),
        Some(true),
        "{opening:?}: rebuilt for gamma untracked again"
    );
    assert_eq!(
        cursor_among(cx, &GAMMA_ITEMS),
        ["Ignore…"],
        "{opening:?}: back on Ignore… once it can act again"
    );
}

#[gpui::test]
async fn a_right_click_row_menu_keeps_its_cursor_across_a_write(cx: &mut TestAppContext) {
    a_row_menu_keeps_its_cursor_across_a_write(cx, Opening::RightClick).await;
}

#[gpui::test]
async fn a_keyboard_row_menu_keeps_its_cursor_across_a_write(cx: &mut TestAppContext) {
    a_row_menu_keeps_its_cursor_across_a_write(cx, Opening::Keyboard).await;
}

/// The items of notes.txt's menu in [`narrow_notes`]: available,
/// refused, or refused with the condition it waits for.
const NOTES_ITEMS: [&str; 4] = [
    "Stage",
    "Ignore…, untracked files only",
    "Discard changes…",
    "Discard changes…, after conflict resolution",
];

/// notes.txt's menu's Stage, drawn available.
const NOTES_STAGE: &str = "menu-item: Stage · MenuItem";

/// Git with `arguments` in `repository` under a fixture identity.
fn committing_git(repository: &Path, arguments: &[&str]) -> std::process::Output {
    crate::views::tests::fixture_git_output(
        repository,
        &[
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
            ][..],
            arguments,
        ]
        .concat(),
    )
}

/// Whether notes.txt in `repository` is unmerged.
fn notes_unmerged(repository: &Path) -> bool {
    let unmerged = committing_git(repository, &["ls-files", "-u", "--", "notes.txt"]);
    unmerged.status.success() && !unmerged.stdout.is_empty()
}

/// Working Changes at 18 pt in a 461 px window, where a row has no room
/// for its Stage control and its menu leads with Stage, with the app's
/// keys bound: notes.txt changed on a side branch and on main, then
/// edited. Returns the repository with the window. The window is active,
/// as the app's is while someone works in it, so focus that leaves an
/// open menu closes it; a test window starts inactive, where a keyboard's
/// menu that a conflicted file's resolution draft took focus from stayed
/// open, unlike the app's.
async fn narrow_notes(
    cx: &mut TestAppContext,
) -> (
    tempfile::TempDir,
    Entity<GitTurtle>,
    &mut VisualTestContext,
    PathBuf,
) {
    let (fixture, app, cx) = history_window_from(cx, history_script(40, 3)).await;
    let repository = fixture.path().join("narrow");
    fixture_git(&repository, &["reset", "--hard", "--quiet"]);
    fixture_git(&repository, &["checkout", "-q", "-b", "side"]);
    std::fs::write(repository.join("notes.txt"), "side\n").unwrap();
    assert!(
        committing_git(&repository, &["commit", "-q", "-am", "side"])
            .status
            .success()
    );
    fixture_git(&repository, &["checkout", "-q", "main"]);
    std::fs::write(repository.join("notes.txt"), "main\n").unwrap();
    assert!(
        committing_git(&repository, &["commit", "-q", "-am", "main"])
            .status
            .success()
    );
    std::fs::write(repository.join("notes.txt"), "edited\n").unwrap();
    cx.update(|window, cx| {
        window.activate_window();
        crate::appearance::apply_text_sizes(18, 12, window, cx);
    });
    cx.simulate_resize(size(px(461.), px(1300.)));
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    rows_arrived(&app, cx).await;
    draw(cx);
    cx.update(|_, cx| {
        crate::shortcuts::bind_keys(cx);
        crate::native_accessibility::bind_keys(cx);
    });
    (fixture, app, cx, repository)
}

/// A working row's menu, opened as `opening` opens it in
/// [`narrow_notes`], its cursor moved to Discard changes…, as a merge
/// outside the app leaves the file conflicted and the item can no
/// longer act. A right-click's menu is built again with the cursor
/// staying on Discard changes…, which says why it is unavailable ("After
/// conflict resolution"), and Enter runs nothing: the file stays
/// conflicted.
/// Moved to the nearest item that could act, the cursor fell to Stage,
/// and Enter ran `git add` on the conflicted file at once, marking it
/// resolved. A keyboard's opening selected the row, so the conflicted
/// file's preview lands with the status and opens its conflict view,
/// which takes no focus, a passive read moving none: the menu stays
/// open, built again as the right-click's is. The view's resolution
/// draft took focus as it opened, and the menu, its focus gone, closed.
async fn a_row_menus_cursor_rests_as_its_file_becomes_conflicted(
    cx: &mut TestAppContext,
    opening: Opening,
) {
    let (_fixture, app, cx, repository) = narrow_notes(cx).await;
    open_row_menu_showing(&app, cx, "notes.txt", opening, NOTES_STAGE);
    // A right-click's menu opens with no cursor, a keyboard's with it on
    // Stage; Down rests on Ignore…, which says why it is unavailable, on
    // the way.
    cx.simulate_keystrokes(match opening {
        Opening::RightClick => "down down down",
        Opening::Keyboard => "down down",
    });
    next_frame(cx);
    assert_eq!(
        cursor_among(cx, &NOTES_ITEMS),
        ["Discard changes…"],
        "{opening:?}: the keys moved the cursor to Discard changes…"
    );

    // Earlier quiet reads land first, so none reads this two-step
    // change half made (`a_right_click_working_menu_is_built_once_per_change`).
    quiet_reads_land(&app, cx);
    fixture_git(&repository, &["checkout", "-q", "--", "notes.txt"]);
    assert!(
        !committing_git(&repository, &["merge", "-q", "side"])
            .status
            .success(),
        "the merge stops on notes.txt"
    );
    quietly_refreshed(&app, cx);
    cx.executor().run_until_parked();
    next_frame(cx);
    // A keyboard's opening selected the row, whose conflict view shows
    // without taking focus; a right-click's selected none.
    assert_eq!(
        conflict_shown(&app, cx),
        match opening {
            Opening::RightClick => None,
            Opening::Keyboard => Some(false),
        },
        "{opening:?}: no resolution draft takes focus"
    );
    assert_eq!(
        offered(cx, "Discard changes…, after conflict resolution"),
        Some(false),
        "{opening:?}: rebuilt for the conflicted file"
    );
    assert_eq!(
        offered(cx, "Stage"),
        Some(true),
        "{opening:?}: Stage offered"
    );
    assert_eq!(
        cursor_among(cx, &NOTES_ITEMS),
        ["Discard changes…, after conflict resolution"],
        "{opening:?}: the cursor stays on Discard changes… as it says why it waits"
    );
    cx.simulate_keystrokes("enter");
    cx.executor().run_until_parked();
    next_frame(cx);
    assert_eq!(
        offered(cx, "Stage"),
        Some(true),
        "{opening:?}: the menu stays open"
    );
    assert!(!writing(&app, cx), "{opening:?}: no write started");
    assert!(
        notes_unmerged(&repository),
        "{opening:?}: notes.txt is still conflicted"
    );
    cx.update(|window, cx| crate::appearance::apply_text_sizes(13, 12, window, cx));
}

#[gpui::test]
async fn a_right_click_menus_cursor_rests_as_its_file_becomes_conflicted(cx: &mut TestAppContext) {
    a_row_menus_cursor_rests_as_its_file_becomes_conflicted(cx, Opening::RightClick).await;
}

#[gpui::test]
async fn a_keyboard_menu_stays_open_as_its_file_becomes_conflicted(cx: &mut TestAppContext) {
    a_row_menus_cursor_rests_as_its_file_becomes_conflicted(cx, Opening::Keyboard).await;
}

/// A Working row's menu opened from the keyboard on a tracked file, as
/// in [`narrow_notes`], keeps Ignore…, which says why it is unavailable
/// ("Untracked files only"), in the keys' order: Down from Stage rests
/// the cursor on it, drawn there on the row named "Ignore…, untracked
/// files only"; Enter there prepares no ignore and leaves the menu open
/// with the cursor on it; the next Down moves on to Discard changes…, Up
/// comes back, Home and End reach Stage and Discard changes…, and Down
/// past the end wraps to Stage. Decided by the coordinator, by the rule
/// to say why something is unavailable: passed over as every disabled
/// item was, Down went from Stage straight to Discard changes…, so a
/// screen reader never reached why Ignore… was unavailable.
#[gpui::test]
async fn a_keyboard_row_menu_rests_on_an_item_that_says_why_it_is_unavailable(
    cx: &mut TestAppContext,
) {
    const IGNORE: &str = "Ignore…, untracked files only";
    let (_fixture, app, cx, _repository) = narrow_notes(cx).await;
    open_row_menu_showing(&app, cx, "notes.txt", Opening::Keyboard, NOTES_STAGE);
    assert_eq!(
        cursor_among(cx, &NOTES_ITEMS),
        ["Stage"],
        "the keyboard's menu opens on Stage"
    );
    cx.simulate_keystrokes("down");
    next_frame(cx);
    assert_eq!(
        cursor_among(cx, &NOTES_ITEMS),
        [IGNORE],
        "Down rests on Ignore…, named with its reason"
    );
    assert_eq!(offered(cx, IGNORE), Some(false), "Ignore… is unavailable");

    cx.simulate_keystrokes("enter");
    cx.executor().run_until_parked();
    next_frame(cx);
    assert!(!writing(&app, cx), "Enter on Ignore… prepares no ignore");
    assert_eq!(offered(cx, "Stage"), Some(true), "the menu stays open");
    assert_eq!(
        cursor_among(cx, &NOTES_ITEMS),
        [IGNORE],
        "the cursor stays on Ignore…"
    );

    let menu_items = [NOTES_ITEMS[0], NOTES_ITEMS[1], NOTES_ITEMS[2], "More"];
    for (key, on) in [
        ("down", "Discard changes…"),
        ("up", IGNORE),
        ("home", "Stage"),
        ("end", "More"),
        ("down", "Stage"),
    ] {
        cx.simulate_keystrokes(key);
        next_frame(cx);
        assert_eq!(cursor_among(cx, &menu_items), [on], "after {key}");
    }
    cx.simulate_keystrokes("escape");
    next_frame(cx);
    cx.update(|window, cx| crate::appearance::apply_text_sizes(13, 12, window, cx));
}

/// Whether `app` shows a conflict view, and if so whether its
/// resolution draft holds focus.
fn conflict_shown(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) -> Option<bool> {
    cx.update(|window, cx| {
        let view = app.read(cx).conflict_view.clone()?;
        Some(view.read(cx).resolution_focused(window, cx))
    })
}

/// A quiet refresh that finds the selected working file conflicted, as
/// a merge outside the app leaves it, opens its conflict view and leaves
/// focus on the list, where the person put it: a passive read moves no
/// focus. The view's resolution draft took focus as the view opened,
/// out of the list. The file chosen again, by a click on its row, opens
/// the view with focus in the draft.
#[gpui::test]
async fn a_quiet_refresh_opens_a_conflict_without_moving_focus(cx: &mut TestAppContext) {
    let (_fixture, app, cx, repository) = narrow_notes(cx).await;
    let selector: &'static str = format!(
        "working-row-{}",
        position_of(&app, cx, "notes.txt", ChangeArea::Unstaged)
    )
    .leak();
    let row = cx.debug_bounds(selector).expect(selector);
    cx.simulate_click(row.center(), Modifiers::default());
    cx.executor().run_until_parked();
    next_frame(cx);
    let list = app.read_with(cx, |app, _| app.file_focus.clone());
    assert!(
        cx.update(|window, _| list.is_focused(window)),
        "the click focuses the list"
    );

    // Earlier quiet reads land first, so none reads this two-step
    // change half made (`a_right_click_working_menu_is_built_once_per_change`).
    quiet_reads_land(&app, cx);
    fixture_git(&repository, &["checkout", "-q", "--", "notes.txt"]);
    assert!(
        !committing_git(&repository, &["merge", "-q", "side"])
            .status
            .success(),
        "the merge stops on notes.txt"
    );
    quietly_refreshed(&app, cx);
    cx.executor().run_until_parked();
    next_frame(cx);
    assert_eq!(
        conflict_shown(&app, cx),
        Some(false),
        "the conflict view shows without taking focus"
    );
    assert!(
        cx.update(|window, _| list.is_focused(window)),
        "focus stays on the list"
    );

    let selector: &'static str = format!(
        "working-row-{}",
        position_of(&app, cx, "notes.txt", ChangeArea::Unstaged)
    )
    .leak();
    let row = cx.debug_bounds(selector).expect(selector);
    cx.simulate_click(row.center(), Modifiers::default());
    for _ in 0..8 {
        if conflict_shown(&app, cx).is_some() {
            break;
        }
        app.read_with(cx, |app, _| app.worker.wait_idle());
        cx.executor().run_until_parked();
    }
    next_frame(cx);
    assert_eq!(
        conflict_shown(&app, cx),
        Some(true),
        "the file chosen again focuses its resolution draft"
    );
    assert!(!writing(&app, cx), "no write started");
    assert!(notes_unmerged(&repository), "notes.txt is still conflicted");
    cx.update(|window, cx| crate::appearance::apply_text_sizes(13, 12, window, cx));
}

/// Lets the preview the selected working row's selection asked for land,
/// and draws the frame after it: the worker answers on its own thread,
/// which `run_until_parked` cannot wait for.
fn preview_landed(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) {
    for _ in 0..8 {
        if app.read_with(cx, |app, _| app.task.is_none()) {
            break;
        }
        app.read_with(cx, |app, _| app.worker.wait_idle());
        cx.executor().run_until_parked();
    }
    assert!(
        app.read_with(cx, |app, _| app.task.is_none()),
        "the preview landed"
    );
    next_frame(cx);
}

/// The window's refusal for conflicts alone, which a paused merge's end
/// leaves standing since it resolves none of them
/// (`integration_ended`), stays while a read finds conflicts left and
/// goes in the frame a read finds none: the merge here ends outside
/// the app with notes.txt still conflicted, then notes.txt is resolved.
/// It once stayed in the window's error until dismissed, saying
/// conflicts remained after they were resolved.
#[gpui::test]
async fn a_refusal_for_conflicts_alone_goes_as_they_are_resolved(cx: &mut TestAppContext) {
    let (_fixture, app, cx, repository) = narrow_notes(cx).await;
    let refusal = gitturtle_core::paused_recovery_refusal(None);
    let error = |cx: &mut VisualTestContext| {
        (
            app.read_with(cx, |app, _| app.operation_error_text()),
            cx.debug_bounds("operation-error-summary").is_some(),
        )
    };
    merge_stopping_on_notes(&repository);
    refreshed(&app, cx).await;
    assert!(app.read_with(cx, |app, _| app.integration_state.is_some()));
    app.update(cx, |app, cx| {
        app.operation_error = Some(refusal.into());
        cx.notify();
    });
    next_frame(cx);
    // The merge ends with notes.txt still conflicted: its state goes,
    // the index's conflict stages stay.
    for state in ["MERGE_HEAD", "MERGE_MSG", "MERGE_MODE"] {
        let _ = std::fs::remove_file(repository.join(".git").join(state));
    }
    refreshed(&app, cx).await;
    assert!(notes_unmerged(&repository), "notes.txt is still conflicted");
    assert!(app.read_with(cx, |app, _| app.integration_state.is_none()));
    assert_eq!(
        error(cx),
        (Some(refusal.to_owned()), true),
        "the refusal stays while conflicts remain"
    );
    // Resolved outside the app, read quietly.
    std::fs::write(repository.join("notes.txt"), "resolved\n").unwrap();
    fixture_git(&repository, &["add", "notes.txt"]);
    quietly_refreshed(&app, cx);
    next_frame(cx);
    assert!(!notes_unmerged(&repository));
    assert_eq!(
        error(cx),
        (None, false),
        "the refusal goes in the frame the read finds no conflict"
    );
}

/// Merges `side` into [`narrow_notes`]' main outside the app, which
/// stops with notes.txt conflicted.
fn merge_stopping_on_notes(repository: &Path) {
    fixture_git(repository, &["checkout", "-q", "--", "notes.txt"]);
    assert!(
        !committing_git(repository, &["merge", "-q", "side"])
            .status
            .success(),
        "the merge stops on notes.txt"
    );
}

/// A status read aloud that finds the selected working file conflicted,
/// as the one after a Merge or Pull that stops on it does, or Refresh,
/// selects its row again and opens its conflict view, leaving focus,
/// and the row's keyboard menu holding it, where they are: selecting the
/// row again keeps that menu open, and its preview activates nothing,
/// the read being no choice of the file. Every working preview's landing
/// activated it, so the resolution draft took focus and the menu, its
/// focus gone, closed.
#[gpui::test]
async fn a_status_read_aloud_opens_a_conflict_without_moving_focus(cx: &mut TestAppContext) {
    let (_fixture, app, cx, repository) = narrow_notes(cx).await;
    open_row_menu_showing(&app, cx, "notes.txt", Opening::Keyboard, NOTES_STAGE);
    let menu_focused = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            app.read(cx)
                .file_menu
                .as_ref()
                .is_some_and(|menu| menu.has_focus(window, cx))
        })
    };
    assert!(menu_focused(cx), "the row's keyboard menu holds focus");

    merge_stopping_on_notes(&repository);
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    rows_arrived(&app, cx).await;
    preview_landed(&app, cx);
    next_frame(cx);
    assert_eq!(
        conflict_shown(&app, cx),
        Some(false),
        "the conflict view shows without taking focus"
    );
    assert_eq!(
        offered(cx, "Stage"),
        Some(true),
        "the row's keyboard menu stays open"
    );
    assert!(menu_focused(cx), "focus stays in the menu");
    assert!(!writing(&app, cx), "no write started");
    assert!(notes_unmerged(&repository), "notes.txt is still conflicted");
    cx.update(|window, cx| crate::appearance::apply_text_sizes(13, 12, window, cx));
}

/// An arrow key onto a conflicted working file selects it: its conflict
/// view opens and focus stays on the list, so the next arrow moves on
/// through the list, as a macOS list selects without opening. Enter then
/// chooses the file, as a click on its row does, and its resolution
/// draft takes focus. The arrow's selection focused the draft, so the
/// next Down moved the draft's caret instead.
#[gpui::test]
async fn an_arrow_selects_a_conflicted_file_and_enter_chooses_it(cx: &mut TestAppContext) {
    let (_fixture, app, cx, repository) = narrow_notes(cx).await;
    std::fs::write(repository.join("another.txt"), "another\n").unwrap();
    merge_stopping_on_notes(&repository);
    quietly_refreshed(&app, cx);
    preview_landed(&app, cx);
    let another = position_of(&app, cx, "another.txt", ChangeArea::Unstaged);
    let notes = position_of(&app, cx, "notes.txt", ChangeArea::Unstaged);
    let selector: &'static str = format!("working-row-{another}").leak();
    let row = cx.debug_bounds(selector).expect(selector);
    cx.simulate_click(row.center(), Modifiers::default());
    preview_landed(&app, cx);
    let list = app.read_with(cx, |app, _| app.file_focus.clone());
    cx.update(|window, cx| list.focus(window, cx));
    next_frame(cx);
    assert_eq!(conflict_shown(&app, cx), None, "another.txt is no conflict");

    cx.simulate_keystrokes(if notes > another { "down" } else { "up" });
    preview_landed(&app, cx);
    assert_eq!(
        conflict_shown(&app, cx),
        Some(false),
        "the arrow's selection opens the view without focusing its draft"
    );
    assert!(
        cx.update(|window, _| list.is_focused(window)),
        "focus stays on the list"
    );

    cx.simulate_keystrokes("enter");
    next_frame(cx);
    assert_eq!(
        conflict_shown(&app, cx),
        Some(true),
        "Enter chooses the file: its resolution draft takes focus"
    );
    assert!(!writing(&app, cx), "no write started");
    assert!(notes_unmerged(&repository), "notes.txt is still conflicted");
    cx.update(|window, cx| crate::appearance::apply_text_sizes(13, 12, window, cx));
}

/// [`narrow_notes`] stopped on a merge, with another.txt added: notes.txt
/// conflicted and selected, its conflict view open, both files selected
/// and focus on the list. Returns the list's focus handle.
async fn conflicted_notes_selected(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    repository: &Path,
) -> FocusHandle {
    std::fs::write(repository.join("another.txt"), "another\n").unwrap();
    merge_stopping_on_notes(repository);
    quietly_refreshed(app, cx);
    preview_landed(app, cx);
    let notes = position_of(app, cx, "notes.txt", ChangeArea::Unstaged);
    let selector: &'static str = format!("working-row-{notes}").leak();
    let row = cx.debug_bounds(selector).expect(selector);
    cx.simulate_click(row.center(), Modifiers::default());
    preview_landed(app, cx);
    app.update(cx, |app, cx| app.select_all_working(cx));
    let list = app.read_with(cx, |app, _| app.file_focus.clone());
    cx.update(|window, cx| list.focus(window, cx));
    next_frame(cx);
    assert_eq!(
        conflict_shown(app, cx),
        Some(false),
        "notes.txt's view is open, its draft not focused"
    );
    list
}

/// The Working list's cursor row and its selected files' paths.
fn working_choice(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
) -> (Option<(usize, ChangeArea)>, Option<String>) {
    app.read_with(cx, |app, _| {
        (app.working_selected, app.working_copy_paths())
    })
}

/// A click on a row, Enter, an arrow or Select All that the Working
/// list refuses before its busy look has shown, as a review's
/// preparation starts or while a quiet refresh's rows are prepared,
/// shows that look in the frame of the refusal (`show_busy_look`): the
/// progress label names the preparation, and the rows' wait looks it.
/// The look otherwise waits its 200 ms, so nothing the person did not
/// touch dims for a quick spell. A refused press once changed nothing
/// and showed nothing until that delay had passed.
#[gpui::test]
async fn a_press_the_working_list_refuses_shows_why_at_once(cx: &mut TestAppContext) {
    let (_fixture, app, cx, _repository) = narrow_notes(cx).await;
    cx.simulate_resize(size(px(1480.), px(980.)));
    draw(cx);
    let list = app.read_with(cx, |app, _| app.file_focus.clone());
    let notes = position_of(&app, cx, "notes.txt", ChangeArea::Unstaged);
    let row: &'static str = format!("working-row-{notes}").leak();
    let press = |cx: &mut VisualTestContext, press: &str| match press {
        "click" => {
            let bounds = cx.debug_bounds(row).expect(row);
            cx.simulate_click(bounds.center(), Modifiers::default());
        }
        "Select All" => app.update(cx, |app, cx| app.select_all_working(cx)),
        keys => cx.simulate_keystrokes(keys),
    };
    let looks_busy = |cx: &mut VisualTestContext| app.read_with(cx, |app, _| app.busy_shown());
    for kind in ["click", "enter", "down", "Select All"] {
        cx.update(|window, cx| list.focus(window, cx));
        next_frame(cx);
        let held = app.update(cx, |app, _| app.operations.hold());
        let entry = app.read_with(cx, |app, _| {
            app.work_status
                .as_ref()
                .and_then(|status| {
                    status
                        .entries
                        .iter()
                        .find(|entry| entry.path == Path::new("notes.txt"))
                })
                .cloned()
                .expect("notes.txt's entry")
        });
        cx.update(|window, cx| app.update(cx, |app, cx| app.open_discard(entry, window, cx)));
        next_frame(cx);
        assert!(!looks_busy(cx), "{kind}: the preparation's look waits");
        let before = working_choice(&app, cx);
        press(cx, kind);
        next_frame(cx);
        assert!(looks_busy(cx), "{kind}: the refusal shows the look at once");
        assert!(
            cx.debug_bounds("operation-progress").is_some(),
            "{kind}: the progress label names the preparation"
        );
        assert_eq!(working_choice(&app, cx), before, "{kind}: nothing chosen");
        app.update(cx, |app, _| app.cancel_discard_action());
        drop(held);
        app.read_with(cx, |app, _| app.operations.drain());
        cx.executor().run_until_parked();
        next_frame(cx);
        assert!(!looks_busy(cx), "{kind}: the look ends with the spell");
    }

    // A quiet refresh's rows, held on the filter's thread.
    let rows = app.update(cx, |app, _| app.file_paths.executor().hold());
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.schedule_working_filter(
                None,
                false,
                None,
                crate::working_selection::Preparation::Status,
                window,
                cx,
            )
        })
    });
    next_frame(cx);
    assert!(!looks_busy(cx), "the rows' look waits");
    press(cx, "click");
    next_frame(cx);
    assert!(
        looks_busy(cx),
        "a click refused while the rows are prepared shows it"
    );
    drop(rows);
    crate::path_filter::filters_land(&app, cx);
    next_frame(cx);
    cx.update(|window, cx| crate::appearance::apply_text_sizes(13, 12, window, cx));
}

/// A pointer press on Stage all, Unstage all, the selection's Stage or
/// Unstage, or Commit, refused before the busy look has shown, while a
/// quiet refresh's rows are prepared or as a write starts, shows that
/// look in the frame of the refusal, as a press on the list does
/// (`refuse_busy_press`, `show_busy_look`): the control dims and says
/// why at once, and nothing is written. Each once refused the press and
/// showed nothing until the 200 ms delay had passed.
#[gpui::test]
async fn a_press_a_working_control_refuses_shows_why_at_once(cx: &mut TestAppContext) {
    let (_fixture, app, cx, repository) = narrow_notes(cx).await;
    cx.simulate_resize(size(px(1480.), px(980.)));
    crate::views::tests::fixture_identity(&repository);
    std::fs::write(repository.join("another.txt"), "another\n").unwrap();
    fixture_git(&repository, &["add", "another.txt"]);
    quietly_refreshed(&app, cx);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.commit_title
                .update(cx, |title, cx| title.set_value("Notes", window, cx))
        })
    });
    app.update(cx, |app, cx| app.select_all_working(cx));
    draw(cx);
    let looks_busy = |cx: &mut VisualTestContext| app.read_with(cx, |app, _| app.busy_shown());
    let press = |cx: &mut VisualTestContext, key: &'static str| {
        let control = cx
            .debug_bounds(key)
            .unwrap_or_else(|| panic!("{key} is drawn"));
        cx.simulate_click(control.center(), Modifiers::default());
        next_frame(cx);
    };
    const CONTROLS: [&str; 5] = [
        "stage-all",
        "unstage-all",
        "stage-selection",
        "unstage-selection",
        "commit-staged",
    ];
    for key in CONTROLS {
        // A quiet refresh's rows, held on the filter's thread.
        let rows = app.update(cx, |app, _| app.file_paths.executor().hold());
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.schedule_working_filter(
                    None,
                    false,
                    None,
                    crate::working_selection::Preparation::Status,
                    window,
                    cx,
                )
            })
        });
        next_frame(cx);
        assert!(!looks_busy(cx), "{key}: the rows' look waits");
        press(cx, key);
        assert!(looks_busy(cx), "{key}: the refused press shows the look");
        assert_eq!(
            app.read_with(cx, |app, _| app.operation_busy),
            None,
            "{key}: nothing is written"
        );
        assert!(
            crate::workspace::refusals::get(key).is_some_and(|refusal| refusal.dimmed),
            "{key}: it dims at once"
        );
        drop(rows);
        crate::path_filter::filters_land(&app, cx);
        next_frame(cx);
        assert!(!looks_busy(cx), "{key}: the look ends with the rows");
    }

    // As a write starts: Commit, pressed in the write's delay.
    let write = held_write(&app, cx);
    let label = app.read_with(cx, |app, _| app.operation_busy);
    assert!(!looks_busy(cx), "the write's look waits");
    press(cx, "commit-staged");
    assert!(looks_busy(cx), "Commit refused by the write shows the look");
    assert_eq!(
        app.read_with(cx, |app, _| app.operation_busy),
        label,
        "the write runs alone"
    );
    release(&app, write, cx).await;
    cx.update(|window, cx| crate::appearance::apply_text_sizes(13, 12, window, cx));
}

/// Enter, an arrow or Select All that the Working list refuses only for
/// its filter's error, which says why in the list, shows no busy look,
/// though a status read runs: the read refuses no press, and its look
/// waits its 200 ms as for any spell nobody pressed into. Each once
/// showed the read's look at once, dimming what the person had not
/// touched. The error leaves no row to click.
#[gpui::test]
async fn a_press_refused_for_the_filters_error_alone_shows_no_busy_look(cx: &mut TestAppContext) {
    let (_fixture, app, cx, _repository) = narrow_notes(cx).await;
    let query = "x".repeat(crate::path_filter::MAX_QUERY_BYTES + 1);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.working_filter
                .update(cx, |input, cx| input.set_value(&query, window, cx));
            app.filter_working_paths(window, cx);
        })
    });
    crate::path_filter::filters_land(&app, cx);
    next_frame(cx);
    assert!(
        cx.debug_bounds("working-filter-error").is_some(),
        "the filter's error is drawn"
    );
    let list = app.read_with(cx, |app, _| app.file_focus.clone());
    cx.update(|window, cx| list.focus(window, cx));
    next_frame(cx);
    let read = app.update(cx, |app, _| app.operations.hold());
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    next_frame(cx);
    assert!(
        app.read_with(cx, |app, _| app.status_task.is_some()
            && app.operation_busy.is_none()
            && !app.working_paths.pending),
        "a status read runs alone"
    );
    for press in ["enter", "down", "Select All"] {
        match press {
            "Select All" => app.update(cx, |app, cx| app.select_all_working(cx)),
            keys => cx.simulate_keystrokes(keys),
        }
        next_frame(cx);
        assert!(
            app.read_with(cx, |app, _| app.working_list_refuses()),
            "{press}: refused for the error"
        );
        assert!(
            !app.read_with(cx, |app, _| app.busy_shown()),
            "{press}: no busy look"
        );
    }
    drop(read);
    crate::views::tests::settle(&app, cx).await;
    next_frame(cx);
    cx.update(|window, cx| crate::appearance::apply_text_sizes(13, 12, window, cx));
}

/// An arrow, Enter or Select All on a Working list that draws no file,
/// as one whose filter matches nothing, has nothing to act on and
/// refuses nothing, so a write running shows no busy look for it: the
/// look waits its 200 ms. Each once showed it at once. On rows kept drawn
/// while new ones are prepared, which it cannot act on, an arrow is
/// refused and still shows the look at once.
#[gpui::test]
async fn an_arrow_on_a_list_drawing_no_file_shows_no_busy_look(cx: &mut TestAppContext) {
    let (_fixture, app, cx, _repository) = narrow_notes(cx).await;
    let looks_busy = |cx: &mut VisualTestContext| app.read_with(cx, |app, _| app.busy_shown());
    let list = app.read_with(cx, |app, _| app.file_focus.clone());
    let filter = |cx: &mut VisualTestContext, query: &'static str| {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.working_filter
                    .update(cx, |input, cx| input.set_value(query, window, cx));
                app.filter_working_paths(window, cx);
            })
        });
        crate::path_filter::filters_land(&app, cx);
        cx.update(|window, cx| list.focus(window, cx));
        next_frame(cx);
    };
    filter(cx, "zzz");
    assert!(
        cx.debug_bounds("working-clear-filter").is_some(),
        "the filter matches nothing"
    );
    let write = held_write(&app, cx);
    assert!(!looks_busy(cx), "the write's look waits");
    for press in ["down", "up", "enter", "Select All"] {
        match press {
            "Select All" => app.update(cx, |app, cx| app.select_all_working(cx)),
            keys => cx.simulate_keystrokes(keys),
        }
        next_frame(cx);
        assert!(!looks_busy(cx), "{press}: no busy look");
    }
    release(&app, write, cx).await;

    // A quiet refresh's rows, held on the filter's thread, the rows
    // before them still drawn.
    filter(cx, "");
    assert!(app.read_with(cx, |app, _| app.working_files_drawn()));
    let rows = app.update(cx, |app, _| app.file_paths.executor().hold());
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.schedule_working_filter(
                None,
                false,
                None,
                crate::working_selection::Preparation::Status,
                window,
                cx,
            )
        })
    });
    next_frame(cx);
    assert!(!looks_busy(cx), "the rows' look waits");
    cx.simulate_keystrokes("down");
    next_frame(cx);
    assert!(looks_busy(cx), "an arrow on rows being replaced shows it");
    drop(rows);
    crate::path_filter::filters_land(&app, cx);
    next_frame(cx);
    cx.update(|window, cx| crate::appearance::apply_text_sizes(13, 12, window, cx));
}

/// An arrow or Shift-arrow that the Working list refuses, as while a
/// write runs, selects nothing and scrolls nothing: the list stays
/// where it was scrolled, its selection as it was, here its cursor on a
/// row scrolled out of view. The refused arrow once still scrolled the
/// list to the row it would have selected, the selection staying where
/// it was, out of view.
#[gpui::test]
async fn an_arrow_the_working_list_refuses_scrolls_nothing(cx: &mut TestAppContext) {
    let (_fixture, app, cx, repository) = narrow_notes(cx).await;
    // Enough files that the list scrolls.
    for n in 1..=40 {
        std::fs::write(repository.join(format!("m{n:02}.txt")), "more\n").unwrap();
    }
    quietly_refreshed(&app, cx);
    let list = app.read_with(cx, |app, _| app.file_focus.clone());
    cx.update(|window, cx| list.focus(window, cx));
    next_frame(cx);
    cx.simulate_keystrokes("down");
    next_frame(cx);
    assert!(
        app.read_with(cx, |app, _| app.working_selected.is_some()),
        "a row is selected"
    );
    let last = app.read_with(cx, |app, _| app.working_rows.len() - 1);
    app.update(cx, |app, _| {
        app.working_scroll.scroll_to_item(last, ScrollStrategy::Top)
    });
    next_frame(cx);
    cx.executor().run_until_parked();
    next_frame(cx);
    let state = |cx: &mut VisualTestContext| {
        (
            app.read_with(cx, |app, _| {
                app.working_scroll.0.borrow().base_handle.offset()
            }),
            working_choice(&app, cx),
        )
    };
    let before = state(cx);
    assert!(before.0.y < px(0.), "the list is scrolled: {:?}", before.0);
    let write = held_write(&app, cx);
    for keys in ["down", "shift-down", "up", "shift-up"] {
        cx.simulate_keystrokes(keys);
        next_frame(cx);
        cx.executor().run_until_parked();
        next_frame(cx);
        assert!(
            app.read_with(cx, |app, _| app.working_list_refuses()),
            "{keys}: the list refuses"
        );
        assert_eq!(state(cx), before, "{keys}: nothing scrolls or is selected");
    }
    release(&app, write, cx).await;
    cx.update(|window, cx| crate::appearance::apply_text_sizes(13, 12, window, cx));
}

/// While a quiet refresh's rows are prepared, with no status read and
/// no write, the controls that act on the files listed, Stage all and
/// Unstage all, the selection's Stage and Unstage, and Commit, say why
/// they wait once the busy look shows, as a refused Select All shows
/// it: each accessible name ("Stage all, unavailable. Wait for the file
/// list to refresh") and each tooltip, which adds the reason after what
/// it says, or is the reason alone where it says nothing at rest; "Wait
/// for the filter to finish" while the filter's rows are prepared.
/// Through the look's delay each says what it says at rest, so a
/// watcher's refresh shorter than the delay changes no word a screen
/// reader reads: the names once came at once, and each such refresh
/// renamed a focused Commit "Commit 1 file, unavailable. …" and back.
/// Each is read as the window draws it too, by the name the node it
/// writes gives it, and the selection's Stage and Unstage and Commit by
/// the tooltip shown under the pointer. A control refused for a reason
/// of its own, as Commit without a title, states no wait. Both go as
/// the rows land. A refused press once showed these controls dimmed
/// with nothing to say why.
#[gpui::test]
async fn controls_the_rows_refuse_say_why(cx: &mut TestAppContext) {
    use crate::native_accessibility::written;
    use crate::working_selection::Preparation;
    use crate::workspace::{FILTERING_ROWS_REASON, REFRESHING_ROWS_REASON, refusals};
    let (_fixture, app, cx, repository) = narrow_notes(cx).await;
    crate::views::tests::fixture_identity(&repository);
    std::fs::write(repository.join("another.txt"), "another\n").unwrap();
    fixture_git(&repository, &["add", "another.txt"]);
    quietly_refreshed(&app, cx);
    let title = |cx: &mut VisualTestContext, value: &'static str| {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.commit_title
                    .update(cx, |title, cx| title.set_value(value, window, cx))
            })
        });
        next_frame(cx);
    };
    title(cx, "Notes");
    app.update(cx, |app, cx| app.select_all_working(cx));
    next_frame(cx);
    let controls = [
        ("stage-all", "Stage all"),
        ("unstage-all", "Unstage all"),
        ("stage-selection", "Stage 1"),
        ("unstage-selection", "Unstage 1"),
        ("commit-staged", "Commit 1 file"),
    ];
    let rest: Vec<Option<String>> = controls
        .iter()
        .map(|(key, _)| {
            let (named, tooltip) =
                refusals::waiting(key).unwrap_or_else(|| panic!("{key} is drawn"));
            assert_eq!(named, None, "{key}: at rest it has no name of its own");
            tooltip
        })
        .collect();
    let waiting = |reason: &str| -> Vec<(Option<gpui_kit::SharedString>, Option<String>)> {
        controls
            .iter()
            .zip(&rest)
            .map(|((_, name), rest)| {
                (
                    Some(format!("{name}, unavailable. {reason}").into()),
                    Some(
                        rest.as_ref()
                            .map_or(reason.to_owned(), |rest| format!("{rest} · {reason}")),
                    ),
                )
            })
            .collect()
    };
    let at_rest: Vec<_> = rest.iter().map(|rest| (None, rest.clone())).collect();
    let built = || -> Vec<_> {
        controls
            .iter()
            .map(|(key, _)| refusals::waiting(key).unwrap_or_else(|| panic!("{key} is drawn")))
            .collect()
    };

    // Each control as the window draws it, in a frame that builds every
    // view: the name the node it writes gives it, its visible label or
    // name at rest.
    let drawn_names = |cx: &mut VisualTestContext| -> Vec<Option<String>> {
        written::forget();
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        controls
            .iter()
            .map(|(key, _)| {
                written::get(key)
                    .unwrap_or_else(|| panic!("{key} is drawn"))
                    .node
                    .label()
                    .map(str::to_owned)
            })
            .collect()
    };
    // Whether resting the pointer on `key` shows the tooltip `text`.
    let tooltip_drawn = |cx: &mut VisualTestContext, key: &'static str, text: &str| -> bool {
        const SHOW_DELAY: std::time::Duration = std::time::Duration::from_millis(500);
        let control = cx
            .debug_bounds(key)
            .unwrap_or_else(|| panic!("{key} is drawn"));
        cx.simulate_mouse_move(control.center(), None, Modifiers::default());
        cx.executor().advance_clock(SHOW_DELAY);
        draw(cx);
        let shown = cx
            .debug_bounds(format!("{key}/tooltip/{text}").leak())
            .is_some();
        cx.simulate_mouse_move(point(px(-1.), px(-1.)), None, Modifiers::default());
        cx.executor().advance_clock(SHOW_DELAY);
        draw(cx);
        shown
    };
    let selection = [("stage-selection", 2), ("unstage-selection", 3)];
    let named_at_rest: Vec<Option<String>> = controls
        .iter()
        .map(|(_, name)| Some((*name).to_owned()))
        .collect();
    assert_eq!(drawn_names(cx), named_at_rest, "drawn at rest");
    for (key, index) in selection.into_iter().chain([("commit-staged", 4)]) {
        if let Some(rest) = &rest[index] {
            assert!(tooltip_drawn(cx, key, rest), "{key}: its tooltip at rest");
        }
    }

    let prepared = |cx: &mut VisualTestContext, preparation: Preparation| {
        let rows = app.update(cx, |app, _| app.file_paths.executor().hold());
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.schedule_working_filter(None, false, None, preparation, window, cx)
            })
        });
        next_frame(cx);
        rows
    };
    for (preparation, reason) in [
        (Preparation::Status, REFRESHING_ROWS_REASON),
        (Preparation::Filter, FILTERING_ROWS_REASON),
    ] {
        let rows = prepared(cx, preparation);
        assert!(
            !app.read_with(cx, |app, _| app.busy_shown()),
            "{reason}: the look waits"
        );
        assert_eq!(built(), at_rest, "{reason}: through the delay, as at rest");
        assert_eq!(
            drawn_names(cx),
            named_at_rest,
            "{reason}: drawn through the delay"
        );
        app.update(cx, |app, cx| app.select_all_working(cx));
        next_frame(cx);
        assert!(
            app.read_with(cx, |app, _| app.busy_shown()),
            "{reason}: the refused Select All shows the look"
        );
        let said = waiting(reason);
        assert_eq!(built(), said, "{reason}: dimmed, each says why");
        assert_eq!(
            drawn_names(cx),
            said.iter()
                .map(|(named, _)| named.as_ref().map(ToString::to_string))
                .collect::<Vec<_>>(),
            "{reason}: the drawn names say why"
        );
        for (key, index) in selection.into_iter().chain([("commit-staged", 4)]) {
            let tooltip = said[index].1.as_deref().expect("a tooltip");
            assert!(
                tooltip_drawn(cx, key, tooltip),
                "{reason}: {key} shows {tooltip:?}"
            );
        }
        drop(rows);
        crate::path_filter::filters_land(&app, cx);
        next_frame(cx);
        assert_eq!(built(), at_rest, "{reason}: as at rest once the rows land");
        assert_eq!(
            drawn_names(cx),
            named_at_rest,
            "{reason}: drawn as at rest once the rows land"
        );
    }

    // Commit without a title waits for one, which the rows' landing
    // would not give it: it states no wait, while Stage all does.
    title(cx, "");
    let rows = prepared(cx, Preparation::Status);
    app.update(cx, |app, cx| app.select_all_working(cx));
    next_frame(cx);
    assert!(app.read_with(cx, |app, _| app.busy_shown()));
    assert_eq!(
        refusals::waiting("commit-staged").and_then(|(named, _)| named),
        None,
        "Commit, refused for its title, states no wait"
    );
    assert!(
        refusals::waiting("stage-all").is_some_and(|(named, _)| named.is_some()),
        "Stage all states its wait"
    );
    drop(rows);
    crate::path_filter::filters_land(&app, cx);
    next_frame(cx);
    cx.update(|window, cx| crate::appearance::apply_text_sizes(13, 12, window, cx));
}

/// A click on the selected conflicted file's row, or Enter, while the
/// Working list refuses a choice, as while a discard review is prepared
/// (a write in the window's busy spell that leaves the preview open) or
/// while the list's rows are prepared, chooses nothing: the selection
/// stays as it was and focus stays on the list, the busy look saying
/// why. The click chose the selected row whether or not the list had
/// refused it, and Enter did, so the file's resolution draft took focus
/// from the list the person was in.
#[gpui::test]
async fn a_choice_the_working_list_refuses_activates_nothing(cx: &mut TestAppContext) {
    let (_fixture, app, cx, repository) = narrow_notes(cx).await;
    let list = conflicted_notes_selected(&app, cx, &repository).await;
    // notes.txt's row, which stays where it is drawn while the list
    // refuses: rows being replaced are none to act on.
    let notes = position_of(&app, cx, "notes.txt", ChangeArea::Unstaged);
    let refused = |cx: &mut VisualTestContext, refusal: &str| {
        let before = working_choice(&app, cx);
        assert!(
            app.read_with(cx, |app, _| app.working_list_refuses()),
            "{refusal}: the list refuses"
        );
        let selector: &'static str = format!("working-row-{notes}").leak();
        let row = cx.debug_bounds(selector).expect(selector);
        cx.simulate_click(row.center(), Modifiers::default());
        next_frame(cx);
        assert_eq!(
            conflict_shown(&app, cx),
            Some(false),
            "{refusal}: the click focuses no draft"
        );
        assert!(
            cx.update(|window, _| list.is_focused(window)),
            "{refusal}: focus stays on the list"
        );
        assert_eq!(
            working_choice(&app, cx),
            before,
            "{refusal}: the selection is unchanged"
        );
    };
    let entered = |cx: &mut VisualTestContext, refusal: &str| {
        let before = working_choice(&app, cx);
        cx.simulate_keystrokes("enter");
        next_frame(cx);
        assert_eq!(
            conflict_shown(&app, cx),
            Some(false),
            "{refusal}: Enter focuses no draft"
        );
        assert!(
            cx.update(|window, _| list.is_focused(window)),
            "{refusal}: focus stays on the list"
        );
        assert_eq!(working_choice(&app, cx), before, "{refusal}: unchanged");
    };

    let another = app.read_with(cx, |app, _| {
        app.work_status
            .as_ref()
            .and_then(|status| {
                status
                    .entries
                    .iter()
                    .find(|entry| entry.path == Path::new("another.txt"))
            })
            .cloned()
            .expect("another.txt's entry")
    });
    let preparing = app.read_with(cx, |app, _| app.operations.hold());
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_discard(another, window, cx)));
    next_frame(cx);
    refused(cx, "a discard review is prepared");
    assert!(app.read_with(cx, |app, _| app.working_list_refuses()));
    entered(cx, "a discard review is prepared");
    app.update(cx, |app, _| app.cancel_discard_action());
    drop(preparing);
    cx.executor().run_until_parked();
    next_frame(cx);

    // The rows are prepared again, held on the filter's thread so that
    // they land only once released.
    let rows = app.update(cx, |app, _| app.file_paths.executor().hold());
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.schedule_working_filter(
                None,
                false,
                None,
                crate::working_selection::Preparation::Status,
                window,
                cx,
            )
        })
    });
    next_frame(cx);
    refused(cx, "the rows are prepared");
    assert!(app.read_with(cx, |app, _| app.working_list_refuses()));
    entered(cx, "the rows are prepared");
    drop(rows);
    crate::path_filter::filters_land(&app, cx);
    next_frame(cx);
    assert_eq!(
        conflict_shown(&app, cx),
        Some(false),
        "the rows landed, focus on the list"
    );
    assert!(!writing(&app, cx), "no write runs");
    assert!(notes_unmerged(&repository), "notes.txt is still conflicted");
    cx.update(|window, cx| crate::appearance::apply_text_sizes(13, 12, window, cx));
}

/// Command-click (Ctrl-click on Linux) and Shift-click onto a conflicted
/// working file edit the multiselection and only select it, as an arrow
/// does: its conflict view opens with focus left on the list, both files
/// selected. Each chose the file as a plain click does, so its
/// resolution draft took focus from the list being selected in; on
/// Linux, Ctrl-click was a plain click, which left only the file
/// selected.
#[gpui::test]
async fn a_multiselection_gesture_selects_a_conflict_without_choosing_it(cx: &mut TestAppContext) {
    let (_fixture, app, cx, repository) = narrow_notes(cx).await;
    std::fs::write(repository.join("another.txt"), "another\n").unwrap();
    merge_stopping_on_notes(&repository);
    quietly_refreshed(&app, cx);
    preview_landed(&app, cx);
    let list = app.read_with(cx, |app, _| app.file_focus.clone());
    let click = |cx: &mut VisualTestContext, name: &str, modifiers: Modifiers| {
        let position = position_of(&app, cx, name, ChangeArea::Unstaged);
        let selector: &'static str = format!("working-row-{position}").leak();
        let row = cx.debug_bounds(selector).expect(selector);
        cx.simulate_click(row.center(), modifiers);
        preview_landed(&app, cx);
    };
    let secondary = cx.read(Modifiers::secondary_key);
    for (gesture, modifiers) in [
        ("Command-click", secondary),
        ("Shift-click", Modifiers::shift()),
    ] {
        click(cx, "another.txt", Modifiers::default());
        assert_eq!(conflict_shown(&app, cx), None, "another.txt is no conflict");
        assert!(
            cx.update(|window, _| list.is_focused(window)),
            "the click focuses the list"
        );

        click(cx, "notes.txt", modifiers);
        assert_eq!(
            conflict_shown(&app, cx),
            Some(false),
            "{gesture} opens notes.txt's view without focusing its draft"
        );
        assert!(
            cx.update(|window, _| list.is_focused(window)),
            "{gesture}: focus stays on the list"
        );
        let selected = app.read_with(cx, |app, _| app.working_copy_paths());
        let mut selected: Vec<_> = selected.as_deref().unwrap_or("").lines().collect();
        selected.sort_unstable();
        assert_eq!(
            selected,
            ["another.txt", "notes.txt"],
            "{gesture} adds notes.txt to the selection"
        );
    }
    assert!(!writing(&app, cx), "no write started");
    assert!(notes_unmerged(&repository), "notes.txt is still conflicted");
    cx.update(|window, cx| crate::appearance::apply_text_sizes(13, 12, window, cx));
}

/// Enter on a conflicted working file whose preview is still being read
/// chooses it: its resolution draft takes focus as the preview lands,
/// once, and the next read of the file moves no focus. Where the person
/// moved on before it landed, to another row and back with the arrows,
/// or out of the list to the filter field, no draft takes focus, which
/// stays where they put it.
#[gpui::test]
async fn enter_before_a_conflicts_preview_lands_focuses_its_draft_once(cx: &mut TestAppContext) {
    let (_fixture, app, cx, repository) = narrow_notes(cx).await;
    std::fs::write(repository.join("another.txt"), "another\n").unwrap();
    merge_stopping_on_notes(&repository);
    quietly_refreshed(&app, cx);
    preview_landed(&app, cx);
    let another = position_of(&app, cx, "another.txt", ChangeArea::Unstaged);
    let notes = position_of(&app, cx, "notes.txt", ChangeArea::Unstaged);
    let (toward, back) = if notes > another {
        ("down", "up")
    } else {
        ("up", "down")
    };
    let selector: &'static str = format!("working-row-{another}").leak();
    let row = cx.debug_bounds(selector).expect(selector);
    cx.simulate_click(row.center(), Modifiers::default());
    preview_landed(&app, cx);
    let list = app.read_with(cx, |app, _| app.file_focus.clone());
    let on_list = |cx: &mut VisualTestContext| cx.update(|window, _| list.is_focused(window));
    assert!(on_list(cx), "the click focuses the list");

    // Enter while notes.txt's preview is read, held on the reader.
    let reader = app.read_with(cx, |app, _| app.worker.hold());
    cx.simulate_keystrokes(toward);
    cx.simulate_keystrokes("enter");
    next_frame(cx);
    assert_eq!(
        conflict_shown(&app, cx),
        None,
        "notes.txt's preview is still read"
    );
    assert!(on_list(cx), "focus stays on the list meanwhile");
    drop(reader);
    preview_landed(&app, cx);
    assert_eq!(
        conflict_shown(&app, cx),
        Some(true),
        "the draft takes focus as the preview lands"
    );

    // Once: the next read of the file, a Refresh's, moves no focus.
    cx.update(|window, cx| list.focus(window, cx));
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    rows_arrived(&app, cx).await;
    preview_landed(&app, cx);
    assert_eq!(
        conflict_shown(&app, cx),
        Some(false),
        "the next read focuses no draft"
    );
    assert!(on_list(cx), "focus stays on the list");

    // Moved on to another.txt before the preview landed, and back.
    cx.simulate_keystrokes(back);
    preview_landed(&app, cx);
    let reader = app.read_with(cx, |app, _| app.worker.hold());
    cx.simulate_keystrokes(toward);
    cx.simulate_keystrokes("enter");
    cx.simulate_keystrokes(back);
    cx.simulate_keystrokes(toward);
    drop(reader);
    preview_landed(&app, cx);
    assert_eq!(
        conflict_shown(&app, cx),
        Some(false),
        "the arrows' return to notes.txt focuses no draft"
    );
    assert!(on_list(cx), "focus stays on the list");

    // Moved out of the list, to the filter field, before it landed.
    cx.simulate_keystrokes(back);
    preview_landed(&app, cx);
    let reader = app.read_with(cx, |app, _| app.worker.hold());
    cx.simulate_keystrokes(toward);
    cx.simulate_keystrokes("enter");
    let field = cx.update(|window, cx| {
        let filter = app.read(cx).working_filter.clone();
        let field = filter.focus_handle(cx);
        window.focus(&field, cx);
        field
    });
    next_frame(cx);
    drop(reader);
    preview_landed(&app, cx);
    assert_eq!(
        conflict_shown(&app, cx),
        Some(false),
        "the preview that lands once the person moved out of the list focuses no draft"
    );
    assert!(
        cx.update(|window, _| field.is_focused(window)),
        "focus stays in the filter field"
    );
    assert!(!writing(&app, cx), "no write started");
    assert!(notes_unmerged(&repository), "notes.txt is still conflicted");
    cx.update(|window, cx| crate::appearance::apply_text_sizes(13, 12, window, cx));
}

/// A Stage or Unstage in the app, of another file, whose status read
/// selects a conflicted working file again, finding it still conflicted
/// after a Merge in the app stopped on it, opens its conflict view and
/// leaves focus where it is, on the list or in the file's keyboard menu:
/// the write's own read is no choice of the file, though the file was
/// chosen before the write.
#[gpui::test]
async fn a_write_in_the_app_reopens_a_conflict_without_moving_focus(cx: &mut TestAppContext) {
    let (_fixture, app, cx, repository) = narrow_notes(cx).await;
    // notes.txt's edit set aside, so the merge can run, and another.txt
    // to stage meanwhile.
    fixture_git(&repository, &["checkout", "-q", "--", "notes.txt"]);
    std::fs::write(repository.join("another.txt"), "another\n").unwrap();
    quietly_refreshed(&app, cx);

    let plan = app
        .read_with(cx, |app, _| app.repository.clone())
        .expect("a repository")
        .integration_plan("side")
        .expect("a plan to merge side");
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.write(
                gitturtle_core::WriteCommand::Integration(
                    gitturtle_core::IntegrationCommand::Merge { plan },
                ),
                "Merging…",
                window,
                cx,
            )
        })
    });
    let merge = app
        .update(cx, |app, _| app.operation_task.take())
        .expect("the merge");
    merge.await;
    for _ in 0..8 {
        if !app.read_with(cx, |app, _| app.automatic.quiet_read_requested()) {
            break;
        }
        app.read_with(cx, |app, _| app.worker.wait_idle());
        cx.executor().run_until_parked();
    }
    rows_arrived(&app, cx).await;
    next_frame(cx);
    assert!(
        notes_unmerged(&repository),
        "the merge stopped on notes.txt"
    );

    // notes.txt chosen with a click, its draft focused, then the list.
    let selector: &'static str = format!(
        "working-row-{}",
        position_of(&app, cx, "notes.txt", ChangeArea::Unstaged)
    )
    .leak();
    let row = cx.debug_bounds(selector).expect(selector);
    cx.simulate_click(row.center(), Modifiers::default());
    preview_landed(&app, cx);
    assert_eq!(conflict_shown(&app, cx), Some(true), "the click chose it");
    let list = app.read_with(cx, |app, _| app.file_focus.clone());
    cx.update(|window, cx| list.focus(window, cx));
    next_frame(cx);

    let write = |cx: &mut VisualTestContext, command, label| {
        cx.update(|window, cx| app.update(cx, |app, cx| app.write(command, label, window, cx)));
        app.update(cx, |app, _| app.operation_task.take())
            .expect("the write")
    };
    let stage = write(
        cx,
        gitturtle_core::WriteCommand::Stage {
            paths: vec![PathBuf::from("another.txt")],
        },
        "Staging file…",
    );
    stage.await;
    crate::views::tests::settle(&app, cx).await;
    rows_arrived(&app, cx).await;
    preview_landed(&app, cx);
    assert_eq!(
        conflict_shown(&app, cx),
        Some(false),
        "the Stage's status read opens the conflict view without focusing its draft"
    );
    assert!(
        cx.update(|window, _| list.is_focused(window)),
        "focus stays on the list"
    );

    cx.simulate_keystrokes("shift-f10");
    next_frame(cx);
    next_frame(cx);
    let menu_focused = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            app.read(cx)
                .file_menu
                .as_ref()
                .is_some_and(|menu| menu.has_focus(window, cx))
        })
    };
    assert!(menu_focused(cx), "notes.txt's keyboard menu holds focus");
    let unstage = write(
        cx,
        gitturtle_core::WriteCommand::Unstage {
            paths: vec![PathBuf::from("another.txt")],
        },
        "Unstaging file…",
    );
    unstage.await;
    crate::views::tests::settle(&app, cx).await;
    rows_arrived(&app, cx).await;
    preview_landed(&app, cx);
    next_frame(cx);
    assert_eq!(
        conflict_shown(&app, cx),
        Some(false),
        "the Unstage's status read opens the conflict view without focusing its draft"
    );
    assert_eq!(
        offered(cx, "Stage"),
        Some(true),
        "notes.txt's keyboard menu stays open"
    );
    assert!(menu_focused(cx), "focus stays in the menu");
    assert!(notes_unmerged(&repository), "notes.txt is still conflicted");
    cx.update(|window, cx| crate::appearance::apply_text_sizes(13, 12, window, cx));
}

/// Enter on a control inside Working Changes' list is that control's:
/// Clear filter, which the list draws where its filter matches nothing,
/// takes Enter as Space or a click, emptying the filter and moving to the
/// list, which shows every file again. The list's Enter, which chooses
/// its selected file, took the key from every control inside the list,
/// so Enter on a focused Clear filter did nothing.
#[gpui::test]
async fn enter_presses_a_focused_control_inside_the_working_list(cx: &mut TestAppContext) {
    let (_fixture, app, cx, _repository) = narrow_notes(cx).await;
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.working_filter
                .update(cx, |input, cx| input.set_value("zzz", window, cx));
            app.filter_working_paths(window, cx);
        })
    });
    crate::path_filter::filters_land(&app, cx);
    next_frame(cx);
    assert!(
        cx.debug_bounds("working-clear-filter").is_some(),
        "the list says its filter matches nothing, with Clear filter"
    );
    let list = app.read_with(cx, |app, _| app.file_focus.clone());
    cx.update(|window, cx| list.focus(window, cx));
    next_frame(cx);
    cx.simulate_keystrokes("tab");
    next_frame(cx);
    assert!(
        cx.update(|window, cx| list.contains_focused(window, cx) && !list.is_focused(window)),
        "Tab reaches Clear filter, the one control inside the list"
    );

    // A press: Enter down, then up, on which a focused control acts.
    let enter = gpui::Keystroke::parse("enter").unwrap();
    cx.simulate_event(gpui::KeyDownEvent {
        keystroke: enter.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(gpui::KeyUpEvent { keystroke: enter });
    crate::path_filter::filters_land(&app, cx);
    next_frame(cx);
    let query = cx.update(|_, cx| app.read(cx).working_filter.read(cx).value().to_string());
    assert_eq!(query, "", "Enter on Clear filter empties the filter");
    assert!(
        cx.update(|window, _| list.is_focused(window)),
        "and moves to the list"
    );
    assert!(
        cx.debug_bounds("working-clear-filter").is_none(),
        "which shows every file again"
    );
    cx.update(|window, cx| crate::appearance::apply_text_sizes(13, 12, window, cx));
}

/// Enter on a row's Stage control, focused inside Working Changes' list
/// while a conflicted file's view is open, runs that control: its file
/// is staged and no draft takes focus. The list's Enter chose the
/// selected conflicted file instead, focusing its resolution draft, and
/// the Stage never ran.
#[gpui::test]
async fn enter_on_a_rows_focused_stage_control_runs_it(cx: &mut TestAppContext) {
    let (_fixture, app, cx, repository) = narrow_notes(cx).await;
    // Wide enough at 13 pt for each row to draw its Stage control.
    cx.update(|window, cx| crate::appearance::apply_text_sizes(13, 12, window, cx));
    cx.simulate_resize(size(px(1480.), px(1300.)));
    next_frame(cx);
    std::fs::write(repository.join("another.txt"), "another\n").unwrap();
    merge_stopping_on_notes(&repository);
    quietly_refreshed(&app, cx);
    preview_landed(&app, cx);
    let notes = position_of(&app, cx, "notes.txt", ChangeArea::Unstaged);
    let selector: &'static str = format!("working-row-{notes}").leak();
    let row = cx.debug_bounds(selector).expect(selector);
    cx.simulate_click(row.center(), Modifiers::default());
    preview_landed(&app, cx);
    let list = app.read_with(cx, |app, _| app.file_focus.clone());
    cx.update(|window, cx| list.focus(window, cx));
    next_frame(cx);
    assert_eq!(
        conflict_shown(&app, cx),
        Some(false),
        "notes.txt's view is open, focus on the list"
    );
    let selector: &'static str = format!("working-stage-{notes}").leak();
    assert!(cx.debug_bounds(selector).is_some(), "the rows draw Stage");

    // Tab on to the first row's Stage, the first control inside the list.
    cx.simulate_keystrokes("tab");
    next_frame(cx);
    assert!(
        cx.update(|window, cx| app.read(cx).working_control_focused(window, cx)),
        "Tab reaches a row's Stage, inside the list"
    );

    let enter = gpui::Keystroke::parse("enter").unwrap();
    cx.simulate_event(gpui::KeyDownEvent {
        keystroke: enter.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(gpui::KeyUpEvent { keystroke: enter });
    next_frame(cx);
    assert_ne!(
        conflict_shown(&app, cx),
        Some(true),
        "no resolution draft takes focus"
    );
    let write = app
        .update(cx, |app, _| app.operation_task.take())
        .expect("Enter runs the Stage");
    write.await;
    crate::views::tests::settle(&app, cx).await;
    let staged = committing_git(&repository, &["diff", "--cached", "--name-only"]);
    assert!(
        !staged.stdout.is_empty(),
        "the focused Stage staged its file"
    );
}

/// The selected working file's preview that lands conflicted while
/// Settings shows opens its conflict view as the window returns to the
/// repository, without its draft taking focus even for a frame: focus
/// returns where it was as the window left, the list. The return built
/// the view as an activation, so the draft held focus until the next
/// frame restored it.
#[gpui::test]
async fn returning_to_a_conflict_that_landed_meanwhile_focuses_no_draft(cx: &mut TestAppContext) {
    let (_fixture, app, cx, repository) = narrow_notes(cx).await;
    let selector: &'static str = format!(
        "working-row-{}",
        position_of(&app, cx, "notes.txt", ChangeArea::Unstaged)
    )
    .leak();
    let row = cx.debug_bounds(selector).expect(selector);
    cx.simulate_click(row.center(), Modifiers::default());
    preview_landed(&app, cx);
    let list = app.read_with(cx, |app, _| app.file_focus.clone());
    cx.update(|window, cx| list.focus(window, cx));
    next_frame(cx);

    merge_stopping_on_notes(&repository);
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_settings(window, cx)));
    next_frame(cx);
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    rows_arrived(&app, cx).await;
    preview_landed(&app, cx);
    app.read_with(cx, |app, _| {
        assert!(
            matches!(app.content.as_deref(), Some(Content::Conflict(_))),
            "the conflicted preview landed while Settings showed"
        );
        assert!(app.conflict_view.is_none(), "with no view built");
    });

    let returned = cx.update(|window, cx| {
        app.update(cx, |app, cx| app.return_from_page(window, cx));
        let view = app.read(cx).conflict_view.clone();
        view.map(|view| view.read(cx).resolution_focused(window, cx))
    });
    assert_eq!(
        returned,
        Some(false),
        "the view opens as the window returns, its draft not focused"
    );
    next_frame(cx);
    assert_eq!(conflict_shown(&app, cx), Some(false), "nor after it");
    assert!(
        cx.update(|window, _| list.is_focused(window)),
        "focus returns to the list"
    );
    cx.update(|window, cx| crate::appearance::apply_text_sizes(13, 12, window, cx));
}

/// A working row's keyboard menu in [`narrow_notes`], its cursor moved
/// down to Discard changes… and the pointer then moved onto that item,
/// is built again as a change outside the app changes its file, here
/// its mode. Its builder opens it from the keyboard, on Stage, its first
/// item, but the pointer owns the selection, so nothing is selected and
/// Enter starts no write. Stage once took the cursor there, and Enter
/// staged the file, an action neither the keys nor the pointer had
/// chosen.
#[gpui::test]
async fn a_keyboard_menu_the_pointer_moved_onto_selects_nothing_once_built_again(
    cx: &mut TestAppContext,
) {
    use std::os::unix::fs::PermissionsExt as _;
    let (_fixture, app, cx, repository) = narrow_notes(cx).await;
    let (_, discard) = open_row_menu_showing(
        &app,
        cx,
        "notes.txt",
        Opening::Keyboard,
        "menu-item: Discard changes… · MenuItem",
    );
    // Down rests on Ignore…, which says why it is unavailable, on
    // the way.
    cx.simulate_keystrokes("down down");
    next_frame(cx);
    assert_eq!(
        cursor_among(cx, &NOTES_ITEMS),
        ["Discard changes…"],
        "Down moved the cursor to Discard changes…"
    );
    cx.simulate_mouse_move(discard.center(), None, Modifiers::default());
    next_frame(cx);
    assert_eq!(
        cursor_among(cx, &NOTES_ITEMS),
        Vec::<&str>::new(),
        "the pointer took the selection from the keyboard's cursor"
    );
    let menu = app.read_with(cx, |app, _| {
        app.file_menu
            .as_ref()
            .expect("the keyboard's menu")
            .menu()
            .clone()
    });
    // How often the menu is built again.
    let built = std::rc::Rc::new(std::cell::Cell::new(0));
    let _built = cx.update(|_, cx| {
        let built = built.clone();
        cx.observe(&menu, move |_, _| built.set(built.get() + 1))
    });

    std::fs::set_permissions(
        repository.join("notes.txt"),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    quietly_refreshed(&app, cx);
    cx.executor().run_until_parked();
    next_frame(cx);
    assert!(built.get() > 0, "the mode change built the menu again");
    assert_eq!(offered(cx, "Stage"), Some(true), "Stage offered");
    assert_eq!(
        cursor_among(cx, &NOTES_ITEMS),
        Vec::<&str>::new(),
        "nothing selected: Stage, the builder's first item, took no cursor"
    );
    cx.simulate_keystrokes("enter");
    cx.executor().run_until_parked();
    next_frame(cx);
    assert!(!writing(&app, cx), "Enter started no write");
    assert_eq!(offered(cx, "Stage"), Some(true), "the menu stays open");
    let staged = committing_git(&repository, &["diff", "--cached", "--name-only"]);
    assert!(
        staged.status.success() && staged.stdout.is_empty(),
        "nothing staged: {}",
        String::from_utf8_lossy(&staged.stdout)
    );
    cx.update(|window, cx| crate::appearance::apply_text_sizes(13, 12, window, cx));
}

/// notes.txt's row in [`narrow_notes`], drawn.
fn notes_row(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) -> Bounds<Pixels> {
    let selector: &'static str = format!(
        "working-row-{}",
        position_of(app, cx, "notes.txt", ChangeArea::Unstaged)
    )
    .leak();
    cx.debug_bounds(selector).expect("notes.txt's row drawn")
}

/// The items of notes.txt's menu that draw a fill of their own: the
/// pointer's or the keyboard's highlight.
fn notes_lit(cx: &mut VisualTestContext) -> Vec<String> {
    crate::views::tests::menu_rows(cx, &NOTES_ITEMS)
        .into_iter()
        .filter(|(_, item)| !crate::appearance::painted_row(cx, *item).0.is_empty())
        .map(|(label, _)| label)
        .collect()
}

/// [`narrow_notes`] in Midnight with tracked files that sort above
/// notes.txt in its Unstaged group, a1.txt, and below it, z1.txt, which
/// is changed, and notes.txt's keyboard menu open with its cursor moved
/// down to Discard changes…; a1.txt changed outside the app then brings
/// its row above notes.txt's, which moves the menu down with notes.txt's
/// row. The list shows three of its rows here and keeps the row at its
/// top in place as rows arrive, so it is scrolled to its end, the
/// Unstaged heading at its top and notes.txt's row below it, where the
/// row has room to move down; at the list's bottom edge the row would be
/// revealed there again. Returns notes.txt's row and its height, the
/// pitch the menu moves by, with the bounds of Discard changes….
async fn notes_menu_on_discard(
    cx: &mut TestAppContext,
) -> (
    tempfile::TempDir,
    Entity<GitTurtle>,
    &mut VisualTestContext,
    PathBuf,
    Bounds<Pixels>,
    Pixels,
    Bounds<Pixels>,
) {
    const DISCARD: &str = "menu-item: Discard changes… · MenuItem";
    const TRACKED: [&str; 2] = ["a1.txt", "z1.txt"];
    let (fixture, app, cx, repository) = narrow_notes(cx).await;
    cx.simulate_resize(size(px(461.), px(1200.)));
    cx.update(|window, cx| crate::appearance::ThemeChoice::Midnight.apply(Some(window), cx));
    let change = |name: &str, text: &str| std::fs::write(repository.join(name), text).unwrap();
    for name in TRACKED {
        change(name, "tracked\n");
    }
    fixture_git(&repository, &[&["add", "--"][..], &TRACKED[..]].concat());
    assert!(
        committing_git(&repository, &["commit", "-q", "-m", "tracked"])
            .status
            .success()
    );
    change("z1.txt", "changed outside the app\n");
    quietly_refreshed(&app, cx);
    let list = app.read_with(cx, |app, _| app.file_focus.clone());
    let bottom = notes_row(&app, cx);
    cx.simulate_click(bottom.center(), Modifiers::default());
    cx.update(|window, cx| list.focus(window, cx));
    cx.simulate_keystrokes("down up");
    cx.executor().run_until_parked();
    next_frame(cx);
    let row = notes_row(&app, cx);
    let pitch = row.size.height;
    assert_eq!(
        bottom.top() - row.top(),
        pitch,
        "the list scrolled to its end, notes.txt's row a row higher"
    );

    let (opened, discard) =
        open_row_menu_showing(&app, cx, "notes.txt", Opening::Keyboard, DISCARD);
    assert_eq!(opened, row, "the menu opened beside notes.txt's row");
    // Down rests on Ignore…, which says why it is unavailable, on
    // the way.
    cx.simulate_keystrokes("down down");
    next_frame(cx);
    assert_eq!(
        cursor_among(cx, &NOTES_ITEMS),
        ["Discard changes…"],
        "Down moved the cursor to Discard changes…"
    );
    (fixture, app, cx, repository, row, pitch, discard)
}

/// Changes a1.txt outside the app in [`notes_menu_on_discard`], so its
/// row arrives above notes.txt's and the menu moves down a row with
/// notes.txt's row, and returns where Stage then lies.
fn a1_arrives_above(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    repository: &Path,
    row: Bounds<Pixels>,
    pitch: Pixels,
) -> Bounds<Pixels> {
    let stage = cx.debug_bounds(NOTES_STAGE).expect("Stage drawn");
    std::fs::write(repository.join("a1.txt"), "changed outside the app\n").unwrap();
    quietly_refreshed(app, cx);
    cx.executor().run_until_parked();
    next_frame(cx);
    assert_eq!(
        notes_row(app, cx).top() - row.top(),
        pitch,
        "notes.txt's row moved down a row"
    );
    let moved = cx.debug_bounds(NOTES_STAGE).expect("Stage drawn");
    assert_eq!(
        moved.top() - stage.top(),
        pitch,
        "the menu moved down with its row"
    );
    moved
}

/// A working row's keyboard menu in [`notes_menu_on_discard`], the
/// pointer then resting on Discard changes…, moves down with its row, so
/// Stage comes under the pointer, which never moved: nothing lights and
/// Enter starts no write until the pointer moves, which lights Stage.
/// GPUI reports the item that arrives under a still pointer hovered,
/// and Stage once took the selection there, so Enter staged the file,
/// an action the person had never pointed at.
#[gpui::test]
async fn a_menu_that_moves_under_the_resting_pointer_selects_nothing(cx: &mut TestAppContext) {
    let (_fixture, app, cx, repository, row, pitch, discard) = notes_menu_on_discard(cx).await;
    let pointer = discard.center();
    cx.simulate_mouse_move(pointer, None, Modifiers::default());
    next_frame(cx);
    assert_eq!(
        notes_lit(cx),
        ["Discard changes…"],
        "the pointer lights Discard"
    );
    let stage = cx.debug_bounds(NOTES_STAGE).expect("Stage drawn");
    assert!(
        stage.top() + pitch <= pointer.y && pointer.y < stage.bottom() + pitch,
        "a row of {pitch:?} arriving above brings Stage {stage:?} under the pointer {pointer:?}"
    );

    let moved = a1_arrives_above(&app, cx, &repository, row, pitch);
    assert!(
        moved.contains(&pointer),
        "Stage {moved:?} under the pointer"
    );
    assert_eq!(
        notes_lit(cx),
        Vec::<String>::new(),
        "nothing lights under the still pointer"
    );
    cx.simulate_keystrokes("enter");
    cx.executor().run_until_parked();
    next_frame(cx);
    assert!(!writing(&app, cx), "Enter started no write");
    assert_eq!(offered(cx, "Stage"), Some(true), "the menu stays open");
    let staged = committing_git(&repository, &["diff", "--cached", "--name-only"]);
    assert!(
        staged.status.success() && staged.stdout.is_empty(),
        "nothing staged: {}",
        String::from_utf8_lossy(&staged.stdout)
    );

    let pointer = pointer + point(px(1.), px(0.));
    cx.simulate_mouse_move(pointer, None, Modifiers::default());
    next_frame(cx);
    assert_eq!(notes_lit(cx), ["Stage"], "the moved pointer lights Stage");
    cx.update(|window, cx| crate::appearance::apply_text_sizes(13, 12, window, cx));
}

/// The keyboard's cursor on Discard changes… in
/// [`notes_menu_on_discard`], the pointer then resting on the menu where
/// no row lies, between two rows or below the last, and where Stage
/// arrives as the menu moves down with its row: the cursor stays on
/// Discard changes… and Enter opens its confirmation. The pointer that
/// moved after the keys lets GPUI report the row that arrives under it
/// hovered, and upstream gave that row the selection, taking it from the
/// keyboard's cursor on the discard the keys had chosen.
#[gpui::test]
async fn a_menu_that_moves_under_the_resting_pointer_keeps_the_keyboards_cursor(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, cx, repository, row, pitch, _) = notes_menu_on_discard(cx).await;
    let stage = cx.debug_bounds(NOTES_STAGE).expect("Stage drawn");
    let rows = crate::views::tests::menu_rows(cx, &NOTES_ITEMS);
    let x = stage.center().x;
    let pointer = (0..)
        .map(|step| point(x, stage.top() + pitch + px(step as f32 * 0.5)))
        .take_while(|at| at.y < stage.bottom() + pitch)
        .find(|at| rows.iter().all(|(_, item)| !item.contains(at)))
        .unwrap_or_else(|| {
            panic!("a place on no row where Stage arrives: {rows:?}, a pitch of {pitch:?}")
        });
    let last = rows
        .iter()
        .map(|(_, item)| item.bottom())
        .fold(
            stage.bottom(),
            |last, bottom| if bottom > last { bottom } else { last },
        );
    assert!(
        pointer.y < last + px(4.),
        "the pointer {pointer:?} on the menu, above its padding's end below {last:?}"
    );
    cx.simulate_mouse_move(pointer, None, Modifiers::default());
    next_frame(cx);
    assert_eq!(
        cursor_among(cx, &NOTES_ITEMS),
        ["Discard changes…"],
        "the pointer resting on no row leaves the cursor on Discard changes…"
    );

    let moved = a1_arrives_above(&app, cx, &repository, row, pitch);
    assert!(
        moved.contains(&pointer),
        "Stage {moved:?} under the pointer {pointer:?}"
    );
    assert_eq!(
        cursor_among(cx, &NOTES_ITEMS),
        ["Discard changes…"],
        "the cursor stays on Discard changes…"
    );
    assert_eq!(
        notes_lit(cx),
        ["Discard changes…"],
        "only the cursor lights"
    );
    cx.simulate_keystrokes("enter");
    cx.executor().run_until_parked();
    next_frame(cx);
    // Discard changes… reads the change before its confirmation asks,
    // so Enter leaves that review preparing or its dialog shown.
    let busy = app.read_with(cx, |app, _| app.operation_busy);
    let shown = cx.update(|window, cx| window.has_active_dialog(cx));
    assert!(
        busy == Some("Reviewing file changes…") || shown,
        "Enter opened Discard changes…'s confirmation, busy with {busy:?}"
    );
    let staged = committing_git(&repository, &["diff", "--cached", "--name-only"]);
    assert!(
        staged.status.success() && staged.stdout.is_empty(),
        "nothing staged: {}",
        String::from_utf8_lossy(&staged.stdout)
    );
    cx.update(|window, cx| crate::appearance::apply_text_sizes(13, 12, window, cx));
}

/// A working row's keyboard menu closes, focus on the list, as soon as a
/// status read moves the selection off its row, as one that finds gamma
/// staged outside the app moves it to gamma's Staged row; a read that
/// keeps the selection on its row leaves focus in the menu. The rows the
/// read brings are held here, so the menu's own row, which they take
/// away, cannot close it first: kept focused, it stayed over a row the
/// selection had left until they landed.
#[gpui::test]
async fn a_keyboard_menu_closes_as_the_selection_leaves_its_row(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = six_files_for_menus(cx).await;
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let list = app.read_with(cx, |app, _| app.file_focus.clone());
    let menu_focused = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            app.read(cx)
                .file_menu
                .as_ref()
                .is_some_and(|menu| menu.has_focus(window, cx))
        })
    };
    let gamma = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| {
            let index = app.working_selected.expect("a selection").0;
            app.work_status.as_ref().expect("a status").entries[index]
                .path
                .clone()
        })
    };
    open_row_menu(&app, cx, "gamma.txt", Opening::Keyboard);
    let reread = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)))
    };
    // A read that leaves gamma unstaged selects its row again.
    reread(cx);
    crate::views::tests::settle(&app, cx).await;
    crate::path_filter::filters_land(&app, cx);
    assert!(
        menu_focused(cx),
        "the read kept the selection on the menu's row"
    );
    let filter = app.update(cx, |app, _| app.file_paths.executor().hold());
    fixture_git(&repository, &["add", "gamma.txt"]);
    reread(cx);
    crate::views::tests::settle(&app, cx).await;
    assert_eq!(
        app.read_with(cx, |app, _| app.working_selected.map(|(_, area)| area)),
        Some(ChangeArea::Staged),
        "the selection moved to gamma's Staged row"
    );
    assert_eq!(gamma(cx), PathBuf::from("gamma.txt"));
    assert!(
        app.read_with(cx, |app, _| app.file_menu.is_none()),
        "the menu closed as the selection left its row"
    );
    assert!(
        cx.update(|window, _| list.is_focused(window)),
        "focus is on the list"
    );
    drop(filter);
    crate::path_filter::filters_land(&app, cx);
}
