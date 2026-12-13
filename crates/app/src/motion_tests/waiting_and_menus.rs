use super::super::*;
use super::helpers::*;
use crate::views::tests::draw;
use crate::views::tests::fixture_git;
use crate::views::tests::history_script;
use crate::views::tests::history_window_from;
use crate::workspace::refusals::Refusal;
use core::prelude::v1::test;

/// A row's Stage that lands with its rows within the busy look's delay
/// never looks busy: in every frame from the press to the landing no
/// progress label or Cancel is drawn, the tab does not read "· working",
/// Stage all and Unstage all keep their resting colour, the branch and
/// profile pickers are not dimmed and the commit action does not read
/// "Working…", where the write once dimmed every control for a frame and
/// the commit action read "Working…" in it. Acceptance does not
/// wait: another row's Stage pressed while the write runs is refused at
/// once, and its row does not take the travelling row's place. A write
/// still running when the delay ends looks busy then, and not a
/// millisecond before.
#[gpui::test]
async fn a_quick_write_never_looks_busy(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = six_files(cx).await;
    let (_, palette) = crate::appearance::test_palettes().remove(0);
    cx.update(|window, cx| palette.apply(palette.is_light(), Some(window), cx));
    draw(cx);
    // Each inspected frame records the pickers afresh, so `looks_busy`
    // reads what that frame drew rather than an earlier one.
    let frame = |cx: &mut VisualTestContext| {
        crate::workspace::refusals::forget();
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.draw(cx).clear(cx);
        });
    };
    frame(cx);
    assert!(looks_busy(&app, cx).is_empty(), "at rest");

    // [Staged 2, alpha, beta, Unstaged 4, delta, epsilon, gamma, zeta]:
    // delta's Stage, with the write held so its frames can be drawn.
    let held = app.update(cx, |app, _| app.operations.hold());
    let delta = cx.debug_bounds("working-stage-4").expect("delta's Stage");
    cx.simulate_click(delta.center(), Modifiers::default());
    let mut seen = Vec::new();
    frame(cx);
    seen.push(("the press", looks_busy(&app, cx)));
    assert!(app.read_with(cx, |app, _| app.operation_busy.is_some()));
    // Epsilon's Stage looks available and is refused at once.
    let epsilon = cx.debug_bounds("working-stage-5").expect("epsilon's Stage");
    cx.simulate_click(epsilon.center(), Modifiers::default());
    frame(cx);
    seen.push(("a second press", looks_busy(&app, cx)));
    app.read_with(cx, |app, _| match &app.working_travel {
        RowTravel::Departed(departure) => {
            assert_eq!(departure.path, Path::new("delta.txt"))
        }
        _ => panic!("delta's departure was replaced"),
    });
    drop(held);
    let write = app
        .update(cx, |app, _| app.operation_task.take())
        .expect("the write");
    write.await;
    for step in 0..8 {
        frame(cx);
        seen.push(("the write's outcome and reads", looks_busy(&app, cx)));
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
        frame(cx);
        seen.push(("the status read", looks_busy(&app, cx)));
        app.update(cx, |app, _| app.file_paths.executor().drain());
        cx.executor().run_until_parked();
        if flying(&app, cx).is_some() || step == 7 {
            break;
        }
    }
    assert_eq!(flying(&app, cx), Some(3), "delta travels to Staged");
    frame(cx);
    seen.push(("the rows' landing", looks_busy(&app, cx)));
    let flashed: Vec<_> = seen
        .iter()
        .filter(|(_, drawn)| !drawn.is_empty())
        .map(|(at, drawn)| format!("{at}: {}", drawn.join(", ")))
        .collect();
    assert!(flashed.is_empty(), "a quick write looked busy: {flashed:?}");
    assert_eq!(
        app.read_with(cx, |app, _| app.working_paths.staged_count),
        3,
        "only delta was staged"
    );
    advance(cx, ROW_TRAVEL.as_millis() as u64);

    // [Staged 3, alpha, beta, delta, Unstaged 3, epsilon, gamma, zeta]:
    // epsilon's Stage, held past the delay.
    let held = app.update(cx, |app, _| app.operations.hold());
    let epsilon = cx.debug_bounds("working-stage-5").expect("epsilon's Stage");
    cx.simulate_click(epsilon.center(), Modifiers::default());
    frame(cx);
    assert!(looks_busy(&app, cx).is_empty(), "the press");
    cx.executor()
        .advance_clock(crate::workspace::BUSY_LOOK_DELAY - Duration::from_millis(1));
    cx.executor().run_until_parked();
    frame(cx);
    assert!(looks_busy(&app, cx).is_empty(), "a millisecond before");
    cx.executor().advance_clock(Duration::from_millis(1));
    cx.executor().run_until_parked();
    frame(cx);
    assert_eq!(
        looks_busy(&app, cx),
        [
            "the progress label",
            "Cancel",
            "the tab's · working",
            "Stage all",
            "Unstage all",
            "the branch picker",
            "the profile picker",
            "Commit's Working…"
        ],
        "once the delay passed"
    );
    drop(held);
    let write = app
        .update(cx, |app, _| app.operation_task.take())
        .expect("the write");
    write.await;
    rows_arrived(&app, cx).await;
    frame(cx);
    assert!(looks_busy(&app, cx).is_empty(), "landed");
}

/// While a write's busy look waits, every control the write leaves
/// refusing a press is announced unavailable at once, though it still
/// looks available, and is dimmed with it once the look shows: a row's
/// Stage, Stage all, Refresh and the header's Projects and Pull requests
/// were announced enabled through the delay, and each refused a press.
/// The Actions menu opened then offers none of its items, each of which
/// refuses while a write runs, where it listed them all available. A
/// control announced unavailable writes AccessKit's disabled property,
/// as a disabled one does.
#[gpui::test]
async fn a_refusing_control_is_announced_unavailable_before_it_dims(cx: &mut TestAppContext) {
    use crate::workspace::refusals::{self, Refusal};
    let (_fixture, app, cx) = six_files(cx).await;
    let frame = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.draw(cx).clear(cx);
        });
    };
    let controls = [
        "working-stage-5",
        "stage-all",
        "unstage-all",
        "refresh-working",
        "projects",
        "pull-requests",
    ];
    let states = |announced, dimmed| {
        controls
            .iter()
            .map(|key| (*key, Some(Refusal { announced, dimmed })))
            .collect::<Vec<_>>()
    };
    let seen = || {
        controls
            .iter()
            .map(|key| (*key, refusals::get(key)))
            .collect::<Vec<_>>()
    };
    refusals::forget();
    frame(cx);
    assert_eq!(seen(), states(false, false), "at rest");

    // [Staged 2, alpha, beta, Unstaged 4, delta, epsilon, gamma, zeta]:
    // delta's Stage, with the write held through the delay.
    let held = app.update(cx, |app, _| app.operations.hold());
    let delta = cx.debug_bounds("working-stage-4").expect("delta's Stage");
    cx.simulate_click(delta.center(), Modifiers::default());
    frame(cx);
    assert_eq!(seen(), states(true, false), "the press");

    // The Actions menu, opened before the write looks busy.
    let actions = cx
        .debug_bounds("working-recovery-menu")
        .expect("the Actions menu");
    cx.simulate_click(actions.center(), Modifiers::default());
    frame(cx);
    for item in [
        "Ignore selected untracked file…",
        "Save changes to stash…",
        "Browse stashes…",
        "Amend last commit…",
        "Undo last local commit…",
    ] {
        assert_eq!(
            offered(cx, item),
            Some(false),
            "{item} disabled in the menu opened while the write runs"
        );
    }
    assert!(
        cx.debug_bounds("menu-item: Browse stashes… · MenuItem")
            .is_none()
    );
    cx.simulate_keystrokes("escape");
    frame(cx);

    cx.executor()
        .advance_clock(crate::workspace::BUSY_LOOK_DELAY);
    cx.executor().run_until_parked();
    frame(cx);
    assert_eq!(seen(), states(true, true), "once the write looks busy");
    drop(held);
    let write = app
        .update(cx, |app, _| app.operation_task.take())
        .expect("the write");
    write.await;
    rows_arrived(&app, cx).await;
    advance(cx, ROW_TRAVEL.as_millis() as u64);
    assert_eq!(seen(), states(false, false), "landed");

    // An Actions menu opened while a write runs is built again, in place,
    // when the write ends: Browse stashes… reads available without
    // reopening it.
    let held = held_write(&app, cx);
    cx.simulate_click(actions.center(), Modifiers::default());
    frame(cx);
    assert_eq!(
        offered(cx, "Browse stashes…"),
        Some(false),
        "Browse stashes… disabled while the write runs"
    );
    release(&app, held, cx).await;
    frame(cx);
    assert!(
        cx.debug_bounds("menu-item: Browse stashes… · MenuItem")
            .is_some(),
        "Browse stashes… available in the open menu once the write ends"
    );
    cx.simulate_keystrokes("escape");
    frame(cx);

    // The node each writes: announced unavailable alone, disabled.
    let nodes = crate::worktrees::ring_room_tests::row_nodes(
        cx,
        [(false, false), (true, false), (true, true)]
            .into_iter()
            .map(|(refused, dimmed)| {
                crate::workspace::refusing(
                    crate::button("refusing-probe", "Stage", "", false),
                    || "refusing-probe".into(),
                    refused,
                    dimmed,
                )
            })
            .collect(),
    );
    assert_eq!(
        nodes
            .iter()
            .map(|node| node.is_disabled())
            .collect::<Vec<_>>(),
        [false, true, true]
    );
}

/// A write's busy look waits in History, Targets and the Activity
/// dialog as it does in Changes: Latest, Targets' branch and remote
/// fields and Activity's Refresh and Browse reflog refuse at once and
/// are announced so, the fields read-only, but dim only once the write
/// has run 200 ms. They dimmed the moment any write started.
#[gpui::test]
async fn history_targets_and_activity_dim_only_once_a_write_looks_busy(cx: &mut TestAppContext) {
    use crate::workspace::refusals::{self, Refusal};
    let (_fixture, app, cx) = history_window_from(cx, history_script(40, 3)).await;
    cx.simulate_resize(size(px(1480.), px(980.)));
    cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.git_actions_open = true;
            cx.notify();
        })
    });
    draw(cx);
    let frame = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.draw(cx).clear(cx);
        });
    };
    let page = [
        "history-newest",
        "branch-name",
        "remote-name",
        "remote-branch",
    ];
    let dialog = ["activity-refresh", "activity-reflog"];
    let seen = |keys: &[&'static str]| {
        keys.iter()
            .map(|key| (*key, refusals::get(key)))
            .collect::<Vec<_>>()
    };
    let states = |keys: &[&'static str], announced, dimmed| {
        keys.iter()
            .map(|key| (*key, Some(Refusal { announced, dimmed })))
            .collect::<Vec<_>>()
    };
    refusals::forget();
    frame(cx);
    assert_eq!(seen(&page), states(&page, false, false), "at rest");

    let held = app.update(cx, |app, _| app.operations.hold());
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.write(
                gitturtle_core::WriteCommand::StageAll,
                "Staging files…",
                window,
                cx,
            )
        })
    });
    frame(cx);
    assert_eq!(seen(&page), states(&page, true, false), "the write starts");
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_activity(window, cx)));
    frame(cx);
    assert_eq!(
        seen(&dialog),
        states(&dialog, true, false),
        "Activity opened as it starts"
    );
    // Browse reflog… looks available and is refused, and Activity stays
    // open: it closed with no Reflog to follow it.
    let reflog = cx
        .debug_bounds("activity-reflog")
        .expect("Activity's Browse reflog…");
    cx.simulate_click(reflog.center(), Modifiers::default());
    frame(cx);
    assert!(
        cx.update(|window, cx| window.has_active_dialog(cx)),
        "Activity stays open"
    );
    assert!(cx.debug_bounds("activity-reflog").is_some());

    cx.executor()
        .advance_clock(crate::workspace::BUSY_LOOK_DELAY);
    cx.executor().run_until_parked();
    frame(cx);
    assert_eq!(
        [seen(&page), seen(&dialog)].concat(),
        [states(&page, true, true), states(&dialog, true, true)].concat(),
        "once the write looks busy"
    );
    drop(held);
    let write = app
        .update(cx, |app, _| app.operation_task.take())
        .expect("the write");
    write.await;
    crate::views::tests::settle(&app, cx).await;
}

/// Whether a dialog is open.
fn dialog_open(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| window.has_active_dialog(cx))
}

/// Closes the open dialog, its closing motion included.
fn close_dialog(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.close_dialog(cx));
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.executor().run_until_parked();
    next_frame(cx);
}

