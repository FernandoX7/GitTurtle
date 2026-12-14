#[cfg(test)]
mod paused_refusals_and_reset;
#[cfg(test)]
mod stash_browser_layout;
#[cfg(test)]
mod stash_previews_and_focus;
#[cfg(test)]
mod stash_refresh_and_drop;
#[cfg(test)]
mod stash_restore_review;

pub(crate) use crate::host::RecoveryHost;
pub(crate) type Content = crate::host::ReviewContent;
pub(crate) use crate::recovery::{
    AmendForm, PAUSED_REFUSAL, RESTORE_PREPARING, RESTORE_PREPARING_NAME, RESTORE_UNEXPLAINED,
    STASH_CONTENT_FLOOR, STASH_PAGE_SIZE, StashArea, StashBrowser, amended_message,
    build_amend_dialog, list_key_selection, split_message, spoken_page, stash_row_id,
    stash_row_name,
};
pub(crate) use crate::test_support::{
    TestRecoveryHost, TestWindowRoot, assert_no_scroll_cue, assert_scroll_cue,
    decorated_patch_content, draw, git, hovered_tooltips, init_window, open_stash_browser,
    painted_fades, painted_fills, rendered, ring_around, scroll_down, set_interface_text_size,
    space, tagged_repository, view_node,
};
#[cfg(target_os = "linux")]
pub(crate) use crate::test_support::{assert_the_canvas_keeps_its_ring, content_mask, holds};
pub(crate) use gitturtle_core::{GitRepository, MAX_RECOVERY_MESSAGE_BYTES};
pub(crate) use gitturtle_prefs::CommitDraft;
#[cfg(target_os = "linux")]
pub(crate) use gitturtle_preview_ui::system_preview;
pub(crate) use gitturtle_preview_ui::{image_compare, pdf_view};
#[cfg(target_os = "linux")]
pub(crate) use gitturtle_ui::focus_reveal::{
    FocusReveal,
    tests::{Control, control},
};
pub(crate) use gitturtle_ui::{
    a11y::written,
    appearance::{self, PaletteExt as _, ThemeChoice, ThemeChoiceExt as _, palette},
    copy_feedback::test_probes::{alerted, announced, click},
    focus_reveal::tests::Painted,
    focus_ring::painted_outlines,
    scroll_cue::{SHORTEST_SCROLL_TRACK, ScrollCue},
    test_support::painted_edges,
};
pub(crate) use gpui_kit::{component::WindowExt as _, *};
pub(crate) use std::{rc::Rc, sync::Arc};
pub(crate) const BUSY_LOOK_DELAY: std::time::Duration = std::time::Duration::from_millis(200);

pub(super) fn window<'a>(
    cx: &'a mut gpui_kit::TestAppContext,
    repo: &GitRepository,
) -> (
    Rc<TestRecoveryHost>,
    Entity<TestWindowRoot>,
    &'a mut VisualTestContext,
) {
    let (root, cx) = init_window(cx);
    let host = TestRecoveryHost::rc(Some(repo.clone()));
    let (ring, active) = root.read_with(cx, |root, _| {
        (root.focus_ring.clone(), Rc::clone(&root.active_stashes))
    });
    {
        let mut state = host.state.borrow_mut();
        state.focus_ring = Some(ring);
        state.active_stashes = active;
    }
    (host, root, cx)
}

pub(super) type StashedFile<'a> = (&'a str, Option<Vec<u8>>, Option<Vec<u8>>);

#[cfg(target_os = "linux")]
pub(super) fn stashed<'a>(
    cx: &'a mut gpui_kit::TestAppContext,
    fixture: &std::path::Path,
    files: &[(&str, Vec<u8>, Vec<u8>)],
    at: (f32, f32, u8),
    chosen: (usize, &'static str),
) -> (
    Rc<TestRecoveryHost>,
    Entity<TestWindowRoot>,
    Entity<StashBrowser>,
    &'a mut VisualTestContext,
) {
    let files: Vec<_> = files
        .iter()
        .map(|(name, first, second)| (*name, Some(first.clone()), Some(second.clone())))
        .collect();
    stashed_sides(cx, fixture, &files, at, chosen)
}

