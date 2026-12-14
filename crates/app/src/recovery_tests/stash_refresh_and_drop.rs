use super::*;
use ::core::prelude::v1::test;

/// Actions → Browse stashes…, then Escape: focus lands on the Actions
/// button with its ring drawn, whether the keyboard or the pointer opened
/// the menu. The item's handler runs on the menu, so Stashes recorded the
/// menu's focus as its opener and the menu went as the item finished:
/// Escape focused nothing, and no key reached anything until a click.
#[gpui::test]
async fn stashes_from_the_actions_menu_closes_back_to_actions(cx: &mut gpui_kit::TestAppContext) {
    use crate::tags::tests::{draw, tagged_repository, window};
    use gpui_kit::Modifiers;
    const BROWSE: &str = "menu-item: Browse stashes… · MenuItem";
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    save_stash(&repo, "kept for later");
    let (app, cx) = window(cx, &repo);
    cx.update(|_, cx| {
        crate::shortcuts::bind_keys(cx);
        crate::native_accessibility::bind_keys(cx);
        appearance::ThemeChoice::Midnight.apply(None, cx);
    });
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    crate::views::tests::settle(&app, cx).await;
    draw(cx);
    let actions = |cx: &mut VisualTestContext| {
        cx.debug_bounds("working-recovery-menu")
            .expect("the Actions menu")
    };
    let ringed = |cx: &mut VisualTestContext| {
        let button = actions(cx);
        !appearance::painted_button(cx, button).1.is_empty()
    };
    // A whole press: the keyboard's click waits for the key up.
    let press = |cx: &mut VisualTestContext, key: &str| {
        let keystroke =
            gpui::Keystroke::parse_with_os(key, crate::shortcuts::host_os()).expect("a keystroke");
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
        draw(cx);
    };

    for by_key in [true, false] {
        let at = if by_key {
            "from the keyboard"
        } else {
            "from the pointer"
        };
        if by_key {
            for _ in 0..64 {
                if ringed(cx) {
                    break;
                }
                cx.update(|window, cx| window.focus_next(cx));
                draw(cx);
            }
            assert!(ringed(cx), "{at}: keyboard focus reaches Actions");
            press(cx, "enter");
            draw(cx);
            // The keyboard's cursor opens on the first action.
            press(cx, "enter");
        } else {
            // A Button refuses focus on mouse down, so focus stays on the
            // list while the pointer opens the menu.
            let list = app.read_with(cx, |app, _| app.focus.clone());
            cx.update(|window, cx| window.focus(&list, cx));
            draw(cx);
            assert!(!ringed(cx), "{at}: Actions holds no focus yet");
            let trigger = actions(cx).center();
            cx.simulate_click(trigger, Modifiers::default());
            draw(cx);
            let item = cx
                .debug_bounds(BROWSE)
                .expect("the menu offers Browse stashes…")
                .center();
            cx.simulate_click(item, Modifiers::default());
        }
        draw(cx);
        let browser = app
            .read_with(cx, |app, _| app.recovery.browser.clone())
            .and_then(|browser| browser.upgrade())
            .unwrap_or_else(|| panic!("{at}: Stashes opened"));
        StashBrowser::lands(&browser, cx);
        drop(browser);
        cx.simulate_keystrokes("escape");
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(400));
        draw(cx);
        assert!(
            !cx.update(|window, cx| window.has_active_dialog(cx)),
            "{at}: Escape closes Stashes"
        );
        assert!(ringed(cx), "{at}: focus is on Actions, its ring drawn");
    }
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

/// QA-109: with `stash@{1}` selected and a stash saved from a terminal,
/// the Refresh key, and the Refresh control alike, say one result: the
/// refresh's sentence, which names where the selected stash now stands.
/// The row keeps its node and its name as the selection follows it, so
/// the AT-SPI adapter reports no rename of it, which Orca 51.1 spoke 12
/// ms after the sentence ("On main: Stash 2: notes edit · stash@{2}").
#[gpui::test]
async fn a_refresh_that_renumbers_the_selected_stash_says_it_once_by_key(
    cx: &mut gpui_kit::TestAppContext,
) {
    refresh_that_renumbers_the_selected_stash(cx, "key").await;
}

/// As [`a_refresh_that_renumbers_the_selected_stash_says_it_once_by_key`],
/// with the dialog's Refresh control clicked.
#[gpui::test]
async fn a_refresh_that_renumbers_the_selected_stash_says_it_once_by_click(
    cx: &mut gpui_kit::TestAppContext,
) {
    refresh_that_renumbers_the_selected_stash(cx, "click").await;
}