/// The other controls a write leaves unavailable wait for its busy look
/// too. The branch picker and the Git profile picker, whose menus open
/// until then, look available and offer none of the items the write
/// refuses, and a menu opened then is built again when the write ends;
/// diverged branches' Merge… and Rebase…, History search's Restart, the
/// status bar's Refresh, a paused merge's Continue, Abort… and Keep
/// files…, and the Worktrees and Reflog dialogs' actions refuse at once
/// and are announced so, and dim once the write has run 200 ms. Pressed
/// while they still look available, each changes nothing: no dialog or
/// confirmation opens, no rescan waits, the search keeps its results, no
/// editor is asked for and no review is read. Each dimmed the moment any
/// write started, a quick Stage's too.
#[gpui::test]
async fn pickers_banners_and_dialogs_dim_only_once_a_write_looks_busy(cx: &mut TestAppContext) {
    let (fixture, app, cx) = history_window_from(cx, history_script(40, 3)).await;
    cx.simulate_resize(size(px(1480.), px(980.)));
    // The import checked nothing out; the reset does, and gives HEAD a
    // reflog entry.
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    fixture_git(&repository, &["reset", "-q", "--hard"]);
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    crate::views::tests::settle(&app, cx).await;
    // The branch has diverged from its upstream, as a status read says,
    // the local watch could not start, the profile store could not be
    // read and a search has found its match.
    app.update(cx, |app, cx| {
        let status = app.work_status.as_deref().cloned().unwrap_or_default();
        app.work_status = Some(Arc::new(RepositoryStatus {
            upstream: Some("origin/main".into()),
            ahead: 1,
            behind: 1,
            ..status
        }));
        app.fail_profile_store("The profile store could not be read.");
        cx.notify();
    });
    crate::width_walk::unwatch(&app, cx);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.search.update(cx, |input, cx| {
                input.set_value("fixture notes 3", window, cx)
            });
            app.history_query_changed(window, cx);
        })
    });
    crate::history_search::settle_history_search(&app, cx).await;
    draw(cx);
    let pickers = ["current-branch", "profile-button"];
    let refused = [
        "merge-upstream",
        "rebase-upstream",
        "history-search-restart",
        "retry-local-refresh",
    ];
    let states = |keys: &[&'static str], announced, dimmed| {
        keys.iter()
            .map(|key| (*key, Some(Refusal { announced, dimmed })))
            .collect::<Vec<_>>()
    };
    crate::workspace::refusals::forget();
    next_frame(cx);
    assert_eq!(
        [refusals_of(&pickers), refusals_of(&refused)].concat(),
        [
            states(&pickers, false, false),
            states(&refused, false, false)
        ]
        .concat(),
        "at rest"
    );
    assert!(!app.read_with(cx, |app, _| app.automatic.rescan_queued()));

    let held = held_write(&app, cx);
    assert_eq!(
        [refusals_of(&pickers), refusals_of(&refused)].concat(),
        [
            states(&pickers, false, false),
            states(&refused, true, false)
        ]
        .concat(),
        "the write starts"
    );
    // Pressed while they look available, Merge…, Restart and Refresh
    // change nothing.
    for control in [
        "merge-upstream",
        "history-search-restart",
        "retry-local-refresh",
    ] {
        press(cx, control);
    }
    cx.executor().run_until_parked();
    assert!(!dialog_open(cx), "Merge… opens no review");
    assert!(
        !app.read_with(cx, |app, _| app.history_search_pending()),
        "Restart leaves the search as it was"
    );
    assert!(
        !app.read_with(cx, |app, _| app.automatic.rescan_queued()),
        "Refresh queues no rescan"
    );
    // Each picker's menu, opened as the write starts, offers none of the
    // items it refuses; Activity and the profile store's retry still
    // work.
    for (picker, disabled, enabled) in [
        (
            "current-branch",
            &[
                "Find or create a branch…",
                "Manage another branch…",
                "Tags…",
                "Worktrees…",
            ][..],
            "GitTurtle activity…",
        ),
        (
            "profile-button",
            &["Manage profiles…"][..],
            "Retry profile storage",
        ),
    ] {
        press(cx, picker);
        // Each says why, by the write it waits for, as every menu that
        // follows writes does; the pickers' once refused with nothing
        // to say why.
        for item in disabled {
            assert!(
                cx.debug_bounds(
                    format!(
                        "menu-item: {item}, available when working finishes · MenuItem disabled"
                    )
                    .leak()
                )
                .is_some(),
                "{picker}: {item} disabled, naming the write, in the menu opened while it runs"
            );
        }
        assert!(
            cx.debug_bounds(format!("menu-item: {enabled} · MenuItem").leak())
                .is_some(),
            "{picker}: {enabled} stays available"
        );
        cx.simulate_keystrokes("escape");
        next_frame(cx);
    }

    cx.executor()
        .advance_clock(crate::workspace::BUSY_LOOK_DELAY);
    cx.executor().run_until_parked();
    next_frame(cx);
    assert_eq!(
        [refusals_of(&pickers), refusals_of(&refused)].concat(),
        [states(&pickers, true, true), states(&refused, true, true)].concat(),
        "once the write looks busy"
    );
    release(&app, held, cx).await;

    // A menu opened while a write runs is built again, in place, when it
    // ends: its items read available without reopening it.
    for (picker, item) in [
        ("current-branch", "Find or create a branch…"),
        ("profile-button", "Manage profiles…"),
    ] {
        let held = held_write(&app, cx);
        press(cx, picker);
        assert_eq!(
            offered(cx, item),
            Some(false),
            "{picker}: {item} disabled while the write runs"
        );
        release(&app, held, cx).await;
        next_frame(cx);
        assert!(
            cx.debug_bounds(format!("menu-item: {item} · MenuItem").leak())
                .is_some(),
            "{picker}: {item} available in the open menu once the write ends"
        );
        cx.simulate_keystrokes("escape");
        next_frame(cx);
    }

    // The Worktrees dialog, open as a write starts elsewhere. Its editor
    // is one that cannot start, so a press that went through would only
    // fail, never open anything.
    app.update(cx, |app, _| {
        app.settings.external_editor = "/nonexistent/gitturtle-test-editor".into()
    });
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_worktree_manager(window, cx)));
    // Its own reads list the worktrees and inspect the selected one.
    crate::worktrees::tests::settle_open_manager(&app, cx).await;
    let actions = [
        "open-managed-worktree",
        "edit-managed-worktree",
        "remove-managed-worktree",
        "force-remove-managed-worktree",
        "review-create-worktree",
    ];
    crate::workspace::refusals::forget();
    next_frame(cx);
    let rest: Vec<_> = refusals_of(&actions)
        .into_iter()
        .filter_map(|(key, refusal)| Some((key, refusal?)))
        .collect();
    assert!(!rest.is_empty(), "the dialog draws its actions");
    assert_eq!(
        rest.iter().find(|(key, _)| *key == "edit-managed-worktree"),
        Some(&(
            "edit-managed-worktree",
            Refusal {
                announced: false,
                dimmed: false
            }
        )),
        "Editor is available at rest"
    );
    let shown: Vec<_> = rest.iter().map(|(key, _)| *key).collect();
    let held = held_write(&app, cx);
    assert_eq!(
        refusals_of(&shown),
        rest.iter()
            .map(|(key, at_rest)| (
                *key,
                Some(Refusal {
                    announced: true,
                    dimmed: at_rest.dimmed
                })
            ))
            .collect::<Vec<_>>(),
        "Worktrees as the write starts"
    );
    press(cx, "edit-managed-worktree");
    app.read_with(cx, |app, _| app.preferences_writer.drain());
    cx.executor().run_until_parked();
    assert_eq!(
        app.read_with(cx, |app, _| app.operation_error_text()),
        None,
        "Editor asks for no editor"
    );
    assert!(dialog_open(cx), "Worktrees stays open");
    cx.executor()
        .advance_clock(crate::workspace::BUSY_LOOK_DELAY);
    cx.executor().run_until_parked();
    next_frame(cx);
    assert_eq!(
        refusals_of(&shown),
        states(&shown, true, true),
        "Worktrees once the write looks busy"
    );
    release(&app, held, cx).await;
    close_dialog(cx);

    // The Reflog, its newest entry selected, open as a write starts, its
    // content scrolled to its end, where the review action lies.
    let browser = crate::reflog::ReflogBrowser::open_selected(&app, cx).await;
    draw(cx);
    let explanation = cx
        .debug_bounds("reflog-explanation")
        .expect("the Reflog's explanation");
    cx.simulate_mouse_move(explanation.center(), None, Modifiers::default());
    cx.simulate_event(gpui::ScrollEvent {
        position: explanation.center(),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-2000.))),
        modifiers: Modifiers::default(),
        touch_phase: gpui::TouchPhase::Moved,
        source: Default::default(),
    });
    draw(cx);
    let review = ["review-reflog-recovery"];
    crate::workspace::refusals::forget();
    next_frame(cx);
    assert_eq!(
        refusals_of(&review),
        states(&review, false, false),
        "Reflog at rest"
    );
    let held = held_write(&app, cx);
    assert_eq!(
        refusals_of(&review),
        states(&review, true, false),
        "Reflog as the write starts"
    );
    press(cx, "review-reflog-recovery");
    assert!(
        !browser.read_with(cx, |browser, _| browser.started_a_read()),
        "Review recovery branch… reads no review"
    );
    cx.executor()
        .advance_clock(crate::workspace::BUSY_LOOK_DELAY);
    cx.executor().run_until_parked();
    next_frame(cx);
    assert_eq!(
        refusals_of(&review),
        states(&review, true, true),
        "Reflog once the write looks busy"
    );
    release(&app, held, cx).await;
    close_dialog(cx);

    // A merge paused before its commit, with nothing left to resolve.
    let identity = [
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
    ];
    fixture_git(&repository, &["checkout", "-q", "-b", "side"]);
    std::fs::write(repository.join("side.txt"), "side\n").unwrap();
    fixture_git(&repository, &["add", "side.txt"]);
    fixture_git(
        &repository,
        &[&identity[..], &["commit", "-q", "-m", "side"]].concat(),
    );
    fixture_git(&repository, &["checkout", "-q", "main"]);
    fixture_git(
        &repository,
        &[
            &identity[..],
            &["merge", "-q", "--no-commit", "--no-ff", "side"],
        ]
        .concat(),
    );
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    crate::views::tests::settle(&app, cx).await;
    let paused = ["continue-operation", "abort-operation", "stop-operation"];
    crate::workspace::refusals::forget();
    next_frame(cx);
    assert_eq!(
        refusals_of(&paused),
        states(&paused, false, false),
        "paused at rest"
    );
    let held = held_write(&app, cx);
    assert_eq!(
        refusals_of(&paused),
        states(&paused, true, false),
        "paused as the write starts"
    );
    for control in paused {
        press(cx, control);
        cx.executor().run_until_parked();
        assert!(!dialog_open(cx), "{control} opens no confirmation");
    }
    cx.executor()
        .advance_clock(crate::workspace::BUSY_LOOK_DELAY);
    cx.executor().run_until_parked();
    next_frame(cx);
    assert_eq!(
        refusals_of(&paused),
        states(&paused, true, true),
        "paused once the write looks busy"
    );
    release(&app, held, cx).await;
    drop(fixture);
}

