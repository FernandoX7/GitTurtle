use super::*;
use ::core::prelude::v1::test;

#[test]
fn a_press_of_refresh_says_the_page_it_landed_on() {
    assert_eq!(spoken_page(0, None, 0), "No saved stashes");
    assert_eq!(spoken_page(0, None, 1), "1 saved stash");
    assert_eq!(spoken_page(0, None, 3), "3 saved stashes");
    // A page of one past the first, which once said "41 to 41".
    assert_eq!(spoken_page(40, None, 1), "Saved stash 41");
    assert_eq!(spoken_page(40, Some(80), 40), "Saved stashes 41 to 80");
    assert_eq!(spoken_page(0, Some(40), 40), "Saved stashes 1 to 40");
}

/// A saved stash stays selected by its stash commit as the list is read
/// again: Refresh after a stash saved from a terminal, which renumbers
/// the list, keeps the stash that was selected selected one row down,
/// its saved changes read again and its row's node the same, by the same
/// name; Refresh after it was dropped selects nothing. Refresh cleared
/// the selection, and the row's node took the stash that moved into its
/// `stash@{n}`.
#[gpui_kit::test]
async fn a_refresh_keeps_the_selected_stash_by_its_commit(cx: &mut gpui_kit::TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    let notes = repo.path().join("notes.txt");
    for message in ["first", "second"] {
        std::fs::write(&notes, message).unwrap();
        git(
            repo.path(),
            &["stash", "push", "--include-untracked", "-m", message],
        );
    }
    let (host, _root, cx) = window(cx, &repo);
    draw(cx);
    let stashes = open_stash_browser(&host, &repo, cx);
    landed(&stashes, cx, "saved-stash-row-1");
    cx.update(|window, cx| stashes.update(cx, |this, cx| this.select_stash(1, window, cx)));
    StashBrowser::lands(&stashes, cx);
    let selected = |cx: &mut VisualTestContext| {
        stashes.read_with(cx, |this, _| {
            let stash = this
                .selected
                .and_then(|index| this.page.as_ref()?.entries.get(index));
            (this.selected, stash.map(|stash| stash.oid.clone()))
        })
    };
    let (row, first) = selected(cx);
    assert_eq!(row, Some(1), "the first stash saved is selected");
    let oid = first.expect("the selected stash");
    // The accessibility node the stash's row writes, by the row's ID: its
    // stash commit, wherever its `stash@{n}` puts it.
    let id = stashes.read_with(cx, |this, _| {
        stash_row_id(&this.page.as_ref().expect("the list").entries[1]).to_string()
    });
    let node = |cx: &mut VisualTestContext| {
        written::forget();
        draw(cx);
        written::get(&id).and_then(|written| written.node.label().map(str::to_owned))
    };
    let named = node(cx).unwrap_or_else(|| panic!("the stash's row writes its node {id}"));
    assert_eq!(
        named,
        stash_row_name(
            &(host.clone() as Rc<dyn RecoveryHost>),
            &stashes.read_with(cx, |this, _| {
                this.page.as_ref().expect("the list").entries[1].clone()
            }),
        ),
        "named by its message, date and commit"
    );
    let (date, commit) = stashes.read_with(cx, |this, _cx| {
        let stash = &this.page.as_ref().expect("the list").entries[1];
        (
            host.short_date(stash.timestamp),
            crate::host::short_oid(&stash.oid),
        )
    });
    assert!(
        named.contains(": first · ") && named.ends_with(&format!(" · {date} · {commit}")),
        "message · date · short commit: {named}"
    );
    // Another saved from a terminal, above it.
    std::fs::write(&notes, "third").unwrap();
    git(
        repo.path(),
        &["stash", "push", "--include-untracked", "-m", "third"],
    );
    cx.update(|window, cx| stashes.update(cx, |this, cx| this.load_page(0, window, cx)));
    StashBrowser::lands(&stashes, cx);
    let (row, kept) = selected(cx);
    assert_eq!(
        row,
        Some(2),
        "the stash moved one row down and stays selected"
    );
    assert_eq!(kept, Some(oid.clone()), "by its commit");
    let renamed = node(cx).unwrap_or_else(|| panic!("the stash's row keeps its node {id}"));
    assert_eq!(
        renamed, named,
        "the row's node stays with the stash, renumbered, by the same name"
    );
    assert!(
        stashes.read_with(cx, |this, _| this
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.stash.oid == oid)),
        "its saved changes are read again"
    );
    git(repo.path(), &["stash", "drop", "-q", "stash@{2}"]);
    cx.update(|window, cx| stashes.update(cx, |this, cx| this.load_page(0, window, cx)));
    StashBrowser::lands(&stashes, cx);
    assert_eq!(
        selected(cx),
        (None, None),
        "a dropped stash leaves nothing selected"
    );
}

/// Focus on the chosen stash's inspection, which a cleared snapshot
/// stops drawing, moves to the stash list, the nearest control of the
/// same list still drawn, and never stays on a control no frame draws.
/// With Drop… focused in the footer beside the list, Refresh leaves the
/// list focused while Git reads it and once it lands, its stash's row
/// selected and shown; focus on Refresh itself stays where it is; and
/// with the saved files focused, Refresh after a terminal dropped the
/// stash leaves the list focused with nothing selected. Focus stayed on
/// the saved files and on Drop…, which no frame drew while the list was
/// read, and with the stash gone, on nothing the keys could reach.
#[gpui_kit::test]
async fn a_cleared_inspection_gives_its_focus_to_the_stash_list(cx: &mut gpui_kit::TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    let notes = repo.path().join("notes.txt");
    for message in ["first", "second", "third"] {
        std::fs::write(&notes, message).unwrap();
        git(
            repo.path(),
            &["stash", "push", "--include-untracked", "-m", message],
        );
    }
    let (host, _root, cx) = window(cx, &repo);
    // Beside the list, the restore actions are the detail's footer,
    // outside its scroll.
    cx.simulate_resize(size(px(1480.), px(980.)));
    draw(cx);
    let stashes = open_selected_stash(&host, &repo, cx).await;
    let (list, files) = stashes.read_with(cx, |this, _| {
        (this.stash_focus.clone(), this.file_focus.clone())
    });
    let on = |cx: &mut VisualTestContext, focus: &FocusHandle| {
        cx.update(|window, _| focus.is_focused(window))
    };
    let refresh = |cx: &mut VisualTestContext| {
        let held = stashes.read_with(cx, |this, _| this.metadata.hold());
        cx.update(|window, cx| stashes.update(cx, |this, cx| this.load_page(0, window, cx)));
        draw(cx);
        held
    };

    // Drop…, in the footer beside the list.
    tab_to(&stashes, "drop-saved-stash", cx);
    let held = refresh(cx);
    assert!(
        stashes.read_with(cx, |this, _| this.snapshot.is_none()),
        "the inspection is cleared while the list is read"
    );
    assert!(on(cx, &list), "the list takes focus while it is read");
    drop(held);
    StashBrowser::lands(&stashes, cx);
    assert!(on(cx, &list), "and keeps it once the list lands");
    assert_eq!(
        stashes.read_with(cx, |this, _| (this.selected, this.snapshot.is_some())),
        (Some(0), true),
        "its stash stays selected and inspected"
    );
    let (row, shown) = (
        cx.debug_bounds("saved-stash-row-0")
            .expect("its row is drawn"),
        cx.debug_bounds("stash-list").expect("the list is drawn"),
    );
    assert!(
        row.top() >= shown.top() - px(0.5) && row.bottom() <= shown.bottom() + px(0.5),
        "its row {row:?} is shown in the list {shown:?}"
    );

    // Focus outside the inspection, on Refresh, stays there.
    cx.simulate_keystrokes("shift-tab");
    draw(cx);
    let before = cx.update(|window, cx| window.focused(cx));
    let in_detail = cx.update(|window, cx| stashes.read(cx).detail.focused(window));
    assert!(
        before
            .as_ref()
            .is_some_and(|focus| *focus != list && *focus != files)
            && in_detail.is_none(),
        "Shift-Tab leaves the list for Refresh, outside the inspection"
    );
    let held = refresh(cx);
    drop(held);
    StashBrowser::lands(&stashes, cx);
    assert_eq!(
        cx.update(|window, cx| window.focused(cx)),
        before,
        "focus outside the inspection stays where it was"
    );

    // The saved files, with the stash dropped from a terminal.
    cx.update(|window, cx| window.focus(&files, cx));
    draw(cx);
    assert!(on(cx, &files), "the saved files hold focus");
    // A press on the inspection's text focuses nothing: the column that
    // tracks the inspection's focus never takes it.
    let name = cx
        .debug_bounds("stash-detail-name")
        .expect("the stash's name is drawn");
    cx.simulate_click(name.center(), Modifiers::none());
    draw(cx);
    assert!(
        on(cx, &files),
        "a press on the stash's name leaves focus on the saved files"
    );
    git(repo.path(), &["stash", "drop", "-q", "stash@{0}"]);
    let held = refresh(cx);
    assert!(
        on(cx, &list) && !on(cx, &files),
        "the list takes focus from the saved files while it is read"
    );
    drop(held);
    StashBrowser::lands(&stashes, cx);
    assert_eq!(
        stashes.read_with(cx, |this, _| (this.selected, this.snapshot.is_some())),
        (None, false),
        "the dropped stash leaves nothing selected"
    );
    assert!(on(cx, &list), "and the list keeps focus");
}