async fn refresh_that_renumbers_the_selected_stash(cx: &mut gpui_kit::TestAppContext, press: &str) {
    use crate::copy_feedback::tests::announced;
    use crate::native_accessibility::written;
    use crate::tags::tests::draw;
    let fixture = tempfile::tempdir().unwrap();
    let (repo, browser, cx) = stashes_saved(cx, fixture.path(), &["one", "two", "three"]);
    select_row(&browser, 1, cx);
    draw(cx);
    let (id, oid) = browser.read_with(cx, |this, _| {
        let stash = &this.page.as_ref().expect("the list").entries[1];
        assert_eq!(stash.selector, "stash@{1}");
        (stash_row_id(stash).to_string(), stash.oid.clone())
    });
    let name = |cx: &mut VisualTestContext| {
        written::forget();
        draw(cx);
        written::get(&id).and_then(|written| written.node.label().map(str::to_owned))
    };
    let before = name(cx).expect("the selected row writes its node");
    let mut heard = Heard::start(cx);

    save_stash(&repo, "four");
    if press == "key" {
        press_refresh(cx);
    } else {
        crate::copy_feedback::tests::click(cx, "refresh-stashes");
    }
    StashBrowser::lands(&browser, cx);
    draw(cx);
    assert_eq!(
        selected_stash(&browser, cx),
        (Some(2), Some(oid)),
        "{press}: the selection follows its stash"
    );
    assert_eq!(
        announced(cx).map(|(_, text)| text).as_deref(),
        Some("4 saved stashes, stash@{2} selected"),
        "{press}: the refresh's sentence names where it stands"
    );
    assert_eq!(
        name(cx).as_deref(),
        Some(before.as_str()),
        "{press}: the renumbered row keeps its name"
    );
    let (line, identity) = browser.read_with(cx, |this, _| {
        let stash = &this.page.as_ref().expect("the list").entries[2];
        (
            format!(
                "saved-stash-line-2: stash@{{2}} · {} · {}",
                short_oid(&stash.oid),
                short_date(stash.timestamp)
            ),
            format!("stash@{{2}} · {} · base ", short_oid(&stash.oid)),
        )
    });
    assert!(
        cx.debug_bounds(line.clone().leak()).is_some(),
        "{press}: its row still draws where it stands: {line}"
    );
    let detail = crate::native_accessibility::written::get("stash-detail-identity")
        .and_then(|written| written.node.value().map(str::to_owned))
        .expect("the detail's identity line");
    assert!(
        detail.starts_with(&identity),
        "{press}: and the detail's line says it: {detail}"
    );
    if let Some(said) = heard.next(cx) {
        assert_eq!(
            said,
            vec!["4 saved stashes, stash@{2} selected".to_owned()],
            "{press}: AT-SPI announces the sentence once"
        );
    }
    if let Some(renamed) = heard.renamed_items() {
        assert_eq!(renamed, Vec::<String>::new(), "{press}: and renames no row");
    }
}

#[track_caller]
fn refresh_key_stays_out(
    app: &Entity<GitTurtle>,
    repo: &GitRepository,
    cx: &mut VisualTestContext,
) {
    use crate::tags::tests::draw;
    draw(cx);
    assert!(
        cx.debug_bounds("operation-consequences").is_some(),
        "the confirmation is open"
    );
    let browser = app.read_with(cx, |app, _| app.recovery.browser.clone());
    assert!(
        browser.and_then(|browser| browser.upgrade()).is_none(),
        "Stashes closed before the confirmation opened, its browser with it"
    );
    save_stash(repo, "saved elsewhere");
    press_refresh(cx);
    draw(cx);
    assert!(
        !cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_open_stashes(window, cx))),
        "the key finds no Stashes to read"
    );
    assert!(
        cx.debug_bounds("operation-consequences").is_some(),
        "and the confirmation stays"
    );
    assert!(
        app.read_with(cx, |app, _| app.loading.is_none()),
        "and the page beneath reads nothing"
    );
}

/// Ctrl+R does nothing under Drop…'s confirmation, which Stashes closes
/// to open: the list cannot renumber behind its `stash@{n}`.
#[gpui::test]
async fn the_refresh_key_does_nothing_under_the_drop_confirmation(
    cx: &mut gpui_kit::TestAppContext,
) {
    use crate::tags::tests::draw;
    let fixture = tempfile::tempdir().unwrap();
    let (repo, app, browser, cx) = stashes_saved_app(cx, fixture.path(), &["first", "second"]);
    cx.simulate_resize(size(px(1480.), px(980.)));
    select_row(&browser, 0, cx);
    draw(cx);
    crate::copy_feedback::tests::click(cx, "drop-saved-stash");
    // The test's handle goes: in the app the dialog held the only one.
    drop(browser);
    refresh_key_stays_out(&app, &repo, cx);
}