/// With `keys` drawn at rest in the open dialog `at`, a write starts:
/// each is announced unavailable at once with its resting look, a press
/// on each while it still looks available leaves the dialog `unchanged`,
/// and each dims once the write has run 200 ms. Then the write ends.
async fn refused_then_dimmed(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    at: &str,
    keys: &[&'static str],
    unchanged: impl Fn(&Entity<GitTurtle>, &mut VisualTestContext) -> Result<(), String>,
) {
    let states = |announced, dimmed| {
        keys.iter()
            .map(|key| (*key, Some(Refusal { announced, dimmed })))
            .collect::<Vec<_>>()
    };
    crate::workspace::refusals::forget();
    next_frame(cx);
    assert_eq!(refusals_of(keys), states(false, false), "{at} at rest");
    let held = held_write(app, cx);
    assert_eq!(
        refusals_of(keys),
        states(true, false),
        "{at} as the write starts"
    );
    for key in keys {
        press(cx, key);
        cx.executor().run_until_parked();
        next_frame(cx);
        if let Err(change) = unchanged(app, cx) {
            panic!("{at}: {key} pressed while the write runs {change}");
        }
    }
    cx.executor()
        .advance_clock(crate::workspace::BUSY_LOOK_DELAY);
    cx.executor().run_until_parked();
    next_frame(cx);
    assert_eq!(
        refusals_of(keys),
        states(true, true),
        "{at} once the write looks busy"
    );
    release(app, held, cx).await;
}

/// Tags, its tag inspector, Stashes and the rebase dialogs, open as a
/// write starts, wait for its busy look as the Worktrees and Reflog
/// dialogs do: Create tag…, a tag's row, Delete local tag…, Push to…,
/// Drop…, Review restore…, Load commits, Review rebase… and Review last
/// rewritten series… are announced unavailable at once, pressed while
/// they still look available change nothing, and dim once the write has
/// run 200 ms. Each refused a press silently while it was announced and
/// drawn available; Load commits set the form's error and Review last
/// rewritten series… closed the dialog before its review refused.
#[gpui::test]
async fn tags_stashes_and_rebase_dim_only_once_a_write_looks_busy(cx: &mut TestAppContext) {
    use crate::tags::tests::{add_remotes, git, read_lands, tagged_repository, window};
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    add_remotes(fixture.path(), &repo, 1);
    std::fs::write(repo.path().join("notes.txt"), "edited\n").unwrap();
    git(
        repo.path(),
        &["stash", "push", "--include-untracked", "-m", "kept"],
    );
    let (app, cx) = window(cx, &repo);
    cx.simulate_resize(size(px(1480.), px(980.)));
    draw(cx);
    let drawn = |selector: &'static str| {
        move |_: &Entity<GitTurtle>, cx: &mut VisualTestContext| {
            if dialog_open(cx) && cx.debug_bounds(selector).is_some() {
                Ok(())
            } else {
                Err(format!("closed the dialog drawing {selector}"))
            }
        }
    };

    cx.update(|window, cx| app.update(cx, |app, cx| app.open_tags(window, cx)));
    read_lands(&app, cx).await;
    draw(cx);
    refused_then_dimmed(
        &app,
        cx,
        "Tags",
        &["create-tag", "tag-row-0"],
        drawn("tags-list"),
    )
    .await;
    close_dialog(cx);

    let tag = repo.tags().unwrap().tags[0].clone();
    cx.update(|window, cx| app.update(cx, |app, cx| app.inspect_tag(tag, window, cx)));
    read_lands(&app, cx).await;
    draw(cx);
    refused_then_dimmed(
        &app,
        cx,
        "the tag inspector",
        &["delete-local-tag", "push-tag-remote-0"],
        drawn("tag-remote-list"),
    )
    .await;
    close_dialog(cx);

    crate::recovery::open_selected_stash(&app, cx).await;
    draw(cx);
    refused_then_dimmed(
        &app,
        cx,
        "Stashes",
        &["drop-saved-stash", "restore-saved-stash"],
        drawn("stash-browser"),
    )
    .await;
    close_dialog(cx);

    crate::interactive_rebase::open_loaded(&app, cx).await;
    draw(cx);
    let form = drawn("rebase-list-focus");
    refused_then_dimmed(
        &app,
        cx,
        "the rebase form",
        &[
            "load-rebase-commits",
            "review-interactive-rebase",
            "review-previous-rewrite",
        ],
        move |app, cx| {
            form(app, cx)?;
            if app.read_with(cx, |app, cx| {
                crate::interactive_rebase::form_changed(app, cx)
            }) {
                Err("changed the form".into())
            } else {
                Ok(())
            }
        },
    )
    .await;
    close_dialog(cx);
    drop(fixture);
}

/// A right-click menu on a History commit, a navigator branch or a
/// working row follows writes as the pickers' menus do: opened at rest,
/// it is built again in place, its items disabled, when a write starts
/// and available again when it ends; opened while a write runs, it
/// offers none of the items the write refuses until it ends. Each read
/// the write once, as it opened, and kept its items so.
#[gpui::test]
async fn right_click_menus_follow_writes(cx: &mut TestAppContext) {
    let (fixture, app, cx) = history_window_from(cx, history_script(40, 3)).await;
    cx.simulate_resize(size(px(1480.), px(980.)));
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    fixture_git(&repository, &["reset", "-q", "--hard"]);
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    crate::views::tests::settle(&app, cx).await;
    let branch = app.read_with(cx, |app, _| {
        app.nav_rows
            .iter()
            .position(|row| matches!(row, crate::NavRow::Branch(..)))
            .expect("a branch in the navigator")
    });
    let branch: &'static str = format!("nav-row-{branch}").leak();
    // An Unstage all with nothing staged, which moves no row.
    let write =
        |cx: &mut VisualTestContext| held(&app, cx, gitturtle_core::WriteCommand::UnstageAll);
    let rows = [
        ("history-row-0", "Revert this commit…"),
        (branch, "Branch actions…"),
        ("working", "Delete untracked file…"),
    ];
    for (row, item) in rows {
        let row = if row == "working" {
            // An untracked file in Changes.
            std::fs::write(repository.join("extra.txt"), "extra\n").unwrap();
            cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
            rows_arrived(&app, cx).await;
            draw(cx);
            let position = position_of(&app, cx, "extra.txt", ChangeArea::Unstaged);
            format!("working-row-{position}").leak()
        } else {
            row
        };
        right_click(cx, row);
        assert_eq!(offered(cx, item), Some(true), "{row}: {item} at rest");
        let held = write(cx);
        next_frame(cx);
        assert_eq!(
            offered(cx, item),
            Some(false),
            "{row}: {item} in the open menu once a write starts"
        );
        release(&app, held, cx).await;
        next_frame(cx);
        assert_eq!(
            offered(cx, item),
            Some(true),
            "{row}: {item} in the open menu once the write ends"
        );
        cx.simulate_keystrokes("escape");
        next_frame(cx);
        let held = write(cx);
        right_click(cx, row);
        assert_eq!(
            offered(cx, item),
            Some(false),
            "{row}: {item} in a menu opened while a write runs"
        );
        release(&app, held, cx).await;
        next_frame(cx);
        assert_eq!(
            offered(cx, item),
            Some(true),
            "{row}: {item} in that menu once the write ends"
        );
        cx.simulate_keystrokes("escape");
        next_frame(cx);
    }
    drop(fixture);
}

/// A commit's Revert and Cherry-pick refuse while a merge, rebase,
/// cherry-pick or revert is paused, as its menu says
/// (`GitTurtle::commit_menu_state`). A History commit's right-click menu
/// open as a merge pauses is built again in place, its items disabled,
/// and available again once the merge is abandoned; a press on one
/// prepares nothing. A merge's Revert that a press still reaches while
/// paused, as Enter could in a keyboard's menu built only as it opened,
/// asks for no mainline and prepares nothing either, and reports the
/// core's refusal; it closed the menu and did nothing visible. Review
/// restore… in Stashes has the core read the pause and says why in
/// Stashes, which stays open, and nowhere else. The menus were built
/// again only as a write started or ended, so a cherry-pick that
/// stopped on conflicts left those items offered until the menu was
/// opened again, and a press read a plan that the core then refused.
#[gpui::test]
async fn commit_actions_refuse_while_an_integration_is_paused(cx: &mut TestAppContext) {
    const REVERT: &str = "Revert this commit…";
    const CHERRY_PICK: &str = "Cherry-pick this commit…";
    // main ends in a merge, whose Revert asks for a mainline first. It
    // is in History from the start; the commits made below come into it
    // only as History reads them again.
    let mut script = history_script(40, 3);
    script.truncate(script.len() - "done\n".len());
    for (reference, message, change) in [
        (
            "topic",
            "topic",
            "from refs/heads/main\nM 100644 inline topic.txt\ndata 6\ntopic\n",
        ),
        ("main", "merge topic", "merge refs/heads/topic\n"),
    ] {
        script.push_str(&format!(
            "commit refs/heads/{reference}\ncommitter Fixture <fixture@example.invalid> 1700000100 +0000\ndata {}\n{message}\n{change}",
            message.len(),
        ));
    }
    script.push_str("done\n");
    let (fixture, app, cx) = history_window_from(cx, script).await;
    cx.simulate_resize(size(px(1480.), px(980.)));
    cx.update(|_, cx| {
        crate::shortcuts::bind_keys(cx);
        crate::native_accessibility::bind_keys(cx);
        // The Stashes dialog then opens where it rests: its slide runs
        // on the clock on the wall, and Review restore… moved about
        // 56 px in the 100 ms after it was drawn, so a press under load
        // missed it.
        cx.set_reduce_motion(true);
    });
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    fixture_git(&repository, &["reset", "-q", "--hard"]);
    let identity = [
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
    ];
    let git = |arguments: &[&str]| fixture_git(&repository, &[&identity[..], arguments].concat());
    // A saved stash, and a side branch to merge without its commit.
    std::fs::write(repository.join("notes.txt"), "stashed\n").unwrap();
    git(&["stash", "push", "-q", "-m", "kept"]);
    git(&["checkout", "-q", "-b", "side"]);
    std::fs::write(repository.join("side.txt"), "side\n").unwrap();
    git(&["add", "side.txt"]);
    git(&["commit", "-q", "-m", "side"]);
    git(&["checkout", "-q", "main"]);
    let pause = || git(&["merge", "-q", "--no-commit", "--no-ff", "side"]);
    let paused =
        |cx: &mut VisualTestContext| app.read_with(cx, |app, _| app.integration_state.is_some());
    // Nothing prepared, nothing asked and nothing reported.
    let quiet = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| {
            (app.operation_busy, app.operation_error_text())
        })
    };
    refreshed(&app, cx).await;

    right_click(cx, "history-row-0");
    assert_eq!(offered(cx, REVERT), Some(true), "Revert at rest");
    assert_eq!(offered(cx, CHERRY_PICK), Some(true), "Cherry-pick at rest");
    pause();
    refreshed(&app, cx).await;
    assert!(paused(cx), "the merge paused");
    for item in [REVERT, CHERRY_PICK] {
        assert_eq!(
            offered(cx, item),
            Some(false),
            "{item} once the merge pauses"
        );
    }
    let held = app.update(cx, |app, _| app.operations.hold());
    let revert = cx
        .debug_bounds(format!("menu-item: {REVERT} · MenuItem disabled").leak())
        .expect("Revert drawn");
    cx.simulate_click(revert.center(), Modifiers::default());
    cx.executor().run_until_parked();
    assert_eq!(
        quiet(cx),
        (None, None),
        "a press on Revert prepares nothing"
    );
    assert!(!dialog_open(cx), "a press on Revert asks nothing");
    drop(held);
    git(&["merge", "--abort"]);
    refreshed(&app, cx).await;
    assert!(!paused(cx), "the merge was abandoned");
    if offered(cx, REVERT).is_none() {
        // The press closed the menu.
        right_click(cx, "history-row-0");
    }
    for item in [REVERT, CHERRY_PICK] {
        assert_eq!(offered(cx, item), Some(true), "{item} once the merge ends");
    }
    cx.simulate_keystrokes("escape");
    next_frame(cx);

    // A merge's Revert, as a press that still reached it while paused
    // chose it.
    let merge = app.read_with(cx, |app, _| {
        app.commits
            .iter()
            .position(|commit| commit.parents.len() > 1)
            .map(|merge| crate::recovery::commit_target(&app.commits[merge]))
            .expect("main's merge")
    });
    pause();
    refreshed(&app, cx).await;
    assert!(paused(cx), "the merge paused again");
    let held = app.update(cx, |app, _| app.operations.hold());
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.choose_commit_recovery(gitturtle_core::RecoveryKind::Revert, merge, window, cx)
        })
    });
    cx.executor().run_until_parked();
    assert_eq!(
        quiet(cx),
        (None, Some(crate::recovery::PAUSED_REFUSAL.into())),
        "Revert prepares nothing and says why"
    );
    assert!(!dialog_open(cx), "Revert asks for no mainline");
    drop(held);
    app.update(cx, |app, _| app.operation_error = None);

    // Review restore… has the core read the pause rather than refuse
    // from the window's, and says why in Stashes, which stays open.
    crate::recovery::open_selected_stash(&app, cx).await;
    next_frame(cx);
    press(cx, "restore-saved-stash");
    app.read_with(cx, |app, _| app.operations.drain());
    cx.executor().run_until_parked();
    next_frame(cx);
    assert_eq!(
        quiet(cx),
        (None, None),
        "Review restore… says why in Stashes, not in the window"
    );
    assert!(
        dialog_open(cx) && cx.debug_bounds("stash-restore-refusal").is_some(),
        "Stashes stays open with its refusal"
    );
    assert_eq!(
        app.read_with(cx, crate::recovery::stash_restore_line),
        Some(crate::recovery::PAUSED_REFUSAL.into()),
        "the refusal is the core's, for the paused merge"
    );
    cx.update(|window, cx| window.close_all_dialogs(cx));
    next_frame(cx);

    // The Changes Actions menu, opened while the merge is paused, offers
    // Amend and Undo in place once it is abandoned.
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    crate::views::tests::settle(&app, cx).await;
    next_frame(cx);
    press(cx, "working-recovery-menu");
    let last_commit = ["Amend last commit…", "Undo last local commit…"];
    for item in last_commit {
        assert_eq!(offered(cx, item), Some(false), "{item} while paused");
    }
    git(&["merge", "--abort"]);
    refreshed(&app, cx).await;
    assert!(!paused(cx), "the merge was abandoned again");
    for item in last_commit {
        assert_eq!(offered(cx, item), Some(true), "{item} once the merge ends");
    }
    cx.simulate_keystrokes("escape");
    next_frame(cx);
    drop(fixture);
}