/// Refresh's answer lands though a stash is clicked while the list is
/// read: with a stash saved from a terminal since the list was read,
/// Refresh, its read held, then a click on the older stash's row, which
/// the list still draws, then the read let go. The list shows the three
/// stashes, and the stash clicked stays selected by its commit, one row
/// down, its saved changes shown, while a click on a stash the answer
/// no longer lists selects nothing, and one on a stash the answer lists
/// unchanged stays selected, its read landing rather than made again.
/// A stash chosen with Home while the list is read leaves the answer
/// to land as a click does. The click's read replaced the list's, so
/// Refresh's answer was dropped and the list kept the two stashes it
/// showed before.
#[gpui_kit::test]
async fn refresh_lands_past_a_stash_clicked_while_the_list_is_read(
    cx: &mut gpui_kit::TestAppContext,
) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    let notes = repo.path().join("notes.txt");
    for message in ["first", "second"] {
        std::fs::write(&notes, message).unwrap();
        git(
            repo.path(),
            &["stash", "push", "--include-untracked", "-m", message],
        );
    }
    let (host, _root, cx) = window(cx, &repo);
    draw(cx);
    let stashes = open_stash_browser(&host, &repo, cx);
    landed(&stashes, cx, "saved-stash-row-1");
    let listed = |cx: &mut VisualTestContext| {
        stashes.read_with(cx, |this, _| {
            let page = this.page.as_ref().expect("the list");
            let names: Vec<_> = page
                .entries
                .iter()
                .map(|stash| stash.name.clone())
                .collect();
            let selected = this.selected.and_then(|index| page.entries.get(index));
            (
                names,
                this.selected,
                selected.map(|stash| stash.oid.clone()),
                this.snapshot
                    .as_ref()
                    .map(|snapshot| snapshot.stash.oid.clone()),
            )
        })
    };
    let (names, _, _, _) = listed(cx);
    assert_eq!(names.len(), 2, "{names:?}");
    assert!(names[1].ends_with("first"), "{names:?}");
    let first = stashes.read_with(cx, |this, _| {
        this.page.as_ref().expect("the list").entries[1].oid.clone()
    });
    std::fs::write(&notes, "third").unwrap();
    git(
        repo.path(),
        &["stash", "push", "--include-untracked", "-m", "third"],
    );
    let held = stashes.read_with(cx, |this, _| this.metadata.hold());
    cx.update(|window, cx| stashes.update(cx, |this, cx| this.load_page(0, window, cx)));
    draw(cx);
    let row = cx
        .debug_bounds("saved-stash-row-1")
        .expect("the list still draws the older stash");
    cx.simulate_click(row.center(), Modifiers::none());
    drop(held);
    StashBrowser::lands(&stashes, cx);
    let (names, row, oid, shown) = listed(cx);
    assert_eq!(names.len(), 3, "Refresh's answer lands: {names:?}");
    assert!(names[0].ends_with("third"), "{names:?}");
    assert_eq!(row, Some(2), "the stash clicked moved one row down");
    assert_eq!(oid, Some(first.clone()), "and stays selected by its commit");
    assert_eq!(shown, Some(first.clone()), "its saved changes shown");
    assert!(
        cx.debug_bounds("saved-stash-row-2").is_some(),
        "its row is drawn"
    );

    // A click on a stash a terminal dropped meanwhile selects nothing
    // once the answer lands without it.
    git(repo.path(), &["stash", "drop", "-q", "stash@{0}"]);
    let held = stashes.read_with(cx, |this, _| this.metadata.hold());
    cx.update(|window, cx| stashes.update(cx, |this, cx| this.load_page(0, window, cx)));
    draw(cx);
    let row = cx
        .debug_bounds("saved-stash-row-0")
        .expect("the list still draws the dropped stash");
    cx.simulate_click(row.center(), Modifiers::none());
    drop(held);
    StashBrowser::lands(&stashes, cx);
    let (names, row, oid, shown) = listed(cx);
    assert_eq!(names.len(), 2, "Refresh's answer lands: {names:?}");
    assert_eq!(
        (row, oid, shown),
        (None, None, None),
        "a stash the answer no longer lists stays selected nowhere"
    );

    // A click on a stash the answer lists as the list drew it, by the
    // same `stash@{n}` and commit, stays selected, and its read, which
    // waited behind the list's, lands rather than being made again.
    let held = stashes.read_with(cx, |this, _| this.metadata.hold());
    cx.update(|window, cx| stashes.update(cx, |this, cx| this.load_page(0, window, cx)));
    draw(cx);
    let row = cx
        .debug_bounds("saved-stash-row-1")
        .expect("the list still draws the older stash");
    cx.simulate_click(row.center(), Modifiers::none());
    let clicked = stashes.read_with(cx, |this, _| this.generation);
    drop(held);
    StashBrowser::lands(&stashes, cx);
    let (names, row, oid, shown) = listed(cx);
    assert_eq!(names.len(), 2, "Refresh's answer lands: {names:?}");
    assert_eq!(row, Some(1), "the stash clicked stays selected");
    assert_eq!(oid, Some(first.clone()), "by its commit");
    assert_eq!(shown, Some(first), "its saved changes shown");
    assert_eq!(
        stashes.read_with(cx, |this, _| this.generation),
        clicked,
        "the click's read landed, never made again"
    );

    // A stash chosen from the keyboard while the list is read, with
    // another saved from a terminal since, leaves Refresh's answer to
    // land as a click does: Home on the rows the list still draws
    // chooses the newest, which the answer puts one row down.
    let second = stashes.read_with(cx, |this, _| {
        this.page.as_ref().expect("the list").entries[0].oid.clone()
    });
    std::fs::write(&notes, "fourth").unwrap();
    git(
        repo.path(),
        &["stash", "push", "--include-untracked", "-m", "fourth"],
    );
    let held = stashes.read_with(cx, |this, _| this.metadata.hold());
    cx.update(|window, cx| stashes.update(cx, |this, cx| this.load_page(0, window, cx)));
    draw(cx);
    cx.simulate_keystrokes("home");
    drop(held);
    StashBrowser::lands(&stashes, cx);
    let (names, row, oid, shown) = listed(cx);
    assert_eq!(names.len(), 3, "Refresh's answer lands: {names:?}");
    assert!(names[0].ends_with("fourth"), "{names:?}");
    assert_eq!(row, Some(1), "the stash chosen moved one row down");
    assert_eq!(
        oid,
        Some(second.clone()),
        "and stays selected by its commit"
    );
    assert_eq!(shown, Some(second), "its saved changes shown");
}