pub(super) fn stashed_sides<'a>(
    cx: &'a mut gpui_kit::TestAppContext,
    fixture: &std::path::Path,
    files: &[StashedFile<'_>],
    (width, height, text): (f32, f32, u8),
    (chosen, drawn): (usize, &'static str),
) -> (
    Rc<TestRecoveryHost>,
    Entity<TestWindowRoot>,
    Entity<StashBrowser>,
    &'a mut VisualTestContext,
) {
    let repo = tagged_repository(fixture);
    for (name, first, _) in files {
        if let Some(first) = first {
            std::fs::write(repo.path().join(name), first).unwrap();
            git(repo.path(), &["add", name]);
        }
    }
    git(
        repo.path(),
        &["commit", "--quiet", "--allow-empty", "-m", "Add them"],
    );
    for (name, first, second) in files {
        let path = repo.path().join(name);
        match second {
            Some(second) => {
                std::fs::write(&path, second).unwrap();
                if first.is_none() {
                    git(repo.path(), &["add", name]);
                }
            }
            None => std::fs::remove_file(&path).unwrap(),
        }
    }
    git(repo.path(), &["stash", "push", "-m", "kept for later"]);
    let (host, root, cx) = window(cx, &repo);
    cx.update(|window, cx| {
        appearance::ThemeChoice::Midnight.apply(None, cx);
        appearance::apply_text_sizes(text, 12, window, cx);
    });
    cx.simulate_resize(size(px(width), px(height)));
    draw(cx);
    let browser = open_stash_browser(&host, &repo, cx);
    landed(&browser, cx, "saved-stash-row-0");
    let row = cx.debug_bounds("saved-stash-row-0").unwrap();
    cx.simulate_click(row.center(), Modifiers::none());
    landed(&browser, cx, "stash-file-0");
    cx.update(|window, cx| {
        browser.update(cx, |browser, cx| browser.select_file(chosen, window, cx))
    });
    landed(&browser, cx, drawn);
    (host, root, browser, cx)
}

pub(super) fn opened_from_history<'a>(
    cx: &'a mut gpui_kit::TestAppContext,
    repo: &GitRepository,
) -> (
    Rc<TestRecoveryHost>,
    Entity<TestWindowRoot>,
    Entity<StashBrowser>,
    FocusHandle,
    &'a mut VisualTestContext,
) {
    let (host, root, cx) = window(cx, repo);
    let opener = root.read_with(cx, |root, _| root.focus.clone());
    cx.update(|window, cx| window.focus(&opener, cx));
    draw(cx);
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
    (host, root, browser, opener, cx)
}

pub(super) fn stashes_saved<'a>(
    cx: &'a mut gpui_kit::TestAppContext,
    fixture: &std::path::Path,
    messages: &[&str],
) -> (
    GitRepository,
    Rc<TestRecoveryHost>,
    Entity<TestWindowRoot>,
    Entity<StashBrowser>,
    &'a mut VisualTestContext,
) {
    let repo = tagged_repository(fixture);
    for message in messages {
        save_stash(&repo, message);
    }
    let (host, root, cx) = window(cx, &repo);
    let browser = open_stash_browser(&host, &repo, cx);
    landed(&browser, cx, "saved-stash-row-0");
    cx.executor()
        .advance_clock(*gpui_kit::component::dialog::ANIMATION_DURATION);
    draw(cx);
    (repo, host, root, browser, cx)
}

pub(super) fn save_stash(repo: &GitRepository, message: &str) {
    std::fs::write(repo.path().join("notes.txt"), message).unwrap();
    git(
        repo.path(),
        &["stash", "push", "--include-untracked", "-m", message],
    );
}