/// Enter in a commit's keyboard menu while a merge is paused, twice
/// without the error dismissed between: each prepares nothing and
/// reports the core's refusal in the window's error, announced at once,
/// the second by a fresh node, so it is heard again, the menu open and
/// focused with its items disabled.
fn enter_is_refused(app: &Entity<GitTurtle>, cx: &mut VisualTestContext, when: &str) {
    let held = app.update(cx, |app, _| app.operations.hold());
    let mut nodes = Vec::new();
    for press in ["Enter", "Enter again"] {
        cx.simulate_keystrokes("enter");
        cx.executor().run_until_parked();
        next_frame(cx);
        assert_eq!(
            app.read_with(cx, |app, _| (
                app.operation_busy,
                app.operation_error_text()
            )),
            (None, Some(crate::recovery::PAUSED_REFUSAL.into())),
            "{when}, {press}: prepares nothing and says why"
        );
        assert!(
            cx.debug_bounds("operation-error-summary").is_some(),
            "{when}, {press}: the window's error draws the refusal"
        );
        let mut announced =
            crate::native_accessibility::written::announced_from("operation-error-summary-");
        assert_eq!(
            announced.len(),
            1,
            "{when}, {press}: one refusal announced: {announced:?}"
        );
        let (node, how) = announced.pop().expect("the refusal");
        assert_eq!(
            how,
            crate::native_accessibility::written::Announced::ASSERTIVE,
            "{when}, {press}: the refusal is announced at once"
        );
        // Its name, which AT-SPI announces, and its value, which macOS
        // does.
        let written = crate::native_accessibility::written::get(&node)
            .unwrap_or_else(|| panic!("{when}, {press}: the refusal's node"));
        assert_eq!(
            (written.node.label(), written.node.value()),
            (
                Some(crate::recovery::PAUSED_REFUSAL),
                Some(crate::recovery::PAUSED_REFUSAL)
            ),
            "{when}, {press}: the refusal is its node's name and value"
        );
        nodes.push(node);
        assert!(!dialog_open(cx), "{when}, {press}: asks nothing");
        keyed_items(
            app,
            cx,
            &COMMIT_ITEMS,
            false,
            &format!("{when}, after {press}"),
        );
        // The key comes up between the presses, as a person's does: an
        // Enter down again with none between is a held key's repeat,
        // which the menu runs nothing on.
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: gpui::Keystroke::parse("enter").unwrap(),
        });
        cx.executor().run_until_parked();
    }
    assert_ne!(
        nodes[0], nodes[1],
        "{when}: the refusal asked for again is a fresh node, heard again"
    );
    drop(held);
    app.update(cx, |app, _| app.operation_error = None);
}

/// A row's menu opened from the keyboard, by Shift-F10 and on Linux by
/// the Menu key, follows writes and pauses as a right-click menu does,
/// built again in place with focus kept in it: a History commit's, a
/// navigator branch's and an untracked working row's items are disabled
/// while a write runs, whether it started before or after the menu
/// opened, and available once it ends. A commit's Revert, Cherry-pick,
/// Amend and Undo are disabled while a merge is paused, whether it paused
/// before or after the menu opened, and Enter there reports the core's
/// refusal in the window's error, announced at once, preparing nothing
/// and leaving the menu open and focused; they are available once the
/// merge is abandoned. Each read the write and the pause once, as it
/// opened: a menu opened at rest offered Revert under a paused merge and
/// one opened during a quick write kept its items disabled after it.
#[gpui::test]
async fn keyboard_row_menus_follow_writes_and_pauses(cx: &mut TestAppContext) {
    let (fixture, app, cx) = history_window_from(cx, history_script(40, 3)).await;
    cx.simulate_resize(size(px(1480.), px(980.)));
    cx.update(|_, cx| {
        crate::shortcuts::bind_keys(cx);
        crate::native_accessibility::bind_keys(cx);
    });
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let identity = [
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
    ];
    let git = |arguments: &[&str]| fixture_git(&repository, &[&identity[..], arguments].concat());
    git(&["reset", "-q", "--hard"]);
    // A side branch to merge without its commit, and an untracked file.
    git(&["checkout", "-q", "-b", "side"]);
    std::fs::write(repository.join("side.txt"), "side\n").unwrap();
    git(&["add", "side.txt"]);
    git(&["commit", "-q", "-m", "side"]);
    git(&["checkout", "-q", "main"]);
    std::fs::write(repository.join("extra.txt"), "extra\n").unwrap();
    // History takes in the side branch's commit now, above HEAD, rather
    // than under an open menu, which its row moving would close.
    refs_quietly_refreshed(&app, cx).await;
    let paused =
        |cx: &mut VisualTestContext| app.read_with(cx, |app, _| app.integration_state.is_some());
    let write =
        |cx: &mut VisualTestContext| held(&app, cx, gitturtle_core::WriteCommand::UnstageAll);
    let branch = app.read_with(cx, |app, _| {
        app.nav_rows
            .iter()
            .position(|row| matches!(row, crate::NavRow::Branch(..)))
            .expect("a branch in the navigator")
    });
    let keys: &[&str] = if cfg!(target_os = "macos") {
        &["shift-f10"]
    } else {
        &["shift-f10", "menu"]
    };
    for key in keys {
        for row in [
            KeyedRow::Commit,
            KeyedRow::Branch(branch),
            KeyedRow::Working,
        ] {
            let items = row.items();
            let on = format!("{key} on {row:?}");
            // Opened at rest, as a write starts and ends.
            open_keyed_menu(&app, cx, row, key).await;
            keyed_items(&app, cx, items, true, &format!("{on} at rest"));
            let held = write(cx);
            next_frame(cx);
            keyed_items(&app, cx, items, false, &format!("{on} once a write starts"));
            release(&app, held, cx).await;
            next_frame(cx);
            keyed_items(&app, cx, items, true, &format!("{on} once the write ends"));
            close_keyed_menu(&app, cx, &on);
            // Opened while a write runs, until it ends.
            let held = write(cx);
            open_keyed_menu(&app, cx, row, key).await;
            keyed_items(
                &app,
                cx,
                items,
                false,
                &format!("{on} opened during a write"),
            );
            release(&app, held, cx).await;
            next_frame(cx);
            keyed_items(&app, cx, items, true, &format!("{on} once that write ends"));
            close_keyed_menu(&app, cx, &on);
        }

        // A commit's menu opened at rest, as a merge pauses and ends.
        let on = format!("{key} on a commit");
        open_keyed_menu(&app, cx, KeyedRow::Commit, key).await;
        keyed_items(&app, cx, &COMMIT_ITEMS, true, &format!("{on} at rest"));
        git(&["merge", "-q", "--no-commit", "--no-ff", "side"]);
        refreshed(&app, cx).await;
        assert!(paused(cx), "{on}: the merge paused");
        keyed_items(
            &app,
            cx,
            &COMMIT_ITEMS,
            false,
            &format!("{on} once a merge pauses"),
        );
        enter_is_refused(&app, cx, &format!("{on} once a merge pauses"));
        git(&["merge", "--abort"]);
        refreshed(&app, cx).await;
        assert!(!paused(cx), "{on}: the merge was abandoned");
        keyed_items(
            &app,
            cx,
            &COMMIT_ITEMS,
            true,
            &format!("{on} once the merge ends"),
        );
        close_keyed_menu(&app, cx, &on);
        // Opened while a merge is paused, until it ends.
        git(&["merge", "-q", "--no-commit", "--no-ff", "side"]);
        refreshed(&app, cx).await;
        assert!(paused(cx), "{on}: the merge paused again");
        open_keyed_menu(&app, cx, KeyedRow::Commit, key).await;
        keyed_items(
            &app,
            cx,
            &COMMIT_ITEMS,
            false,
            &format!("{on} opened while paused"),
        );
        enter_is_refused(&app, cx, &format!("{on} opened while paused"));
        git(&["merge", "--abort"]);
        refreshed(&app, cx).await;
        assert!(!paused(cx), "{on}: the merge was abandoned again");
        keyed_items(
            &app,
            cx,
            &COMMIT_ITEMS,
            true,
            &format!("{on} once that merge ends"),
        );
        close_keyed_menu(&app, cx, &on);
    }
    drop(fixture);
}

/// Reads the repository again as the local watcher does after a change
/// outside the app, its refs and History included, lets the read land
/// and draws the frame after it.
async fn refs_quietly_refreshed(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.queue_automatic_refresh(
                crate::local_refresh::LocalChange {
                    git: true,
                    worktree: true,
                    ..Default::default()
                },
                window,
                cx,
            )
        })
    });
    quiet_reads_land(app, cx);
    crate::views::tests::settle(app, cx).await;
    next_frame(cx);
}

/// A commit's keyboard menu opened on HEAD while an Undo runs closes,
/// with focus back on History's list, once the write's quiet reload
/// takes that commit from the row it opened beside. Built again for the
/// row it opened on, it offered Revert and Cherry-pick of the commit
/// the Undo had left behind, over the row of the new HEAD.
#[gpui::test]
async fn a_keyboard_commit_menu_closes_once_a_write_takes_its_commit(cx: &mut TestAppContext) {
    let (fixture, app, cx) = history_window_from(cx, history_script(40, 3)).await;
    cx.simulate_resize(size(px(1480.), px(980.)));
    cx.update(|_, cx| {
        crate::shortcuts::bind_keys(cx);
        crate::native_accessibility::bind_keys(cx);
    });
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    fixture_git(&repository, &["reset", "-q", "--hard"]);
    refreshed(&app, cx).await;
    let head = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| {
            app.work_status
                .as_ref()
                .and_then(|status| status.head.clone())
                .expect("HEAD")
        })
    };
    let before = head(cx);
    let repo = app.read_with(cx, |app, _| app.repository.clone().expect("the repository"));
    let plan = repo
        .recovery_plan(gitturtle_core::RecoveryKind::Undo, Some(&before), None)
        .expect("an Undo plan");
    let undo = gitturtle_core::WriteCommand::Recovery(std::sync::Arc::new(
        gitturtle_core::RecoveryCommand::Undo { plan },
    ));
    // Shift-F10 on HEAD while the Undo runs.
    let write = held(&app, cx, undo);
    open_keyed_menu(&app, cx, KeyedRow::Commit, "shift-f10").await;
    keyed_items(&app, cx, &COMMIT_ITEMS, false, "during the Undo");
    release(&app, write, cx).await;
    quiet_reads_land(&app, cx);
    crate::views::tests::settle(&app, cx).await;
    next_frame(cx);
    let after = head(cx);
    assert_ne!(after, before, "the Undo moved HEAD");
    assert_eq!(
        app.read_with(cx, |app, _| app
            .visible
            .first()
            .and_then(|index| app.commits.get(*index))
            .map(|commit| commit.oid.clone())),
        Some(after),
        "the row the menu opened beside holds the new HEAD"
    );
    assert!(
        app.read_with(cx, |app, _| app.commit_menu.is_none()),
        "the menu closed once its commit left the row"
    );
    assert_eq!(
        offered(cx, "Revert this commit…"),
        None,
        "no Revert of the undone commit is offered"
    );
    assert!(
        cx.update(|window, cx| app.read(cx).focus.is_focused(window)),
        "focus is back on History's list"
    );
    drop(fixture);
}

/// How a commit's menu opens: as a working row's does
/// ([`Opening`]), or from the selected commit's Actions button in the
/// inspector's message toolbar.
#[derive(Clone, Copy, Debug)]
enum CommitOpening {
    RightClick,
    Keyboard,
    Actions,
}