/// Whether the last frame drew the saved stashes' keyboard ring: its
/// 1 px accent edge, whole on all four sides of the list.
fn stash_list_ringed(cx: &mut VisualTestContext) -> bool {
    let accent = cx.read(|cx| gpui_kit::Hsla::from(rgb(palette(cx).accent)));
    let list = cx.debug_bounds("stash-list").expect("the list is drawn");
    painted_outlines(cx, accent)
        .into_iter()
        .find(|edge| {
            (edge.bounds.left() - list.left()).abs() <= px(1.)
                && (edge.bounds.top() - list.top()).abs() <= px(1.)
                && (edge.bounds.right() - list.right()).abs() <= px(1.)
                && (edge.bounds.bottom() - list.bottom()).abs() <= px(1.)
        })
        .is_some_and(|edge| edge.width == px(1.) && edge.whole)
}

/// Closes Stashes with Escape and finds focus back on `opener`.
fn closes_back_to(opener: &FocusHandle, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("escape");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(400));
    draw(cx);
    assert!(
        !cx.update(|window, cx| window.has_active_dialog(cx)),
        "Escape closes Stashes"
    );
    assert!(
        cx.update(|window, _| opener.is_focused(window)),
        "focus returns to the control that had it"
    );
}

/// Stashes opens with focus on its saved stashes, the first real stop,
/// the list's ring whole in the frame the dialog appears, and Escape
/// gives focus back to the control that had it. It once opened on the
/// dialog's shell, which draws nothing, so the keyboard started nowhere
/// visible.
#[gpui_kit::test]
async fn stashes_opens_on_its_saved_stashes_and_closes_back_to_the_opener(
    cx: &mut gpui_kit::TestAppContext,
) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    save_stash(&repo, "kept for later");
    let (_host, _root, browser, opener, cx) = opened_from_history(cx, &repo);
    let list = browser.read_with(cx, |this, _| this.stash_focus.clone());
    assert!(
        cx.update(|window, _| list.is_focused(window)),
        "the list holds focus as the dialog opens, before its first frame"
    );
    draw(cx);
    assert!(
        stash_list_ringed(cx),
        "the first frame draws the list's ring whole"
    );
    StashBrowser::lands(&browser, cx);
    assert!(
        cx.update(|window, _| list.is_focused(window)),
        "the saved stashes landing leaves focus on the list"
    );
    assert!(stash_list_ringed(cx), "and draws its ring whole");
    closes_back_to(&opener, cx);
}

/// With nothing saved, the read that opened Stashes moves focus from the
/// list, which holds no stash, to Refresh, the first control that can
/// take it, whose name carries the empty state's words, so that landing
/// reads them with no announcement of the automatic read's result.
#[gpui_kit::test]
async fn stashes_with_nothing_saved_moves_focus_to_refresh_and_reads_its_empty_state(
    cx: &mut gpui_kit::TestAppContext,
) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    let (_host, _root, browser, opener, cx) = opened_from_history(cx, &repo);
    let (list, refresh) = browser.read_with(cx, |this, _| {
        (this.stash_focus.clone(), this.refresh_focus.clone())
    });
    assert!(
        cx.update(|window, _| list.is_focused(window)),
        "the list holds focus until the read has found what is saved"
    );
    StashBrowser::lands(&browser, cx);
    assert!(
        cx.update(|window, _| refresh.is_focused(window)),
        "nothing saved moves focus to Refresh, the first control that can take it"
    );
    draw(cx);
    assert_eq!(
        browser
            .read_with(cx, |this, _| this.refresh_name())
            .as_ref(),
        concat!(
            "Refresh saved stashes. ",
            "No saved stashes · Save one from the Actions menu in Changes"
        ),
        "Refresh's name carries the empty state's words as focus lands on it"
    );
    assert!(
        cx.debug_bounds("stash-list-empty-line").is_some(),
        "the list still shows the empty state's words"
    );
    // The empty list is no stop: Tab from Refresh goes on to the
    // dialog's Close, and round to Refresh, never to the list.
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert!(
        cx.update(|window, _| !list.is_focused(window) && !refresh.is_focused(window)),
        "Tab moves from Refresh past the empty list"
    );
    assert!(
        cx.update(|window, cx| window.has_active_dialog(cx)),
        "Tab stays inside Stashes"
    );
    assert!(
        !stash_list_ringed(cx),
        "no ring is drawn around the empty list"
    );
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert!(
        cx.update(|window, _| refresh.is_focused(window)),
        "the next Tab comes round to Refresh"
    );
    assert!(
        announced(cx).is_none(),
        "the automatic read that opened Stashes announces nothing"
    );
    closes_back_to(&opener, cx);
}

/// Presses the window's Refresh key.
fn press_refresh(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-r"
    } else {
        "ctrl-r"
    });
}

/// Selects `row` of the open Stashes and lets its inspection land.
fn select_row(browser: &Entity<StashBrowser>, row: usize, cx: &mut VisualTestContext) {
    cx.update(|window, cx| browser.update(cx, |this, cx| this.select_stash(row, window, cx)));
    StashBrowser::lands(browser, cx);
}

/// The row selected in the open Stashes and its stash's commit.
fn selected_stash(
    browser: &Entity<StashBrowser>,
    cx: &mut VisualTestContext,
) -> (Option<usize>, Option<String>) {
    browser.read_with(cx, |this, _| {
        let stash = this
            .selected
            .and_then(|index| this.page.as_ref()?.entries.get(index));
        (this.selected, stash.map(|stash| stash.oid.clone()))
    })
}

/// Stashes honours the window's Refresh key: with a stash dropped
/// elsewhere, below the one selected, the list reads again while the
/// selected stash, its inspection and focus inside it stay, through the
/// read and after it, and nothing looks busy meanwhile. The key reached
/// no one under the dialog.
#[gpui_kit::test]
async fn the_refresh_key_keeps_the_stash_its_inspection_and_focus(
    cx: &mut gpui_kit::TestAppContext,
) {
    let fixture = tempfile::tempdir().unwrap();
    let (repo, _host, _root, browser, cx) = stashes_saved(cx, fixture.path(), &["first", "second"]);
    select_row(&browser, 0, cx);
    let (row, oid) = selected_stash(&browser, cx);
    assert_eq!(row, Some(0));
    let files = browser.read_with(cx, |this, _| this.file_focus.clone());
    cx.update(|window, cx| window.focus(&files, cx));
    draw(cx);

    git(repo.path(), &["stash", "drop", "stash@{1}"]);
    let held = browser.read_with(cx, |this, _| this.metadata.hold());
    press_refresh(cx);
    draw(cx);
    browser.read_with(cx, |this, _| {
        assert!(this.list_task.is_some(), "the key reads the list");
        assert!(this.snapshot.is_some(), "the inspection stays meanwhile");
        assert!(this.is_reading().is_none(), "nothing looks busy meanwhile");
    });
    assert!(
        cx.update(|window, _| files.is_focused(window)),
        "focus stays in the inspection while the list is read"
    );
    drop(held);
    StashBrowser::lands(&browser, cx);

    browser.read_with(cx, |this, _| {
        assert_eq!(this.page.as_ref().map(|page| page.entries.len()), Some(1));
        assert!(this.snapshot.is_some(), "the inspection stays");
    });
    assert_eq!(selected_stash(&browser, cx), (Some(0), oid));
    assert!(
        cx.update(|window, _| files.is_focused(window)),
        "focus stays where it was"
    );
}