#[track_caller]
pub(super) fn landed(
    browser: &Entity<StashBrowser>,
    cx: &mut VisualTestContext,
    selector: &'static str,
) {
    let reading = |cx: &mut VisualTestContext| {
        browser.read_with(cx, |browser, _| {
            browser.reading().is_some() || browser.preview_task.is_some()
        })
    };
    draw(cx);
    for _ in 0..3 {
        if !reading(cx) {
            break;
        }
        browser.read_with(cx, |browser, _| {
            browser.metadata.drain();
            browser.preview_worker.wait_idle();
        });
        draw(cx);
    }
    assert!(!reading(cx), "Stashes' reads landed");
    assert!(
        cx.debug_bounds(selector).is_some(),
        "Stashes drew {selector}"
    );
}

pub(super) fn two_stashes(repository: &std::path::Path) {
    git_identity(repository, &["reset", "-q", "--hard"]);
    std::fs::write(repository.join("notes.txt"), "base\n").unwrap();
    git_identity(repository, &["add", "notes.txt"]);
    git_identity(repository, &["commit", "-q", "-m", "notes"]);
    git_identity(repository, &["checkout", "-q", "-b", "side"]);
    std::fs::write(repository.join("side.txt"), "side\n").unwrap();
    git_identity(repository, &["add", "side.txt"]);
    git_identity(repository, &["commit", "-q", "-m", "side"]);
    git_identity(repository, &["checkout", "-q", "main"]);
    for (name, text_val) in [("Index only", "first\n"), ("Layout experiment", "second\n")] {
        std::fs::write(repository.join("notes.txt"), text_val).unwrap();
        git_identity(repository, &["stash", "push", "-q", "-m", name]);
    }
}

pub(super) fn git_identity(repository: &std::path::Path, arguments: &[&str]) {
    let identity = [
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
    ];
    git(repository, &[&identity[..], arguments].concat());
}

pub(super) async fn setup_two_stashes(
    cx: &mut gpui_kit::TestAppContext,
) -> (
    tempfile::TempDir,
    GitRepository,
    Rc<TestRecoveryHost>,
    Entity<TestWindowRoot>,
    Entity<StashBrowser>,
    &mut VisualTestContext,
) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    two_stashes(repo.path());
    let (host, root, cx) = window(cx, &repo);
    cx.simulate_resize(size(px(1480.), px(980.)));
    let stashes = open_stash_browser(&host, &repo, cx);
    landed(&stashes, cx, "saved-stash-row-0");
    let row = cx.debug_bounds("saved-stash-row-0").expect("first stash");
    cx.simulate_click(row.center(), Modifiers::none());
    landed(&stashes, cx, "restore-saved-stash");
    (fixture, repo, host, root, stashes, cx)
}

pub(super) fn recovery_lands(host: &TestRecoveryHost, cx: &mut VisualTestContext) {
    host.drain_operations();
    cx.executor().run_until_parked();
    draw(cx);
}

pub(super) fn tab_to(browser: &Entity<StashBrowser>, id: &'static str, cx: &mut VisualTestContext) {
    for _ in 0..40 {
        cx.simulate_keystrokes("tab");
        draw(cx);
        let focused = cx.update(|window, cx| browser.read(cx).detail.focused(window));
        if focused == Some(id.into()) {
            return;
        }
    }
    panic!("Tab never reached {id}");
}

pub(super) fn press_review_restore(browser: &Entity<StashBrowser>, cx: &mut VisualTestContext) {
    tab_to(browser, "restore-saved-stash", cx);
    space(cx);
}

pub(super) async fn open_selected_stash(
    host: &Rc<TestRecoveryHost>,
    repo: &GitRepository,
    cx: &mut VisualTestContext,
) -> Entity<StashBrowser> {
    let stashes = open_stash_browser(host, repo, cx);
    landed(&stashes, cx, "saved-stash-row-0");
    let row = cx
        .debug_bounds("saved-stash-row-0")
        .expect("the first stash");
    cx.simulate_click(row.center(), Modifiers::none());
    landed(&stashes, cx, "restore-saved-stash");
    stashes
}