/// A commit's menu opened on HEAD, as `opening` opens it, is built again
/// in place, a keyboard's with focus kept in it, once HEAD moves off the
/// commit while the commit stays at its row, as a `git reset` outside
/// the app moves it with another branch still on the commit: it no
/// longer offers Amend or Undo, which act on HEAD, and offers them again
/// once HEAD returns. Built again only as a write or a pause started or
/// ended, it kept offering Amend and Undo of a commit that was no longer
/// HEAD; HEAD counts for a commit's menu alone, so each names its commit
/// to the menu that follows it.
async fn a_commit_menu_follows_head(cx: &mut TestAppContext, opening: CommitOpening) {
    const AMEND: &str = "Amend last commit…";
    const UNDO: &str = "Undo last local commit…";
    let (fixture, app, cx) = clean_history_for_menus(cx).await;
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let git = |arguments: &[&str]| fixture_git(&repository, arguments);
    git(&["branch", "keep"]);
    refs_quietly_refreshed(&app, cx).await;
    let head = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| {
            app.work_status
                .as_ref()
                .and_then(|status| status.head.clone())
                .expect("HEAD")
        })
    };
    let available = |cx: &mut VisualTestContext, items: &[&str], when: &str| {
        for item in items {
            assert_eq!(
                offered(cx, item),
                Some(true),
                "{opening:?} {when}: {item} available"
            );
        }
        if matches!(opening, CommitOpening::Keyboard) {
            assert!(
                focus_in_keyed_menu(&app, cx),
                "{opening:?} {when}: focus stays in the menu"
            );
        }
    };
    let opened = head(cx);
    match opening {
        CommitOpening::Keyboard => open_keyed_menu(&app, cx, KeyedRow::Commit, "shift-f10").await,
        // HEAD's row, the newest commit.
        CommitOpening::RightClick => right_click(cx, "history-row-0"),
        CommitOpening::Actions => {
            cx.update(|window, cx| app.update(cx, |app, cx| app.select_commit(0, window, cx)));
            crate::views::tests::settle(&app, cx).await;
            next_frame(cx);
            press(cx, "commit-recovery-menu");
            next_frame(cx);
        }
    }
    available(cx, &COMMIT_ITEMS, "on HEAD");
    git(&["reset", "-q", "--hard", "HEAD~1"]);
    refs_quietly_refreshed(&app, cx).await;
    assert_ne!(head(cx), opened, "{opening:?}: the reset moved HEAD");
    assert_eq!(
        app.read_with(cx, |app, _| app
            .visible
            .first()
            .and_then(|index| app.commits.get(*index))
            .map(|commit| commit.oid.clone())),
        Some(opened.clone()),
        "{opening:?}: keep holds the commit at its row"
    );
    assert_eq!(
        offered(cx, AMEND),
        None,
        "{opening:?}: no Amend once HEAD moves off"
    );
    assert_eq!(
        offered(cx, UNDO),
        None,
        "{opening:?}: no Undo once HEAD moves off"
    );
    available(cx, &COMMIT_ITEMS[..2], "once HEAD moves off");
    git(&["reset", "-q", "--hard", "keep"]);
    refs_quietly_refreshed(&app, cx).await;
    assert_eq!(head(cx), opened, "{opening:?}: HEAD returned");
    available(cx, &COMMIT_ITEMS, "once HEAD returns");
    cx.simulate_keystrokes("escape");
    next_frame(cx);
    drop(fixture);
}

#[gpui::test]
async fn a_keyboard_commit_menu_follows_head(cx: &mut TestAppContext) {
    a_commit_menu_follows_head(cx, CommitOpening::Keyboard).await;
}

#[gpui::test]
async fn a_right_click_commit_menu_follows_head(cx: &mut TestAppContext) {
    a_commit_menu_follows_head(cx, CommitOpening::RightClick).await;
}

#[gpui::test]
async fn the_commit_actions_menu_follows_head(cx: &mut TestAppContext) {
    a_commit_menu_follows_head(cx, CommitOpening::Actions).await;
}

/// Menus that act on HEAD, and menus whose items wait for a write.
mod waiting_menus {
    use super::*;
    use core::prelude::v1::test;

    /// A whole press of `key`: GPUI's keyboard click waits for the key
    /// up.
    fn whole_press(cx: &mut VisualTestContext, key: &str) {
        let keystroke =
            gpui::Keystroke::parse_with_os(key, crate::shortcuts::host_os()).expect("a keystroke");
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
        next_frame(cx);
    }

    /// Opens the Changes Actions menu from the keyboard: the window's
    /// tab order moves focus onto its button, which draws its focus
    /// ring there, and Enter opens its menu with the keyboard's cursor
    /// on its first action.
    async fn open_changes_actions_from_the_keyboard(
        app: &Entity<GitTurtle>,
        cx: &mut VisualTestContext,
    ) {
        let ringed = |cx: &mut VisualTestContext| {
            let button = cx
                .debug_bounds("working-recovery-menu")
                .expect("the Actions button");
            !crate::appearance::painted_button(cx, button).1.is_empty()
        };
        for _ in 0..64 {
            if ringed(cx) {
                break;
            }
            cx.update(|window, cx| window.focus_next(cx));
            next_frame(cx);
        }
        assert!(ringed(cx), "keyboard focus reached Actions");
        whole_press(cx, "enter");
        crate::views::tests::settle(app, cx).await;
        next_frame(cx);
        assert_eq!(
            offered(cx, "Browse stashes…"),
            Some(true),
            "Enter on Actions opened its menu"
        );
    }

    /// The Changes Actions menu, opened from the keyboard with its
    /// cursor moved to Amend last commit…, is built again in place as a
    /// `git reset` outside the app moves HEAD to another commit: the
    /// cursor stays on Amend, and Enter there reviews the amend of HEAD
    /// as it now stands. Built from HEAD as it opened, and not again as
    /// HEAD moved, its Amend reviewed the commit HEAD had left, which
    /// the review refused ("Amend and Undo apply only to the displayed
    /// current tip").
    #[gpui::test]
    async fn the_changes_actions_menu_follows_head(cx: &mut TestAppContext) {
        const AMEND: &str = "Amend last commit…";
        let (fixture, app, cx) = clean_history_for_menus(cx).await;
        let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
        let head = |cx: &mut VisualTestContext| {
            app.read_with(cx, |app, _| {
                app.work_status
                    .as_ref()
                    .and_then(|status| status.head.clone())
                    .expect("HEAD")
            })
        };
        cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
        crate::views::tests::settle(&app, cx).await;
        next_frame(cx);
        open_changes_actions_from_the_keyboard(&app, cx).await;
        assert!(
            cursor_on(cx, "Browse stashes…"),
            "opened from the keyboard on its first action"
        );
        // Down from the first action to Amend, the keyboard's cursor.
        for _ in 0..8 {
            if cursor_on(cx, AMEND) {
                break;
            }
            cx.simulate_keystrokes("down");
            next_frame(cx);
        }
        assert!(cursor_on(cx, AMEND), "Down reached Amend");
        let opened = head(cx);
        fixture_git(&repository, &["reset", "-q", "--hard", "HEAD~1"]);
        refs_quietly_refreshed(&app, cx).await;
        let moved = head(cx);
        assert_ne!(moved, opened, "the reset moved HEAD");
        assert!(
            cursor_on(cx, AMEND),
            "the cursor stays on Amend as the menu is built again"
        );
        cx.simulate_keystrokes("enter");
        // The review is read on the operation executor.
        app.read_with(cx, |app, _| app.operations.drain());
        cx.executor().run_until_parked();
        next_frame(cx);
        assert_eq!(
            app.read_with(cx, |app, _| (
                app.operation_busy,
                app.operation_error_text()
            )),
            (None, None),
            "Amend reviews HEAD as it now stands"
        );
        assert!(dialog_open(cx), "the amend form opens for {moved}");
        close_dialog(cx);
        drop(fixture);
    }