/// A stash saved elsewhere renumbers the one selected: the key keeps it
/// selected by its commit one row down with its inspection and focus
/// inside it, nothing read again, and the inspection takes the entry the
/// list names it by now, which Drop… and Review restore… hand the core.
#[gpui_kit::test]
async fn the_refresh_key_follows_a_renumbered_stash(cx: &mut gpui_kit::TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let (repo, _host, _root, browser, cx) = stashes_saved(cx, fixture.path(), &["first", "second"]);
    select_row(&browser, 0, cx);
    let (_, oid) = selected_stash(&browser, cx);
    let files = browser.read_with(cx, |this, _| this.file_focus.clone());
    cx.update(|window, cx| window.focus(&files, cx));
    draw(cx);

    save_stash(&repo, "third");
    press_refresh(cx);
    StashBrowser::lands(&browser, cx);

    assert_eq!(selected_stash(&browser, cx), (Some(1), oid));
    browser.read_with(cx, |this, _| {
        let shown = this.snapshot.as_ref().expect("the inspection stays");
        let listed = &this.page.as_ref().expect("the list").entries[1];
        assert_eq!(shown.stash, *listed, "it takes the list's entry");
        assert_eq!(shown.stash.selector, "stash@{1}");
    });
    assert!(
        cx.update(|window, _| files.is_focused(window)),
        "focus stays in the inspection"
    );
}

/// The key reaches Stashes from where the dialog opens, its shell,
/// outside the browser's own controls, and leaves focus there.
#[gpui_kit::test]
async fn the_refresh_key_reaches_stashes_from_the_dialog_itself(cx: &mut gpui_kit::TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let (repo, _host, _root, browser, cx) = stashes_saved(cx, fixture.path(), &["first"]);
    let focused = cx.update(|window, cx| window.focused(cx));

    save_stash(&repo, "second");
    press_refresh(cx);
    StashBrowser::lands(&browser, cx);

    assert_eq!(
        browser.read_with(cx, |this, _| this.page.as_ref().map(|p| p.entries.len())),
        Some(2),
        "the saved stashes are read again"
    );
    assert_eq!(cx.update(|window, cx| window.focused(cx)), focused);
}

/// The key reads the page shown, so a stash selected on a later page
/// stays selected there; the Refresh control's first page would have
/// lost it.
#[gpui_kit::test]
async fn the_refresh_key_reads_the_page_shown(cx: &mut gpui_kit::TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let (_repo, _host, _root, browser, cx) =
        stashes_saved(cx, fixture.path(), &["one", "two", "three"]);
    cx.update(|window, cx| browser.update(cx, |this, cx| this.load_page(1, window, cx)));
    StashBrowser::lands(&browser, cx);
    select_row(&browser, 0, cx);
    let (_, oid) = selected_stash(&browser, cx);

    press_refresh(cx);
    StashBrowser::lands(&browser, cx);

    assert_eq!(browser.read_with(cx, |this, _| this.offset), 1);
    assert_eq!(selected_stash(&browser, cx), (Some(0), oid));
}

/// A page read again past the end of a list that has shrunk elsewhere
/// falls back to the first page rather than an empty list.
#[gpui_kit::test]
async fn the_refresh_key_past_the_end_shows_the_first_page(cx: &mut gpui_kit::TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let (_repo, _host, _root, browser, cx) = stashes_saved(cx, fixture.path(), &["one", "two"]);
    browser.update(cx, |this, _| this.offset = 5);

    press_refresh(cx);
    StashBrowser::lands(&browser, cx);

    browser.read_with(cx, |this, _| {
        assert_eq!(this.offset, 0);
        assert_eq!(this.page.as_ref().map(|page| page.entries.len()), Some(2));
    });
}