/// Drop…'s confirmation cancelled after a terminal dropped that very
/// stash: Stashes opens again on its list as now read, nothing selected
/// and focus on the saved stashes, and says once "Saved stash no longer
/// listed", as Refresh says it. The selection was cleared with nothing
/// said. A press on the alert's backdrop cancels nothing: the kit's
/// alerts close only by a choice, Escape among them.
#[gpui::test]
async fn cancelling_drop_of_a_stash_gone_meanwhile_says_so_once(cx: &mut gpui_kit::TestAppContext) {
    cancel_drop_of_a_stash_gone_meanwhile(cx, "click").await;
}

/// As [`cancelling_drop_of_a_stash_gone_meanwhile_says_so_once`], with
/// Drop… pressed from the keyboard: focus starts on Drop…, which the
/// read that finds the stash gone no longer draws, and ends on the
/// saved stashes, the sentence said once.
#[gpui::test]
async fn cancelling_drop_of_a_stash_gone_meanwhile_by_key_says_so_once(
    cx: &mut gpui_kit::TestAppContext,
) {
    cancel_drop_of_a_stash_gone_meanwhile(cx, "key").await;
}

async fn cancel_drop_of_a_stash_gone_meanwhile(cx: &mut gpui_kit::TestAppContext, press: &str) {
    use crate::tags::tests::draw;
    let fixture = tempfile::tempdir().unwrap();
    let (repo, browser, cx) = stashes_saved(cx, fixture.path(), &["first", "second", "third"]);
    cx.simulate_resize(size(px(1480.), px(980.)));
    select_row(&browser, 1, cx);
    draw(cx);
    let selector = browser.read_with(cx, |this, _| {
        this.page.as_ref().expect("the list").entries[1]
            .selector
            .clone()
    });
    let confirming =
        |cx: &mut VisualTestContext| cx.debug_bounds("operation-consequences").is_some();
    if press == "key" {
        let drop_focus = cx.update(|_, cx| browser.read(cx).detail.focus("drop-saved-stash", cx));
        cx.update(|window, cx| window.focus(&drop_focus, cx));
        draw(cx);
        assert!(
            cx.update(|window, _| drop_focus.is_focused(window)),
            "focus starts on Drop…"
        );
        cx.simulate_keystrokes("enter");
        assert!(confirming(cx), "Enter on Drop… opens its confirmation");
        // The Enter comes up, as a press does.
        cx.simulate_event(gpui_kit::KeyUpEvent {
            keystroke: gpui_kit::Keystroke::parse("enter").unwrap(),
        });
    } else {
        crate::copy_feedback::tests::click(cx, "drop-saved-stash");
        assert!(confirming(cx), "a click on Drop… opens its confirmation");
    }
    cx.simulate_click(
        gpui_kit::point(px(4.), px(600.)),
        gpui_kit::Modifiers::default(),
    );
    draw(cx);
    assert!(
        confirming(cx),
        "{press}: a press on the backdrop cancels nothing"
    );
    crate::tags::tests::git(repo.path(), &["stash", "drop", "--quiet", &selector]);
    let mut heard = Heard::start(cx);
    cx.simulate_keystrokes("escape");
    assert!(!confirming(cx), "{press}: Escape closes the confirmation");
    StashBrowser::lands(&browser, cx);
    let mut said = Vec::new();
    for _ in 0..3 {
        said.extend(heard.next(cx).unwrap_or_default());
    }
    assert_eq!(
        selected_stash(&browser, cx),
        (None, None),
        "{press}: the stash gone, nothing is selected"
    );
    let list = browser.read_with(cx, |this, _| this.stash_focus.clone());
    assert!(
        cx.update(|window, _| list.is_focused(window)),
        "{press}: focus ends on the saved stashes"
    );
    if cfg!(target_os = "linux") {
        assert_eq!(
            said.iter()
                .filter(|line| line.contains("Saved stash no longer listed"))
                .count(),
            1,
            "{press}: said once: {said:?}"
        );
    } else {
        StashBrowser::lands(&browser, cx);
        draw(cx);
        assert_eq!(
            crate::copy_feedback::tests::announced(cx).map(|(_, said)| said),
            Some("Saved stash no longer listed".to_owned()),
            "{press}"
        );
    }
}

#[gpui::test]
async fn the_refresh_key_does_nothing_under_the_restore_review(cx: &mut gpui_kit::TestAppContext) {
    use crate::tags::tests::draw;
    let fixture = tempfile::tempdir().unwrap();
    let (repo, app, browser, cx) = stashes_saved_app(cx, fixture.path(), &["first", "second"]);
    cx.simulate_resize(size(px(1480.), px(980.)));
    select_row(&browser, 0, cx);
    draw(cx);
    crate::copy_feedback::tests::click(cx, "restore-saved-stash");
    recovery_lands(&app, cx);
    drop(browser);
    refresh_key_stays_out(&app, &repo, cx);
}