    /// A write's reason at a row's end never widens a menu or shortens
    /// a command: at 18 pt in a 461 × 490 window, while the longest
    /// label a write runs under ("Checking rewrite publication
    /// destination…") refuses HEAD's right-click menu, each item's row
    /// stays where it was drawn at rest and its command is drawn whole,
    /// where it was at rest, and so again once the write ends. Drawn
    /// beside the command, the reason cut the commands to "Rev…" and
    /// "Undo l…", and the menu changed width as the reason came and
    /// went.
    #[gpui::test]
    async fn a_waiting_reason_moves_nothing_drawn(cx: &mut TestAppContext) {
        const LONGEST: &str = "Checking rewrite publication destination…";
        let (fixture, app, cx) = clean_history_for_menus(cx).await;
        cx.update(|window, cx| crate::appearance::apply_text_sizes(18, 12, window, cx));
        cx.simulate_resize(size(px(461.), px(490.)));
        crate::views::tests::settle(&app, cx).await;
        next_frame(cx);
        right_click(cx, "history-row-0");
        let drawn = |cx: &mut VisualTestContext, selector: String| {
            cx.debug_bounds(selector.clone().leak())
                .unwrap_or_else(|| panic!("{selector}"))
        };
        let rest: Vec<_> = COMMIT_ITEMS
            .iter()
            .map(|item| {
                (
                    drawn(cx, format!("menu-item: {item} · MenuItem")),
                    drawn(cx, format!("menu-row-text: {item}")),
                )
            })
            .collect();
        let busy = |cx: &mut VisualTestContext, label: Option<&'static str>| {
            app.update(cx, |app, cx| {
                app.operation_busy = label;
                cx.notify();
            });
            next_frame(cx);
            next_frame(cx);
        };
        busy(cx, Some(LONGEST));
        let spoken = crate::native_accessibility::MenuWait::named(LONGEST).spoken();
        for (item, (row, text)) in COMMIT_ITEMS.iter().zip(&rest) {
            let waiting = drawn(
                cx,
                format!("menu-item: {item}, {spoken} · MenuItem disabled"),
            );
            assert_eq!(waiting, *row, "{item}'s row stays where it was drawn");
            let command = drawn(cx, format!("menu-command: {item}"));
            assert!(
                (command.left() - text.left()).abs() < px(0.5)
                    && (command.size.width - text.size.width).abs() < px(0.5),
                "{item} drawn whole, {command:?}, as at rest {text:?}"
            );
        }
        // No row has room for "Checking…" after its command: no part of
        // the reason is drawn, the accessible name saying it whole.
        let rows: Vec<_> = rest.iter().map(|(row, _)| *row).collect();
        for item in COMMIT_ITEMS {
            assert_eq!(
                reason_drawn(cx, item, LONGEST, &rows),
                None,
                "{item}: no part of the reason is drawn"
            );
        }
        busy(cx, None);
        for (item, (row, _)) in COMMIT_ITEMS.iter().zip(&rest) {
            assert_eq!(
                drawn(cx, format!("menu-item: {item} · MenuItem")),
                *row,
                "{item}'s row once the write ends"
            );
        }
        cx.simulate_keystrokes("escape");
        next_frame(cx);
        cx.update(|window, cx| crate::appearance::apply_text_sizes(13, 12, window, cx));
        drop(fixture);
    }

    /// A press on the Changes Actions menu's Undo last local commit…
    /// that a commit outside the app and the quiet refresh after it
    /// come between, before the release, runs nothing: the menu is built
    /// again for the new HEAD, and the item at the pressed place, of the
    /// same label, would undo a commit the person never pressed. Kept
    /// across the rebuild by its label, the press reviewed the Undo of
    /// the new commit. A fresh click then reviews the Undo of HEAD as
    /// it stands.
    #[gpui::test]
    async fn a_press_on_undo_across_a_head_move_runs_nothing(cx: &mut TestAppContext) {
        const UNDO: &str = "Undo last local commit…";
        let (fixture, app, cx) = clean_history_for_menus(cx).await;
        let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
        cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
        crate::views::tests::settle(&app, cx).await;
        next_frame(cx);
        press(cx, "working-recovery-menu");
        next_frame(cx);
        let undo = cx
            .debug_bounds(format!("menu-item: {UNDO} · MenuItem").leak())
            .expect("Undo offered")
            .center();
        let reviewed = |app: &Entity<GitTurtle>, cx: &mut VisualTestContext| {
            app.read_with(cx, |app, _| app.operations.drain());
            cx.executor().run_until_parked();
            next_frame(cx);
            dialog_open(cx)
        };
        cx.simulate_mouse_move(undo, None, Modifiers::default());
        next_frame(cx);
        cx.simulate_mouse_down(undo, gpui::MouseButton::Left, Modifiers::default());
        commit_outside(&repository);
        refs_quietly_refreshed(&app, cx).await;
        cx.simulate_mouse_up(undo, gpui::MouseButton::Left, Modifiers::default());
        next_frame(cx);
        assert!(
            !reviewed(&app, cx),
            "the release across the HEAD move reviews nothing"
        );
        assert_eq!(
            offered(cx, UNDO),
            Some(true),
            "the menu stays open, built for the new HEAD"
        );
        cx.simulate_click(undo, Modifiers::default());
        assert!(reviewed(&app, cx), "a fresh click reviews the Undo");
        close_dialog(cx);
        drop(fixture);
    }

    /// A keyboard's Working row menu names the refresh, not the write,
    /// once a write ends and the status read it asked for has yet to
    /// land: "Delete untracked file…, available when refreshing
    /// finishes". Built again only as the write's refusal began or
    /// ended, it kept naming the write that had ended until the read
    /// landed.
    #[gpui::test]
    async fn a_keyboard_working_menu_names_the_refresh_after_its_write(cx: &mut TestAppContext) {
        let (_fixture, app, cx) = six_files_for_menus(cx).await;
        open_row_menu(&app, cx, "gamma.txt", Opening::Keyboard);
        let named = |cx: &mut VisualTestContext, cause: &str| {
            offered_plainly(
                cx,
                &format!("Delete untracked file…, available when {cause} finishes"),
            )
        };
        assert_eq!(offered(cx, "Delete untracked file…"), Some(true), "at rest");
        let write = held(
            &app,
            cx,
            gitturtle_core::WriteCommand::Stage {
                paths: vec![PathBuf::from("zeta.txt")],
            },
        );
        next_frame(cx);
        assert_eq!(named(cx, "working"), Some(false), "while the Stage runs");
        // The status read the Stage asks for as it ends waits behind
        // this.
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
                && app.status_task.is_some()
                && !app.working_paths.pending),
            "the Stage ended, its status read held, its rows standing"
        );
        assert_eq!(
            named(cx, "refreshing"),
            Some(false),
            "refused for the read, saying so"
        );
        assert_eq!(named(cx, "working"), None, "the ended Stage named no more");
        drop(status);
        crate::views::tests::settle(&app, cx).await;
        next_frame(cx);
    }

    /// A reason is drawn only where the room after its command holds
    /// its first word whole and an ellipsis, and otherwise not at all:
    /// at 13 pt in a 1,480 px window, while "Disconnecting GitTurtle
    /// from GitHub…" refuses the Changes Actions menu, each row shows
    /// "Disconnecting…" or more, or nothing ([`reason_drawn`]). Left out
    /// only below 2.5 rem, it read "Disco…" where the room was short.
    #[gpui::test]
    async fn a_waiting_reason_shows_its_first_word_or_nothing(cx: &mut TestAppContext) {
        const DISCONNECTING: &str = "Disconnecting GitTurtle from GitHub…";
        let (fixture, app, cx) = clean_history_for_menus(cx).await;
        cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
        crate::views::tests::settle(&app, cx).await;
        next_frame(cx);
        press(cx, "working-recovery-menu");
        next_frame(cx);
        app.update(cx, |app, cx| {
            app.operation_busy = Some(DISCONNECTING);
            cx.notify();
        });
        next_frame(cx);
        next_frame(cx);
        let spoken = crate::native_accessibility::MenuWait::named(DISCONNECTING).spoken();
        let items = [
            "Browse stashes…",
            "Amend last commit…",
            "Undo last local commit…",
        ];
        let rows: Vec<_> = items
            .iter()
            .map(|item| {
                cx.debug_bounds(format!("menu-item: {item}, {spoken} · MenuItem disabled").leak())
                    .unwrap_or_else(|| panic!("{item} names the request"))
            })
            .collect();
        for item in items {
            reason_drawn(cx, item, DISCONNECTING, &rows);
        }
        app.update(cx, |app, cx| {
            app.operation_busy = None;
            cx.notify();
        });
        next_frame(cx);
        cx.simulate_keystrokes("escape");
        next_frame(cx);
        drop(fixture);
    }

    /// The label a Fetch runs under, as the window's progress line
    /// shows it.
    const FETCHING: &str = "Fetching remote…";

    /// Starts a Fetch and holds it, as a slow network write.
    fn held_fetch(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) -> crate::operations::Held {
        let held = app.update(cx, |app, _| app.operations.hold());
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                let fetch = gitturtle_core::WriteCommand::Fetch {
                    remote: "origin".into(),
                    prune: false,
                };
                app.write(fetch, FETCHING, window, cx)
            })
        });
        next_frame(cx);
        held
    }

    /// Where the open menu draws `item`'s reason, `label`, the label
    /// its write runs under: after its command on its row, whole or
    /// ending in an ellipsis, and never narrower than the reason's first
    /// word with an ellipsis (`native_accessibility::wait_floor`); or, left
    /// out where the room after the command is shorter than that, on no
    /// row of the menu, `None`.
    fn reason_drawn(
        cx: &mut VisualTestContext,
        item: &str,
        label: &str,
        rows: &[Bounds<Pixels>],
    ) -> Option<Bounds<Pixels>> {
        let muted = cx.update(|_, cx| {
            gpui::Rgba::from(gpui_kit::component::Theme::global(cx).muted_foreground)
        });
        let spoken =
            crate::native_accessibility::MenuWait::named(String::from(label).leak()).spoken();
        let row = cx
            .debug_bounds(format!("menu-item: {item}, {spoken} · MenuItem disabled").leak())
            .unwrap_or_else(|| panic!("{item} names {label}"));
        let command = cx
            .debug_bounds(format!("menu-command: {item}").leak())
            .unwrap_or_else(|| panic!("{item}'s command"));
        let reason = cx
            .debug_bounds(format!("menu-reason: {item} · {label} · {muted:?}").leak())
            .unwrap_or_else(|| panic!("{item}'s reason"));
        if !row.intersects(&reason) {
            assert!(
                rows.iter().all(|row| !row.intersects(&reason)),
                "{item}'s reason, left out, {reason:?} lies on no row"
            );
            return None;
        }
        let floor = cx.update(|window, _| crate::native_accessibility::wait_floor(label, window));
        assert!(
            command.right() < reason.left()
                && reason.right() <= row.right()
                && reason.size.width >= floor - px(0.5),
            "{item}'s reason {reason:?}, at least {floor:?}, after {command:?} in {row:?}"
        );
        Some(reason)
    }

    /// Asserts that the open menu draws each of `items` refused for the
    /// running Fetch and saying so: its accessible name names the Fetch,
    /// and the Fetch's label stands after its command at its row's end in
    /// secondary text where the room the command leaves there holds it,
    /// and on no row where it does not ([`reason_drawn`]). Returns the
    /// items whose reason is drawn.
    fn wait_for_the_fetch<'a>(
        cx: &mut VisualTestContext,
        items: &[&'a str],
        when: &str,
    ) -> Vec<&'a str> {
        let rows: Vec<_> = items
            .iter()
            .map(|item| {
                let name = format!(
                    "menu-item: {item}, available when fetching remote finishes · MenuItem disabled"
                );
                cx.debug_bounds(name.clone().leak())
                    .unwrap_or_else(|| panic!("{when}: {name}"))
            })
            .collect();
        items
            .iter()
            .copied()
            .filter(|item| reason_drawn(cx, item, FETCHING, &rows).is_some())
            .collect()
    }

    /// Every menu that refuses items while a write runs says why by its
    /// cause, through one helper (`native_accessibility::waiting_item`):
    /// during a Fetch, a History commit's menu and a Working row's,
    /// opened before it started and built again as it did, its rows
    /// standing, and a navigator branch's and worktree's and the
    /// Changes Actions menu, opened while it runs, read each item the
    /// Fetch refuses as "<item>, available when fetching remote
    /// finishes", with "Fetching remote…" at the row's end. An item
    /// refused for a reason of its own, as Save changes to stash… with
    /// nothing to stash, says nothing of the Fetch. Only a Working row's
    /// menu said why, and only while its rows were prepared; the others
    /// refused their items with nothing to say why. (A project row's
    /// menu is covered in `project_pane::tests`.)
    #[gpui::test]
    async fn menus_name_the_fetch_their_items_wait_for(cx: &mut TestAppContext) {
        let (fixture, app, cx) = clean_history_for_menus(cx).await;
        let branch = app.read_with(cx, |app, _| {
            app.nav_rows
                .iter()
                .position(|row| matches!(row, crate::NavRow::Branch(..)))
                .expect("a branch in the navigator")
        });
        let branch: &'static str = format!("nav-row-{branch}").leak();

        right_click(cx, "history-row-0");
        assert_eq!(offered(cx, "Revert this commit…"), Some(true), "at rest");
        let held = held_fetch(&app, cx);
        next_frame(cx);
        wait_for_the_fetch(cx, &COMMIT_ITEMS, "HEAD's commit menu");
        cx.simulate_keystrokes("escape");
        next_frame(cx);

        right_click(cx, branch);
        wait_for_the_fetch(cx, &["Branch actions…"], "a branch's menu");
        cx.simulate_keystrokes("escape");
        next_frame(cx);

        let worktree = app.update(cx, |app, cx| {
            app.nav_mode = crate::NavMode::Worktrees;
            app.rebuild_navigation(cx);
            app.nav_rows
                .iter()
                .position(|row| matches!(row, crate::NavRow::Worktree(_)))
                .expect("the repository's own worktree in the navigator")
        });
        next_frame(cx);
        right_click(cx, format!("nav-row-{worktree}").leak());
        wait_for_the_fetch(cx, &WORKTREE_ITEMS, "a worktree's menu");
        cx.simulate_keystrokes("escape");
        next_frame(cx);
        release(&app, held, cx).await;
        app.update(cx, |app, _| app.operation_error = None);

        cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
        crate::views::tests::settle(&app, cx).await;
        next_frame(cx);
        let held = held_fetch(&app, cx);
        press(cx, "working-recovery-menu");
        next_frame(cx);
        let drawn = wait_for_the_fetch(
            cx,
            &[
                "Browse stashes…",
                "Amend last commit…",
                "Undo last local commit…",
            ],
            "the Changes Actions menu",
        );
        // At 13 pt in a 1,480 px window, Browse stashes…, far shorter
        // than the menu's widest command, has the room for it.
        assert!(
            drawn.contains(&"Browse stashes…"),
            "Browse stashes…'s reason is drawn: {drawn:?}"
        );
        assert!(
            cx.debug_bounds("menu-item: Save changes to stash… · MenuItem disabled")
                .is_some(),
            "Save changes to stash…, with nothing to stash, says nothing of the Fetch"
        );
        cx.simulate_keystrokes("escape");
        next_frame(cx);
        release(&app, held, cx).await;
        app.update(cx, |app, _| app.operation_error = None);
        quiet_reads_land(&app, cx);
        crate::views::tests::settle(&app, cx).await;

        // A Working row's menu, its rows standing.
        let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
        std::fs::write(repository.join("extra.txt"), "extra\n").unwrap();
        refreshed(&app, cx).await;
        rows_arrived(&app, cx).await;
        draw(cx);
        let row: &'static str = format!(
            "working-row-{}",
            position_of(&app, cx, "extra.txt", ChangeArea::Unstaged)
        )
        .leak();
        right_click(cx, row);
        assert_eq!(offered(cx, "Delete untracked file…"), Some(true), "at rest");
        let held = held_fetch(&app, cx);
        next_frame(cx);
        assert!(
            !app.read_with(cx, |app, _| app.working_paths.pending),
            "the rows stand"
        );
        wait_for_the_fetch(
            cx,
            &["Ignore…", "Delete untracked file…"],
            "a Working row's menu",
        );
        cx.simulate_keystrokes("escape");
        next_frame(cx);
        release(&app, held, cx).await;
        drop(fixture);
    }

    /// The branch picker's and the Git profile picker's menus say why a
    /// write refuses their items, as every other menu that follows
    /// writes does: each opened at rest and built again in place as a
    /// Fetch starts, every item the Fetch refuses reads "<item>,
    /// available when fetching remote finishes" with "Fetching remote…"
    /// in the room its command leaves, and its row stays where it was
    /// drawn at rest, so the reason never widens the menu. Both once
    /// refused their items with nothing to say why.
    #[gpui::test]
    async fn the_pickers_menus_name_the_fetch_and_move_nothing(cx: &mut TestAppContext) {
        let (fixture, app, cx) = clean_history_for_menus(cx).await;
        for (picker, items) in [
            (
                "current-branch",
                &[
                    "Find or create a branch…",
                    "Current branch settings…",
                    "Manage another branch…",
                    "Create from a remote branch…",
                ][..],
            ),
            ("profile-button", &["Manage profiles…"][..]),
        ] {
            press(cx, picker);
            let rest: Vec<_> = items
                .iter()
                .map(|item| {
                    cx.debug_bounds(format!("menu-item: {item} · MenuItem").leak())
                        .unwrap_or_else(|| panic!("{picker}: {item} at rest"))
                })
                .collect();
            let held = held_fetch(&app, cx);
            next_frame(cx);
            for (item, rest) in items.iter().zip(&rest) {
                let name = format!(
                    "menu-item: {item}, available when fetching remote finishes · MenuItem disabled"
                );
                let waiting = cx
                    .debug_bounds(name.clone().leak())
                    .unwrap_or_else(|| panic!("{picker}: {name}"));
                assert_eq!(
                    waiting, *rest,
                    "{picker}: {item}'s row stays where it was drawn at rest"
                );
            }
            wait_for_the_fetch(cx, items, picker);
            cx.simulate_keystrokes("escape");
            next_frame(cx);
            release(&app, held, cx).await;
            app.update(cx, |app, _| app.operation_error = None);
            // The Fetch's reload lands on the window's reader, which
            // `settle` does not wait for, before the next picker opens
            // at rest: until then its items wait for "Refreshing…".
            quiet_reads_land(&app, cx);
        }
        drop(fixture);
    }
}