/// A stash a save elsewhere pushed onto the next page is followed there:
/// the quiet read keeps its inspection, focus inside it and a Review
/// restore… being prepared, on the page that now holds it. Only a stash
/// truly gone clears them: it was treated as gone from row 40 on, the
/// inspection cleared, focus moved to the list and the preparation
/// cancelled.
#[gpui_kit::test]
async fn the_refresh_key_follows_a_stash_across_pages(cx: &mut gpui_kit::TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let names: Vec<String> = (0..STASH_PAGE_SIZE).map(|n| format!("stash {n}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let (repo, host, _root, browser, cx) = stashes_saved(cx, fixture.path(), &names);
    // Row 39, the page's last and the oldest stash.
    select_row(&browser, STASH_PAGE_SIZE - 1, cx);
    let (_, oid) = selected_stash(&browser, cx);
    let files = browser.read_with(cx, |this, _| this.file_focus.clone());
    cx.update(|window, cx| window.focus(&files, cx));
    draw(cx);
    // Review restore…'s preparation, held on the operation executor.

    let held = host.hold_operations();
    cx.update(|window, cx| browser.update(cx, |this, cx| this.invoke_restore(window, cx)));
    assert!(browser.read_with(cx, |this, _| this.restoring.is_some()));

    save_stash(&repo, "pushes it over");
    press_refresh(cx);
    StashBrowser::lands(&browser, cx);

    browser.read_with(cx, |this, _| {
        assert_eq!(this.offset, STASH_PAGE_SIZE, "the page that holds it now");
        assert!(this.snapshot.is_some(), "the inspection stays");
        assert_eq!(
            this.snapshot
                .as_ref()
                .map(|shown| shown.stash.selector.clone()),
            Some(format!("stash@{{{STASH_PAGE_SIZE}}}")),
            "it takes the name the list gives it now"
        );
        assert!(this.restoring.is_some(), "the preparation is not cancelled");
    });
    assert_eq!(selected_stash(&browser, cx), (Some(0), oid));
    assert!(
        cx.update(|window, _| files.is_focused(window)),
        "focus stays in the inspection"
    );
    draw(cx);
    assert_eq!(
        announced(cx).map(|(_, text)| text).as_deref(),
        Some("Saved stash 41, stash@{40} selected"),
        "a page past the first holding one stash says that stash in words"
    );
    written::forget();
    draw(cx);
    assert_eq!(
        written::get("stash-list-heading")
            .and_then(|heading| heading.node.value().map(str::to_owned))
            .as_deref(),
        Some("Saved work · stash 41"),
        "the heading names that stash's place, not a range of one or a count"
    );

    // Truly gone, it is no longer selected.
    cx.update(|_, cx| browser.update(cx, |this, cx| this.cancel_restore(cx)));
    drop(held);
    git(
        repo.path(),
        &["stash", "drop", &format!("stash@{{{STASH_PAGE_SIZE}}}")],
    );
    press_refresh(cx);
    StashBrowser::lands(&browser, cx);
    browser.read_with(cx, |this, _| {
        assert_eq!(this.selected, None, "gone, nothing is selected");
        assert!(this.snapshot.is_none(), "its inspection goes");
    });
}

/// The selected stash stays in view as a stash saved elsewhere moves its
/// row, where the row was in view; a person who scrolled away from it is
/// not pulled back. The list moved its selection without scrolling, so a
/// row at the list's foot went below it.
#[gpui_kit::test]
async fn the_refresh_key_keeps_the_selected_stash_in_view(cx: &mut gpui_kit::TestAppContext) {
    use draw;
    let fixture = tempfile::tempdir().unwrap();
    let names: Vec<String> = (0..30).map(|n| format!("stash {n}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let (repo, _host, _root, browser, cx) = stashes_saved(cx, fixture.path(), &names);
    draw(cx);
    let row_height = browser.read_with(cx, |this, _| {
        let state = this.stash_scroll.0.borrow();
        let size = state.last_item_size.expect("the list is laid out");
        size.contents.height / 30.
    });
    let last = browser.read_with(cx, |this, _| {
        (0..30)
            .take_while(|row| this.stash_row_in_view(*row))
            .last()
    });
    let last = last.expect("rows in view");
    assert!(last + 1 < 30, "the list scrolls");
    select_row(&browser, last, cx);
    draw(cx);
    let offset = |cx: &mut VisualTestContext| {
        browser.read_with(cx, |this, _| {
            this.stash_scroll.0.borrow().base_handle.offset().y
        })
    };
    assert_eq!(offset(cx), px(0.), "resting at the top");

    save_stash(&repo, "pushes it down");
    press_refresh(cx);
    StashBrowser::lands(&browser, cx);
    draw(cx);
    assert_eq!(
        browser.read_with(cx, |this, _| this.selected),
        Some(last + 1),
        "the selection follows its stash"
    );
    assert!(
        browser.read_with(cx, |this, _| this.stash_row_in_view(last + 1)),
        "and the row stays in view"
    );
    assert!(offset(cx) < px(0.), "the list scrolled to keep it");

    // Scrolled away from the selected row, a refresh leaves the list alone.
    let away = point(px(0.), row_height * -3.);
    browser.update(cx, |this, _| {
        this.stash_scroll.0.borrow().base_handle.set_offset(away)
    });
    select_row(&browser, 0, cx);
    draw(cx);
    assert!(!browser.read_with(cx, |this, _| this.stash_row_in_view(0)));
    save_stash(&repo, "another");
    press_refresh(cx);
    StashBrowser::lands(&browser, cx);
    draw(cx);
    assert_eq!(browser.read_with(cx, |this, _| this.selected), Some(1));
    assert_eq!(offset(cx), away.y, "not pulled back");
}

/// A saved stash's message, which its row and the detail's title cut to
/// their width, is whole in a tooltip on each; neither had one.
#[gpui_kit::test]
async fn a_stash_message_is_whole_in_its_tooltips(cx: &mut gpui_kit::TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    // Past the detail's width in a 1,480 px window, where the title of
    // a message of about 75 characters stands whole.
    let long = "a saved stash whose message runs on well past what its row and title show, \
                and on past the detail's own width, with the files it saved, the base it was \
                saved on and the index beside it, in any window this test opens";
    let (_repo, _host, _root, browser, cx) = stashes_saved(cx, fixture.path(), &[long]);
    cx.simulate_resize(size(px(1480.), px(980.)));
    select_row(&browser, 0, cx);
    draw(cx);
    assert_eq!(
        hovered_tooltips(cx, "saved-stash-message-0"),
        1,
        "the row's message"
    );
    assert_eq!(
        hovered_tooltips(cx, "stash-detail-name"),
        1,
        "the detail's title"
    );
}

/// A stash row's message has a tooltip only where the row cuts it: the
/// same message, cut beside the detail in the 255 px list of a 1,480 ×
/// 980 window, is whole in the list stacked across a 461 × 490 window,
/// where a hover shows nothing, and the hover answers for the line laid
/// out last as the window changes. Every row's message had a tooltip,
/// repeating a message the row showed whole.
#[gpui_kit::test]
async fn a_stash_rows_message_has_a_tooltip_only_where_the_row_cuts_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    let fixture = tempfile::tempdir().unwrap();
    let message = "parser: keep each token's span";
    let (_repo, _host, _root, browser, cx) = stashes_saved(cx, fixture.path(), &[message]);
    cx.simulate_resize(size(px(1480.), px(980.)));
    select_row(&browser, 0, cx);
    draw(cx);
    assert_eq!(
        hovered_tooltips(cx, "saved-stash-message-0"),
        1,
        "cut beside the detail"
    );
    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
    assert_eq!(
        hovered_tooltips(cx, "saved-stash-message-0"),
        0,
        "whole across the stacked list"
    );
    cx.simulate_resize(size(px(1480.), px(980.)));
    draw(cx);
    assert_eq!(
        hovered_tooltips(cx, "saved-stash-message-0"),
        1,
        "and cut again beside the detail"
    );
}

/// The detail's title has a tooltip only where its room cuts it, as a
/// row's message does: a short message, whole in the title of a 1,480 ×
/// 980 window, shows nothing on a hover, and a long one, cut there,
/// shows its whole text. The title's tooltip once showed always,
/// repeating a title drawn whole.
#[gpui_kit::test]
async fn the_stash_titles_tooltip_shows_only_where_the_title_is_cut(
    cx: &mut gpui_kit::TestAppContext,
) {
    let fixture = tempfile::tempdir().unwrap();
    // Past the detail's width in a 1,480 px window, where the title of
    // a message of about 75 characters stands whole.
    let long = "a saved stash whose message runs on well past what its row and title show, \
                and on past the detail's own width, with the files it saved, the base it was \
                saved on and the index beside it, in any window this test opens";
    let (_repo, _host, _root, browser, cx) = stashes_saved(cx, fixture.path(), &["short", long]);
    cx.simulate_resize(size(px(1480.), px(980.)));
    // The newest stash, `long`, is listed first.
    select_row(&browser, 1, cx);
    draw(cx);
    assert_eq!(
        hovered_tooltips(cx, "stash-detail-name"),
        0,
        "a title drawn whole"
    );
    select_row(&browser, 0, cx);
    draw(cx);
    assert_eq!(
        hovered_tooltips(cx, "stash-detail-name"),
        1,
        "a title cut to its room"
    );
}

/// The Stashes Refresh control does what the key does: it reads the
/// page shown and keeps the selected stash, its inspection and focus
/// inside it. It read the first page and blanked the detail.
#[gpui_kit::test]
async fn the_refresh_control_does_what_the_key_does(cx: &mut gpui_kit::TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let (_repo, _host, _root, browser, cx) =
        stashes_saved(cx, fixture.path(), &["one", "two", "three"]);
    cx.update(|window, cx| browser.update(cx, |this, cx| this.load_page(1, window, cx)));
    StashBrowser::lands(&browser, cx);
    select_row(&browser, 0, cx);
    let (_, oid) = selected_stash(&browser, cx);
    let files = browser.read_with(cx, |this, _| this.file_focus.clone());
    cx.update(|window, cx| window.focus(&files, cx));
    draw(cx);

    click(cx, "refresh-stashes");
    StashBrowser::lands(&browser, cx);

    browser.read_with(cx, |this, _| {
        assert_eq!(this.offset, 1, "the page shown is read again");
        assert!(this.snapshot.is_some(), "the inspection stays");
    });
    assert_eq!(selected_stash(&browser, cx), (Some(0), oid));
    assert!(cx.update(|window, _| files.is_focused(window)));
}

/// Drop… pressed again before the read a cancelled Drop… owes has been
/// made: the owed read goes with the close, as what it would say does,
/// so nothing reads the list under the second confirmation. It
/// outlived the second Drop… and ran under its alert as the read before
/// it landed.
#[gpui_kit::test]
async fn a_second_drop_forgets_the_read_the_first_cancel_owed(cx: &mut gpui_kit::TestAppContext) {
    use draw;
    let fixture = tempfile::tempdir().unwrap();
    let (_repo, _host, _root, browser, cx) =
        stashes_saved(cx, fixture.path(), &["first", "second"]);
    cx.simulate_resize(size(px(1480.), px(980.)));
    select_row(&browser, 1, cx);
    draw(cx);
    let confirming =
        |cx: &mut VisualTestContext| cx.debug_bounds("operation-consequences").is_some();
    click(cx, "drop-saved-stash");
    assert!(confirming(cx), "Drop… opens its confirmation");
    // A read of the list that has not answered as Escape is pressed.
    let held = browser.read_with(cx, |this, _| this.metadata.hold());
    cx.update(|window, cx| browser.update(cx, |this, cx| this.refresh_saved_stashes(window, cx)));
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(!confirming(cx), "Escape closes the confirmation");
    assert!(
        browser.read_with(cx, |this, _| this.read_owed),
        "the reopened Stashes owes a read after the one still running"
    );
    click(cx, "drop-saved-stash");
    assert!(confirming(cx), "Drop… opens its confirmation again");
    let reads = browser.read_with(cx, |this, _| this.list_generation);

    drop(held);
    for _ in 0..2 {
        browser.read_with(cx, |this, _| this.metadata.drain());
        draw(cx);
    }
    browser.read_with(cx, |this, _| {
        assert!(this.list_task.is_none(), "the running read has landed");
        assert_eq!(
            this.list_generation, reads,
            "and no read of the list starts under the confirmation"
        );
        assert!(!this.read_owed, "nothing is owed");
    });
    assert!(confirming(cx), "the confirmation stays");
}

/// Drop…'s confirmation cancelled while the list's read still runs, as
/// a Refresh pressed just before Drop… leaves it: Stashes lets that read
/// land, then reads again, so a stash saved from a terminal under the
/// confirmation is listed and the selected stash followed to where it
/// now stands. The reopen's read was skipped while another ran, and the
/// list showed the earlier read's answer.
#[gpui_kit::test]
async fn cancelling_drop_during_a_read_reads_again_after_it(cx: &mut gpui_kit::TestAppContext) {
    use draw;
    let fixture = tempfile::tempdir().unwrap();
    let (repo, _host, _root, browser, cx) = stashes_saved(cx, fixture.path(), &["first", "second"]);
    cx.simulate_resize(size(px(1480.), px(980.)));
    select_row(&browser, 1, cx);
    draw(cx);
    let oid = selected_stash(&browser, cx).1.expect("a stash selected");
    click(cx, "drop-saved-stash");
    assert!(
        cx.debug_bounds("operation-consequences").is_some(),
        "Drop… opens its confirmation"
    );
    // A read of the list answered on the browser's thread before the
    // terminal's save, its reply not yet handled as Escape is pressed.
    cx.update(|window, cx| browser.update(cx, |this, cx| this.refresh_saved_stashes(window, cx)));
    browser.read_with(cx, |this, _| this.metadata.drain());
    save_stash(&repo, "third");
    cx.simulate_keystrokes("escape");
    draw(cx);
    StashBrowser::lands(&browser, cx);
    StashBrowser::lands(&browser, cx);
    let listed = browser.read_with(cx, |this, _| {
        this.page.as_ref().expect("the list").entries.len()
    });
    assert_eq!(listed, 3, "the stash saved meanwhile is listed");
    assert_eq!(
        selected_stash(&browser, cx),
        (Some(2), Some(oid)),
        "the same stash stays selected where the save moved it"
    );
}

/// Ctrl+R stays with the dialog that holds focus. A rich preview's dialog
/// opens over a live Stashes, whose browser stays: with a PDF's Go to page
/// open the key reads no list behind it and says nothing over it, and
/// back in Stashes it works again.
#[gpui_kit::test]
async fn the_refresh_key_stays_with_a_dialog_over_stashes(cx: &mut gpui_kit::TestAppContext) {
    use draw;
    let fixture = tempfile::tempdir().unwrap();
    let (repo, _host, _root, browser, cx) = stashes_saved(cx, fixture.path(), &["first"]);
    cx.update(pdf_view::test_support::go_to_page);
    draw(cx);
    save_stash(&repo, "second");

    press_refresh(cx);
    draw(cx);
    browser.read_with(cx, |this, _| {
        assert!(this.list_task.is_none(), "the list behind it is not read");
        assert!(this.spoken_refresh.is_none(), "and no result is waiting");
    });
    StashBrowser::lands(&browser, cx);
    draw(cx);
    assert_eq!(
        browser.read_with(cx, |this, _| this.page.as_ref().map(|p| p.entries.len())),
        Some(1),
        "the rows behind it stay"
    );
    assert_eq!(announced(cx), None, "nothing is said over it");

    cx.update(|window, cx| window.close_dialog(cx));
    draw(cx);
    press_refresh(cx);
    StashBrowser::lands(&browser, cx);
    assert_eq!(
        browser.read_with(cx, |this, _| this.page.as_ref().map(|p| p.entries.len())),
        Some(2),
        "back in Stashes the key reads it"
    );
}

/// Which of a dialog's footer Buttons, by their selectors, holds focus in
/// the last frame drawn: the one the ring painted tight around, the kit
/// Button's ring drawn only on a focused Button, within the ring's room.
fn focused_footer_button(
    cx: &mut gpui_kit::VisualTestContext,
    buttons: &[&'static str],
) -> Option<&'static str> {
    let room = px(6.);
    let ringed: Vec<_> = buttons
        .iter()
        .copied()
        .filter(|selector| {
            let button = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} is drawn"));
            ring_around(cx, button).is_some_and(|ring| {
                button.left() - ring.bounds.left() <= room
                    && ring.bounds.right() - button.right() <= room
                    && button.top() - ring.bounds.top() <= room
                    && ring.bounds.bottom() - button.bottom() <= room
            })
        })
        .collect();
    assert!(ringed.len() <= 1, "one focused Button: {ringed:?}");
    ringed.first().copied()
}

/// A saved file reads the same text as Compare, so a side whose Git LFS
/// object could not be used says so here too: the read no longer fails
/// for it, and only the pointer's text was left to say anything.
#[gpui_kit::test]
async fn a_failing_lfs_side_says_why_in_stashes(cx: &mut gpui_kit::TestAppContext) {
    use written;
    let fixture = tempfile::tempdir().unwrap();
    let over_limit = format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize {}\n",
        "e".repeat(64),
        33 * 1024 * 1024
    );
    written::forget();
    let (_host, _root, _browser, cx) = stashed_sides(
        cx,
        fixture.path(),
        &[(
            "notes.txt",
            Some(over_limit.into_bytes()),
            Some(b"plain after\n".to_vec()),
        )],
        (1000., 680., 13),
        (0, "stash-lfs-failure"),
    );
    assert_eq!(
        written::get("stash-lfs-failure").map(|line| line.node.value().map(str::to_owned)),
        Some(Some(
            "Before: this Git LFS object is over the 32 MiB preview limit, so its pointer is \
             shown."
                .to_owned()
        )),
    );
    assert!(
        cx.debug_bounds("stash-lfs-failure")
            .is_some_and(|line| line.size.height > px(0.)),
        "the line is drawn"
    );
}

/// One press of Refresh speaks one result, politely, when its read has
/// landed, whatever the press changed: the list, the selected stash by
/// the name the list gives it now, or that it is no longer listed. A
/// read of the list no press asked for says nothing.
#[gpui_kit::test]
async fn the_refresh_key_says_what_it_found_once(cx: &mut gpui_kit::TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let (repo, _host, _root, browser, cx) =
        stashes_saved(cx, fixture.path(), &["one", "two", "three"]);
    select_row(&browser, 1, cx);
    draw(cx);

    press_refresh(cx);
    StashBrowser::lands(&browser, cx);
    draw(cx);
    let said = announced(cx).expect("the result is said");
    assert_eq!(said.1, "3 saved stashes, stash@{1} selected");
    draw(cx);
    assert_eq!(
        announced(cx).map(|said| said.0),
        Some(said.0),
        "once per landing"
    );

    // A read of the list no press asked for says nothing.
    cx.executor()
        .advance_clock(gitturtle_ui::copy_feedback::RESTORE_AFTER);
    draw(cx);
    cx.update(|window, cx| browser.update(cx, |this, cx| this.load_page(0, window, cx)));
    StashBrowser::lands(&browser, cx);
    draw(cx);
    assert_eq!(announced(cx), None, "an automatic read is silent");

    // Gone, it says so.
    select_row(&browser, 1, cx);
    git(repo.path(), &["stash", "drop", "stash@{1}"]);
    press_refresh(cx);
    StashBrowser::lands(&browser, cx);
    draw(cx);
    assert_eq!(
        announced(cx).map(|(_, text)| text).as_deref(),
        Some("Saved stash no longer listed")
    );
}

/// QA-109: Drop…'s confirmation, which Stashes closes to open, cancelled
/// by Escape or by its Cancel, opens Stashes again as it was, the same
/// stash selected with its inspection, and focus where the person acted:
/// on Drop… pressed from the keyboard, ringed in the first frame, or on
/// the saved stashes a click on Drop… left it on. A stash saved
/// meanwhile from a terminal is read as Stashes opens again, the stash
/// followed where it now stands and nothing said. Confirmed, the stash
/// is dropped and Stashes stays closed, as before. Escape landed on
/// History, the selection gone.
#[gpui_kit::test]
async fn cancelling_drop_returns_to_stashes_where_the_person_acted(
    cx: &mut gpui_kit::TestAppContext,
) {
    let fixture = tempfile::tempdir().unwrap();
    let (repo, host, _root, browser, cx) =
        stashes_saved(cx, fixture.path(), &["first", "second", "third"]);
    cx.simulate_resize(size(px(1480.), px(980.)));
    select_row(&browser, 1, cx);
    draw(cx);
    let oid = selected_stash(&browser, cx).1.expect("a stash selected");
    let open = |_cx: &mut VisualTestContext| {
        host.state
            .borrow()
            .active_stashes
            .borrow()
            .clone()
            .and_then(|browser| browser.upgrade())
    };
    let confirming =
        |cx: &mut VisualTestContext| cx.debug_bounds("operation-consequences").is_some();

    // From the keyboard: Drop… focused, Enter, then Escape.
    let drop_focus = cx.update(|_, cx| browser.read(cx).detail.focus("drop-saved-stash", cx));
    cx.update(|window, cx| window.focus(&drop_focus, cx));
    draw(cx);
    cx.simulate_keystrokes("enter");
    assert!(confirming(cx), "Enter on Drop… opens its confirmation");
    assert!(open(cx).is_none(), "Stashes closed for it");
    // The Enter comes up, as a press does.
    cx.simulate_event(gpui_kit::KeyUpEvent {
        keystroke: gpui_kit::Keystroke::parse("enter").unwrap(),
    });
    save_stash(&repo, "saved meanwhile");
    cx.simulate_keystrokes("escape");
    // The frame Escape draws.
    assert!(!confirming(cx), "Escape closes the confirmation");
    let again = open(cx).expect("Escape opens Stashes again");
    assert_eq!(again, browser, "on the browser it had");
    assert!(
        cx.update(|window, _| drop_focus.is_focused(window)),
        "focus is back on Drop…"
    );
    assert!(
        host.state
            .borrow()
            .focus_ring
            .as_ref()
            .is_some_and(|ring| ring.shows(&drop_focus)),
        "ringed in the first frame"
    );
    let button = cx.debug_bounds("drop-saved-stash").expect("Drop… is drawn");
    let room = cx.update(|window, _| window.viewport_size());
    assert!(
        button.left() >= px(0.)
            && button.top() >= px(0.)
            && button.right() <= room.width
            && button.bottom() <= room.height,
        "whole in the window {room:?}: {button:?}"
    );
    StashBrowser::lands(&browser, cx);
    draw(cx);
    assert_eq!(
        selected_stash(&browser, cx),
        (Some(2), Some(oid.clone())),
        "the same stash stays selected where the terminal's save moved it"
    );
    assert!(
        cx.update(|window, _| drop_focus.is_focused(window)),
        "focus stays on Drop… as the read lands"
    );
    assert!(
        browser.read_with(cx, |this, _| this.snapshot.is_some()),
        "with its inspection"
    );
    assert_eq!(announced(cx), None, "and nothing is said");

    // By the pointer: the click leaves focus on the saved stashes, and
    // the confirmation's Cancel brings it back there.
    let list = browser.read_with(cx, |this, _| this.stash_focus.clone());
    cx.update(|window, cx| window.focus(&list, cx));
    draw(cx);
    click(cx, "drop-saved-stash");
    assert!(confirming(cx), "a click on Drop… opens its confirmation");
    click(cx, "dialog-cancel: Cancel");
    assert!(!confirming(cx), "Cancel closes the confirmation");
    assert_eq!(open(cx), Some(browser.clone()), "Stashes is open again");
    assert!(
        cx.update(|window, _| list.is_focused(window)),
        "focus is back on the saved stashes"
    );
    assert!(
        host.state
            .borrow()
            .focus_ring
            .as_ref()
            .is_some_and(|ring| ring.shows(&list)),
        "ringed in the first frame, as Stashes opens"
    );
    StashBrowser::lands(&browser, cx);
    draw(cx);
    assert_eq!(selected_stash(&browser, cx), (Some(2), Some(oid.clone())));
    assert!(
        cx.update(|window, _| list.is_focused(window)),
        "focus stays on the saved stashes as the read lands"
    );

    // Confirmed: the stash is dropped and Stashes stays closed.
    click(cx, "drop-saved-stash");
    assert!(confirming(cx));
    drop(browser);
    cx.simulate_keystrokes("enter");
    recovery_lands(&host, cx);
    assert!(!confirming(cx), "the confirmation closes");
    assert!(open(cx).is_none(), "and Stashes stays closed");
    let executed = host.state.borrow().executed_writes.clone();
    assert_eq!(executed.len(), 1);
    assert!(
        matches!(
            &executed[0],
            (gitturtle_core::WriteCommand::Recovery(cmd), "Drop stash")
                if matches!(cmd.as_ref(), gitturtle_core::RecoveryCommand::DropStash { stash } if stash.oid == oid)
        ),
        "Drop stash write command targets the selected stash: {executed:?}"
    );
}

/// Drop…'s confirmation cancelled the other ways: its Cancel pressed by a
/// held Enter after Drop… was pressed from the keyboard, and Escape after
/// a click on Drop…. Stashes opens again on the same stash, with focus on
/// Drop… for the key and on the saved stashes for the click; the held
/// Enter's repeats press nothing Stashes gives focus to, neither Drop…,
/// which would ask again, nor Review restore…. A stash dropped from a
/// terminal meanwhile is read as Stashes opens again, the selected stash
/// followed where it now stands.
#[gpui_kit::test]
async fn cancelling_drop_by_a_held_enter_or_after_a_click_returns_to_stashes(
    cx: &mut gpui_kit::TestAppContext,
) {
    fn key_down(cx: &mut VisualTestContext, is_held: bool) {
        cx.simulate_event(gpui_kit::KeyDownEvent {
            keystroke: gpui_kit::Keystroke::parse("enter").unwrap(),
            is_held,
            prefer_character_input: false,
        });
        draw(cx);
    }
    let fixture = tempfile::tempdir().unwrap();
    let (repo, host, _root, browser, cx) =
        stashes_saved(cx, fixture.path(), &["first", "second", "third"]);
    cx.simulate_resize(size(px(1480.), px(980.)));
    select_row(&browser, 1, cx);
    draw(cx);
    let oid = selected_stash(&browser, cx).1.expect("a stash selected");
    let open = |_cx: &mut VisualTestContext| {
        host.state
            .borrow()
            .active_stashes
            .borrow()
            .clone()
            .and_then(|browser| browser.upgrade())
    };
    let confirming =
        |cx: &mut VisualTestContext| cx.debug_bounds("operation-consequences").is_some();

    // From the keyboard: Drop…, then a held Enter on the Cancel.
    let drop_focus = cx.update(|_, cx| browser.read(cx).detail.focus("drop-saved-stash", cx));
    cx.update(|window, cx| window.focus(&drop_focus, cx));
    draw(cx);
    cx.simulate_keystrokes("enter");
    assert!(confirming(cx), "Enter on Drop… opens its confirmation");
    // The Enter that opened it comes up, as a press does.
    cx.simulate_event(gpui_kit::KeyUpEvent {
        keystroke: gpui_kit::Keystroke::parse("enter").unwrap(),
    });
    cx.simulate_keystrokes("tab");
    draw(cx);
    let cancel = cx.debug_bounds("dialog-cancel: Cancel").expect("Cancel");
    assert_eq!(
        focused_footer_button(cx, &["dialog-cancel: Cancel", "dialog-ok: Drop stash"]),
        Some("dialog-cancel: Cancel"),
        "Tab reaches Cancel"
    );
    // The stash sits first once its newer one is dropped elsewhere.
    let newest = repo
        .stash_list(0, STASH_PAGE_SIZE)
        .expect("the stash list")
        .entries[0]
        .selector
        .clone();
    git(repo.path(), &["stash", "drop", "--quiet", &newest]);
    key_down(cx, false);
    assert!(
        !confirming(cx),
        "the held Enter's press cancels: {cancel:?}"
    );
    assert_eq!(open(cx), Some(browser.clone()), "Stashes opens again");
    assert!(
        cx.update(|window, _| drop_focus.is_focused(window)),
        "focus is back on Drop…"
    );
    key_down(cx, true);
    key_down(cx, true);
    cx.simulate_event(gpui_kit::KeyUpEvent {
        keystroke: gpui_kit::Keystroke::parse("enter").unwrap(),
    });
    draw(cx);
    assert!(
        !confirming(cx),
        "the held Enter's repeats press neither Drop… nor Review restore…"
    );
    assert_eq!(open(cx), Some(browser.clone()), "Stashes stays open");
    assert!(cx.update(|window, _| drop_focus.is_focused(window)));
    StashBrowser::lands(&browser, cx);
    draw(cx);
    assert_eq!(
        selected_stash(&browser, cx),
        (Some(0), Some(oid.clone())),
        "the same stash stays selected where the terminal's drop moved it"
    );

    // By the pointer: a click on Drop…, then Escape.
    let list = browser.read_with(cx, |this, _| this.stash_focus.clone());
    cx.update(|window, cx| window.focus(&list, cx));
    draw(cx);
    click(cx, "drop-saved-stash");
    assert!(confirming(cx), "a click on Drop… opens its confirmation");
    cx.simulate_keystrokes("escape");
    assert!(!confirming(cx), "Escape closes the confirmation");
    assert_eq!(open(cx), Some(browser.clone()), "Stashes is open again");
    assert!(
        cx.update(|window, _| list.is_focused(window)),
        "focus is back on the saved stashes"
    );
    assert!(
        host.state
            .borrow()
            .focus_ring
            .as_ref()
            .is_some_and(|ring| ring.shows(&list)),
        "ringed in the first frame"
    );
    StashBrowser::lands(&browser, cx);
    draw(cx);
    assert_eq!(selected_stash(&browser, cx), (Some(0), Some(oid)));
}

/// Stashes opened again as Drop…'s confirmation is cancelled is drawn at
/// rest from its first frame, its title where a first open's entrance
/// ends, while a first open's first frame draws the title above that,
/// so the check tells the two apart. It slid in again as a new dialog;
/// read after frames that parking draws, the title stood at rest either
/// way.
#[gpui_kit::test]
async fn a_cancelled_drop_reopens_stashes_at_rest(cx: &mut gpui_kit::TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let (repo, host, _root, browser, cx) = stashes_saved(cx, fixture.path(), &["first", "second"]);
    cx.simulate_resize(size(px(1480.), px(980.)));
    let title = |cx: &mut VisualTestContext| {
        cx.debug_bounds("stashes-title")
            .expect("the title is drawn")
            .top()
    };
    let first_frame = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| window.draw(cx).clear(cx));
    };
    // Where the title stands once the entrance has ended.
    cx.update(|_, cx| cx.set_reduce_motion(true));
    draw(cx);
    let rest = title(cx);

    // A first open, with motion: its first frame draws the title higher.
    cx.update(|window, cx| window.close_dialog(cx));
    draw(cx);
    drop(browser);
    cx.update(|_, cx| cx.set_reduce_motion(false));
    let browser = cx.update(|window, cx| {
        let dyn_host: Rc<dyn RecoveryHost> = host.clone();
        let browser = cx.new(|cx| StashBrowser::new(dyn_host, repo.clone(), window, cx));
        let focus = browser.read(cx).stash_focus.clone();
        crate::test_support::show_stashes_dialog(
            &host.state,
            browser.clone(),
            &focus,
            false,
            window,
            cx,
        );
        browser
    });
    first_frame(cx);
    assert!(
        title(cx) < rest,
        "a first open's first frame draws the title above its rest"
    );
    cx.update(|_, cx| cx.set_reduce_motion(true));
    StashBrowser::lands(&browser, cx);
    select_row(&browser, 1, cx);
    draw(cx);
    cx.update(|_, cx| cx.set_reduce_motion(false));
    click(cx, "drop-saved-stash");
    assert!(
        cx.debug_bounds("operation-consequences").is_some(),
        "Drop… opens its confirmation"
    );

    // Escape, and the reopen's first frame, with nothing run between.
    cx.update(|window, cx| {
        window.dispatch_keystroke(gpui_kit::Keystroke::parse("escape").unwrap(), cx);
    });
    first_frame(cx);
    assert!(
        cx.debug_bounds("operation-consequences").is_none(),
        "Escape closes the confirmation"
    );
    assert_eq!(title(cx), rest, "the reopen's first frame draws it at rest");
    cx.update(|_, cx| cx.set_reduce_motion(true));
    StashBrowser::lands(&browser, cx);
}