/// Whether the open menu's keyboard cursor is on `item`, available: the
/// item's row draws the toolkit's `list_active` fill, which only the
/// keyboard's cursor draws.
fn cursor_on(cx: &mut VisualTestContext, item: &str) -> bool {
    let bounds = cx
        .debug_bounds(format!("menu-item: {item} · MenuItem").leak())
        .unwrap_or_else(|| panic!("{item} offered"));
    let fill = cx.update(|_, cx| {
        gpui_kit::Background::from(gpui_kit::component::Theme::global(cx).list_active)
    });
    crate::appearance::painted_row(cx, bounds).0.contains(&fill)
}

/// Commits outside the app, as a terminal beside it does, moving HEAD
/// to a new commit of the same tree, which leaves every file's status as
/// it was, what is staged included.
fn commit_outside(repository: &std::path::Path) {
    fixture_git(
        repository,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-q",
            "--allow-empty",
            "--only",
            "-m",
            "Outside",
        ],
    );
}

/// A working row's right-click menu, its keyboard's cursor moved to
/// Delete untracked file…, keeps it there as HEAD moves under it, as a
/// commit outside the app moves it: the menu reads nothing HEAD changes
/// and is not built again. Built again whenever HEAD moved, it lost its
/// highlight.
#[gpui::test]
async fn a_right_click_working_menu_keeps_its_cursor_as_head_moves(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = six_files_for_menus(cx).await;
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let head = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| {
            app.work_status
                .as_ref()
                .and_then(|status| status.head.clone())
        })
    };
    open_row_menu(&app, cx, "gamma.txt", Opening::RightClick);
    cx.simulate_keystrokes("down down down");
    next_frame(cx);
    assert!(
        cursor_on(cx, "Delete untracked file…"),
        "Down past Stage and Ignore… moved the cursor to Delete untracked file…"
    );
    let before = head(cx);
    commit_outside(&repository);
    quietly_refreshed(&app, cx);
    next_frame(cx);
    assert_ne!(head(cx), before, "the commit moved HEAD");
    assert!(
        cursor_on(cx, "Delete untracked file…"),
        "the cursor stays on Delete untracked file… as HEAD moves"
    );
    assert!(!cursor_on(cx, "Ignore…"), "and only there");
}

/// A navigator worktree's keyboard menu, its cursor moved to Remove
/// worktree…, keeps it there as HEAD moves, as a commit outside the app
/// moves it, which the refresh after it reads with the navigator's rows:
/// a branch's or a worktree's menu reads nothing HEAD changes and is not
/// built again. Built again whenever HEAD moved, its cursor went back to
/// Worktree actions…, so Enter just after the refresh reviewed the
/// worktree rather than removing it. A branch's menu, built the same
/// way, holds one item, so its cursor cannot show it.
#[gpui::test]
async fn a_keyboard_worktree_menu_keeps_its_cursor_as_head_moves(cx: &mut TestAppContext) {
    let (fixture, app, cx) = history_window_from(cx, history_script(40, 3)).await;
    cx.simulate_resize(size(px(1480.), px(980.)));
    cx.update(|_, cx| {
        crate::shortcuts::bind_keys(cx);
        crate::native_accessibility::bind_keys(cx);
    });
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    fixture_git(&repository, &["reset", "-q", "--hard"]);
    refs_quietly_refreshed(&app, cx).await;
    let row = |cx: &mut VisualTestContext| {
        app.update(cx, |app, cx| {
            app.nav_mode = crate::NavMode::Worktrees;
            app.rebuild_navigation(cx);
            app.nav_rows
                .iter()
                .position(|row| matches!(row, crate::NavRow::Worktree(_)))
        })
    };
    let row = row(cx).expect("the repository's own worktree in the navigator");
    let head = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| {
            app.work_status
                .as_ref()
                .and_then(|status| status.head.clone())
        })
    };
    open_keyed_menu(&app, cx, KeyedRow::Worktree(row), "shift-f10").await;
    keyed_items(&app, cx, &WORKTREE_ITEMS, true, "at rest");
    assert!(
        cursor_on(cx, "Worktree actions…"),
        "it opens on its first item"
    );
    cx.simulate_keystrokes("down");
    next_frame(cx);
    assert!(cursor_on(cx, "Remove worktree…"), "Down moved the cursor");
    let before = head(cx);
    commit_outside(&repository);
    refs_quietly_refreshed(&app, cx).await;
    assert_ne!(head(cx), before, "the commit moved HEAD");
    assert!(
        app.read_with(cx, |app, _| app.nav_menu.is_some()),
        "the menu stays open on its row"
    );
    keyed_items(&app, cx, &WORKTREE_ITEMS, true, "after HEAD moved");
    assert!(
        cursor_on(cx, "Remove worktree…"),
        "the cursor stays on Remove worktree… as HEAD moves"
    );
    assert!(!cursor_on(cx, "Worktree actions…"), "and only there");
    cx.simulate_keystrokes("escape");
    next_frame(cx);
    drop(fixture);
}

/// A navigator branch's keyboard menu stays open through a quiet refresh
/// that changes nothing, and closes, with focus back on the tree, once
/// its branch is deleted or renamed outside the app and the refresh
/// moves the tree's rows: its row then holds another branch, which
/// Branch actions… would have acted on the old name of.
#[gpui::test]
async fn a_keyboard_branch_menu_closes_once_its_branch_goes(cx: &mut TestAppContext) {
    let (fixture, app, cx) = history_window_from(cx, history_script(40, 3)).await;
    cx.simulate_resize(size(px(1480.), px(980.)));
    cx.update(|_, cx| {
        crate::shortcuts::bind_keys(cx);
        crate::native_accessibility::bind_keys(cx);
    });
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let git = |arguments: &[&str]| fixture_git(&repository, arguments);
    git(&["reset", "-q", "--hard"]);
    git(&["branch", "doomed"]);
    git(&["branch", "renamed"]);
    refs_quietly_refreshed(&app, cx).await;
    let row_of = |cx: &mut VisualTestContext, name: &str| {
        app.read_with(cx, |app, _| {
            app.nav_rows.iter().position(|row| {
                matches!(row, crate::NavRow::Branch(branch, _)
                    if app.branches[*branch].name == name)
            })
        })
    };
    let item = ["Branch actions…"];
    let changes: [(&str, &[&str]); 2] = [
        ("doomed", &["branch", "-D", "doomed"]),
        ("renamed", &["branch", "-m", "renamed", "zz-renamed"]),
    ];
    for (name, change) in changes {
        let row = row_of(cx, name).unwrap_or_else(|| panic!("{name} in the navigator"));
        open_keyed_menu(&app, cx, KeyedRow::Branch(row), "shift-f10").await;
        keyed_items(&app, cx, &item, true, &format!("{name} at rest"));
        refs_quietly_refreshed(&app, cx).await;
        assert!(
            app.read_with(cx, |app, _| app.nav_menu.is_some()),
            "{name}: a refresh that changes nothing keeps the menu"
        );
        keyed_items(&app, cx, &item, true, &format!("{name} after that refresh"));
        git(change);
        refs_quietly_refreshed(&app, cx).await;
        assert_eq!(row_of(cx, name), None, "{name} left the navigator");
        assert!(
            app.read_with(cx, |app, _| app.nav_menu.is_none()),
            "{name}: the menu closed once its branch left the row"
        );
        assert_eq!(offered(cx, item[0]), None, "{name}: nothing is offered");
        assert!(
            cx.update(|window, cx| app.read(cx).nav_focus.is_focused(window)),
            "{name}: focus is back on the tree"
        );
    }
    drop(fixture);
}

/// A branch created above the navigator's cursor row, outside the app,
/// leaves the cursor on its branch as the quiet refresh moves that row
/// down, and with it the menus open on the row: Shift-F10's stays open,
/// drawn below the branch's row where it now stands, and a right-click's
/// moves with that row. Keyed by their place, the cursor passed to the
/// branch that moved into it, the keyboard's menu closed and a
/// right-click's stayed beside the place.
#[gpui::test]
async fn the_navigator_keeps_its_cursor_and_menus_on_their_branch_as_one_arrives_above(
    cx: &mut TestAppContext,
) {
    const ACTIONS: &str = "menu-item: Branch actions… · MenuItem";
    let (fixture, app, cx) = history_window_from(cx, history_script(40, 3)).await;
    cx.simulate_resize(size(px(1480.), px(980.)));
    cx.update(|_, cx| {
        crate::shortcuts::bind_keys(cx);
        crate::native_accessibility::bind_keys(cx);
    });
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let git = |arguments: &[&str]| fixture_git(&repository, arguments);
    git(&["reset", "-q", "--hard"]);
    git(&["branch", "topic"]);
    refs_quietly_refreshed(&app, cx).await;
    let row_of = |cx: &mut VisualTestContext, name: &str| {
        app.read_with(cx, |app, _| {
            app.nav_rows.iter().position(|row| {
                matches!(row, crate::NavRow::Branch(branch, _)
                    if app.branches[*branch].name == name)
            })
        })
    };
    let cursor = |cx: &mut VisualTestContext| app.read_with(cx, |app, _| app.nav_cursor);
    let arrivals = ["aardvark", "abacus"];

    // The keyboard's menu, on the cursor row.
    let topic = row_of(cx, "topic").expect("topic in the navigator");
    open_keyed_menu(&app, cx, KeyedRow::Branch(topic), "shift-f10").await;
    git(&["branch", arrivals[0]]);
    refs_quietly_refreshed(&app, cx).await;
    let moved = row_of(cx, "topic").expect("topic stays");
    let arrived = row_of(cx, arrivals[0]).expect("the new branch in the navigator");
    assert!(
        arrived < moved && moved > topic,
        "a row arrived above topic's"
    );
    assert_eq!(cursor(cx), Some(moved), "the cursor stays on topic");
    assert!(
        app.read_with(cx, |app, _| app.nav_menu.is_some()),
        "the menu stays open on topic"
    );
    next_frame(cx);
    let row = cx
        .debug_bounds(format!("nav-row-{moved}").leak())
        .expect("topic's row");
    let item = cx.debug_bounds(ACTIONS).expect("the menu's item");
    assert!(
        item.top() >= row.bottom(),
        "the menu {item:?} lies below topic's row {row:?} where it now stands"
    );
    cx.simulate_keystrokes("escape");
    next_frame(cx);
    assert!(
        cx.update(|window, cx| app.read(cx).nav_focus.is_focused(window)),
        "Escape returns focus to the tree"
    );
    assert_eq!(cursor(cx), Some(moved), "on topic");

    // A right-click's menu, on topic's row.
    let before = cx
        .debug_bounds(format!("nav-row-{moved}").leak())
        .expect("topic's row");
    right_click(cx, format!("nav-row-{moved}").leak());
    let opened = cx.debug_bounds(ACTIONS).expect("the right-click's menu");
    git(&["branch", arrivals[1]]);
    refs_quietly_refreshed(&app, cx).await;
    next_frame(cx);
    let now = row_of(cx, "topic").expect("topic stays");
    assert!(now > moved, "another row arrived above topic's");
    let after = cx
        .debug_bounds(format!("nav-row-{now}").leak())
        .expect("topic's row");
    let item = cx
        .debug_bounds(ACTIONS)
        .expect("the right-click's menu stays open");
    let (row_moved, menu_moved) = (after.top() - before.top(), item.top() - opened.top());
    assert!(
        (row_moved - menu_moved).abs() < px(0.5),
        "the menu moved {menu_moved:?} with topic's row, which moved {row_moved:?}"
    );
    cx.simulate_keystrokes("escape");
    next_frame(cx);
    drop(fixture);
}

/// The navigator's last branch, deleted outside the app under its open
/// keyboard menu, closes the menu and leaves the cursor on the row
/// before it, focus back on the tree. It went to the top.
#[gpui::test]
async fn the_navigator_cursor_goes_to_the_row_before_as_its_last_branch_goes(
    cx: &mut TestAppContext,
) {
    let (fixture, app, cx) = history_window_from(cx, history_script(40, 3)).await;
    cx.simulate_resize(size(px(1480.), px(980.)));
    cx.update(|_, cx| {
        crate::shortcuts::bind_keys(cx);
        crate::native_accessibility::bind_keys(cx);
    });
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let git = |arguments: &[&str]| fixture_git(&repository, arguments);
    git(&["reset", "-q", "--hard"]);
    git(&["branch", "zz-last"]);
    refs_quietly_refreshed(&app, cx).await;
    let last = app.read_with(cx, |app, _| {
        let last = app.nav_rows.len() - 1;
        assert!(
            matches!(app.nav_rows[last], crate::NavRow::Branch(branch, _)
                if app.branches[branch].name == "zz-last"),
            "zz-last is the tree's last row"
        );
        last
    });
    open_keyed_menu(&app, cx, KeyedRow::Branch(last), "shift-f10").await;
    git(&["branch", "-D", "zz-last"]);
    refs_quietly_refreshed(&app, cx).await;
    next_frame(cx);
    assert!(
        app.read_with(cx, |app, _| app.nav_menu.is_none()),
        "the menu closed with its branch"
    );
    assert!(
        cx.update(|window, cx| app.read(cx).nav_focus.is_focused(window)),
        "focus is back on the tree"
    );
    app.read_with(cx, |app, _| {
        assert_eq!(
            app.nav_cursor,
            Some(last - 1),
            "the cursor on the row before"
        );
        assert!(
            matches!(app.nav_rows[last - 1], crate::NavRow::Branch(..)),
            "a branch's row"
        );
    });
    drop(fixture);
}

/// A commit that arrives above History's top row moves that row down,
/// and a right-click's menu open on it moves with it: the row is keyed by
/// its commit, not its index, which the arriving commit takes. Keyed by
/// the index, the menu stayed beside the place, over the commit that
/// arrived, whose own frame then built it.
#[gpui::test]
async fn a_history_rows_menu_stays_with_its_commit_as_one_arrives_above(cx: &mut TestAppContext) {
    const REVERT: &str = "menu-item: Revert this commit… · MenuItem";
    let (fixture, app, cx) = history_window_from(cx, history_script(40, 3)).await;
    cx.simulate_resize(size(px(1480.), px(980.)));
    next_frame(cx);
    let before = cx.debug_bounds("history-row-0").expect("the top row");
    right_click(cx, "history-row-0");
    let opened = cx.debug_bounds(REVERT).expect("the row's menu");
    app.update(cx, |app, cx| {
        let top = app.commits[0].clone();
        app.commits.insert(
            0,
            gitturtle_core::Commit {
                oid: "f".repeat(40),
                parents: vec![top.oid.clone()],
                subject: "Arrived above".into(),
                ..top
            },
        );
        app.graph.insert(0, crate::graph::GraphRow::default());
        app.selected_commit = app.selected_commit.map(|index| index + 1);
        app.filter_history_retaining_scroll(cx);
        cx.notify();
    });
    next_frame(cx);
    next_frame(cx);
    let after = cx
        .debug_bounds("history-row-1")
        .expect("the first commit's row");
    let item = cx.debug_bounds(REVERT).expect("the menu stays open");
    let (row_moved, menu_moved) = (after.top() - before.top(), item.top() - opened.top());
    assert!(row_moved > px(0.), "the first commit's row moved down");
    assert!(
        (row_moved - menu_moved).abs() < px(0.5),
        "the menu moved {menu_moved:?} with its commit's row, which moved {row_moved:?}"
    );
    cx.simulate_keystrokes("escape");
    next_frame(cx);
    drop(fixture);
}

/// A changed file's keyboard menu, whose File history… reads nothing a
/// write or a pause changes, is built once: a write's start and end leave
/// it as it was, and its keyboard's cursor with it. Following writes, it
/// was built again at each, its cursor sent back to the first item.
#[gpui::test]
async fn a_changed_files_keyboard_menu_is_built_once(cx: &mut TestAppContext) {
    let (fixture, app, cx) = history_window_from(cx, history_script(40, 3)).await;
    cx.simulate_resize(size(px(1480.), px(980.)));
    cx.update(|_, cx| {
        crate::shortcuts::bind_keys(cx);
        crate::native_accessibility::bind_keys(cx);
    });
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    fixture_git(&repository, &["reset", "-q", "--hard"]);
    refreshed(&app, cx).await;
    // HEAD's first changed file highlighted, as Back from Compare leaves
    // it, its list focused.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.show_history(window, cx);
            app.select_commit(0, window, cx);
        })
    });
    crate::views::tests::settle(&app, cx).await;
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            assert!(!app.files.is_empty(), "the commit's changed files");
            app.selected_file = Some(0);
            app.pane = Pane::Files;
            window.focus(&app.file_focus, cx);
            cx.notify();
        })
    });
    next_frame(cx);
    cx.simulate_keystrokes("shift-f10");
    next_frame(cx);
    let menu = app.read_with(cx, |app, _| {
        app.file_menu
            .as_ref()
            .expect("the changed file's menu")
            .menu()
            .clone()
    });
    assert_eq!(offered(cx, "File history…"), Some(true), "the menu opened");
    // How often the menu is built again.
    let built = std::rc::Rc::new(std::cell::Cell::new(0));
    let _built = cx.update(|_, cx| {
        let built = built.clone();
        cx.observe(&menu, move |_, _| built.set(built.get() + 1))
    });
    let write = held_write(&app, cx);
    next_frame(cx);
    release(&app, write, cx).await;
    next_frame(cx);
    assert_eq!(built.get(), 0, "a write's start and end build it no more");
    assert_eq!(
        offered(cx, "File history…"),
        Some(true),
        "the menu stays open"
    );
    cx.simulate_keystrokes("escape");
    next_frame(cx);
    drop(fixture);
}

/// However a right-click menu closes, by Escape, a press outside it on
/// the Changes heading, which gives focus to the window's root, or a
/// resize, as a tiling compositor's re-tile does, focus returns to the
/// list it was opened from, whose keys reach it again: Down moves the
/// selection and Shift-F10 opens the keyboard's menu. So it does after a right-click
/// on another row, or a third, or on the same row again, closes the menu
/// open there and opens the row's own, and when the menu's row goes, as
/// a quiet refresh takes away the row of a file deleted outside the app,
/// with no dismissal at all. The resize's dismissal skipped the menu's
/// own Cancel and left focus on the menu, which no frame drew, so Down,
/// Space and Shift-F10 stopped reaching the list; the press on the
/// heading left focus on the root, where nothing showed it; a menu
/// opened by a right-click on another row returned focus to the menu it
/// closed, which no frame drew either; and a menu that went with its row
/// left focus on its released handle, nothing focused. The app's keys are
/// bound here as the app binds them; a test window binds none of them
/// (`views::tests::init_app`).
#[gpui::test]
async fn a_right_click_menus_focus_returns_to_its_list_however_it_closes(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = six_files(cx).await;
    // Tall enough that every row is drawn, zeta's too, after the resize.
    cx.simulate_resize(size(px(1480.), px(1300.)));
    draw(cx);
    cx.update(|_, cx| {
        crate::shortcuts::bind_keys(cx);
        crate::native_accessibility::bind_keys(cx);
    });
    let list = app.read_with(cx, |app, _| app.file_focus.clone());
    let focused = |cx: &mut VisualTestContext| cx.update(|window, _| list.is_focused(window));
    // [Staged 2, alpha, beta, Unstaged 4, delta, epsilon, gamma, zeta]
    let row_of = |cx: &mut VisualTestContext, position: usize| {
        app.read_with(cx, |app, _| match app.actionable_working_rows()[position] {
            workspace::WorkingRow::File(index, area) => Some((index, area)),
            _ => None,
        })
    };
    let (delta, epsilon) = (row_of(cx, 4), row_of(cx, 5));
    let item = "Delete untracked file…";
    // How far below the pointer a right-click menu draws its item.
    let below = |cx: &mut VisualTestContext, pointer: Point<Pixels>| {
        cx.debug_bounds(format!("menu-item: {item} · MenuItem").leak())
            .map(|drawn| f32::from(drawn.top() - pointer.y))
    };
    let (delta_row, epsilon_row, gamma_row, zeta_row) = (
        "working-row-4",
        "working-row-5",
        "working-row-6",
        "working-row-7",
    );
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    // The rows each case right-clicks in turn, each while the menu the
    // one before opened is still open, and how it closes the last. Its
    // row going takes zeta's, the last row, away, so it comes last.
    let cases: [(&str, &[&'static str]); 7] = [
        ("Escape", &[delta_row]),
        ("a press outside", &[delta_row]),
        ("a resize", &[delta_row]),
        ("Escape", &[epsilon_row, delta_row]),
        ("Escape", &[epsilon_row, delta_row, gamma_row]),
        ("Escape", &[delta_row, delta_row]),
        ("its row going", &[zeta_row]),
    ];
    let mut offset = None;
    for (closing, rows) in cases {
        let case = format!("{closing} after a right-click on {rows:?}");
        // delta selected, the list focused.
        let row = cx.debug_bounds(delta_row).expect("delta's row");
        cx.simulate_click(row.center(), Modifiers::default());
        cx.update(|window, cx| list.focus(window, cx));
        next_frame(cx);
        assert_eq!(app.read_with(cx, |app, _| app.working_selected), delta);
        for (turn, selector) in rows.iter().enumerate() {
            // The first right-click where `right_click` presses; each
            // later one left of the open menu's leading edge, which
            // starts at the pointer before, so that it lands on the row
            // and not on a menu tall enough to reach it.
            let bounds = cx.debug_bounds(selector).expect(selector);
            let inset = px([16., 9., 3.][turn]);
            let pointer = point(bounds.left() + inset, bounds.center().y);
            cx.simulate_mouse_move(pointer, None, Modifiers::default());
            cx.simulate_mouse_down(pointer, gpui::MouseButton::Right, Modifiers::default());
            cx.simulate_mouse_up(pointer, gpui::MouseButton::Right, Modifiers::default());
            cx.executor().run_until_parked();
            next_frame(cx);
            next_frame(cx);
            // The row's own menu, at its pointer.
            let drawn =
                below(cx, pointer).unwrap_or_else(|| panic!("{case}: {selector}'s menu opened"));
            let offset = *offset.get_or_insert(drawn);
            assert!(
                (drawn - offset).abs() < 1.,
                "{case}: {selector}'s menu opened at its pointer"
            );
            assert!(!focused(cx), "{case}: the menu holds focus");
        }
        match closing {
            "Escape" => cx.simulate_keystrokes("escape"),
            "a press outside" => {
                // On the Changes heading above the list, which gives
                // focus to the window's root. A press on a row focused
                // the list itself, whatever the menu's dismissal did.
                let heading = cx
                    .debug_bounds("working-header-label")
                    .expect("the Changes heading");
                cx.simulate_click(heading.center(), Modifiers::default());
            }
            "a resize" => {
                let viewport = cx.update(|window, _| window.viewport_size());
                cx.simulate_resize(size(viewport.width - px(80.), viewport.height - px(80.)));
            }
            _ => {
                // Deleted outside the app, its row goes with the quiet
                // refresh after it, and the menu with the row: no
                // dismissal comes.
                std::fs::remove_file(repository.join("zeta.txt")).unwrap();
                refreshed(&app, cx).await;
                assert_eq!(
                    app.read_with(cx, |app, _| app.working_rows.len()),
                    7,
                    "{case}: zeta's row went"
                );
            }
        }
        cx.executor().run_until_parked();
        next_frame(cx);
        assert_eq!(offered(cx, item), None, "{case}: the menu closed");
        assert!(focused(cx), "{case}: focus is back on the list");
        cx.simulate_keystrokes("down");
        next_frame(cx);
        assert_eq!(
            app.read_with(cx, |app, _| app.working_selected),
            epsilon,
            "{case}: Down reached the list"
        );
        cx.simulate_keystrokes("shift-f10");
        next_frame(cx);
        assert!(
            app.read_with(cx, |app, _| app.file_menu.is_some()),
            "{case}: Shift-F10 opened the keyboard's menu"
        );
        assert_eq!(offered(cx, item), Some(true), "{case}: epsilon's menu");
        cx.simulate_keystrokes("escape");
        next_frame(cx);
        assert!(
            app.read_with(cx, |app, _| app.file_menu.is_none()) && focused(cx),
            "{case}: Escape closed the keyboard's menu"
        );
    }
}
