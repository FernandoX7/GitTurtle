use super::*;
use ::core::prelude::v1::test;

/// Review restore…'s preparation cancelled, as another stash is chosen
/// or Stashes closes, runs the working read Refresh asked for while the
/// restoration was prepared, as a form's Cancel does
/// (`GitTurtle::cancel_recovery_preparation`): the preparation's end,
/// which would have read it, never runs. The read stayed noted, and the
/// working state stayed as read before it until something else ended.
#[gpui::test]
async fn a_refresh_asked_for_while_review_restore_prepares_runs_once_it_is_cancelled(
    cx: &mut gpui::TestAppContext,
) {
    let (fixture, app, cx) =
        crate::views::tests::history_window_from(cx, crate::views::tests::history_script(3, 3))
            .await;
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let _git = two_stashes(&repository);
    cx.simulate_resize(size(px(1480.), px(980.)));
    let browser = |cx: &mut gpui::VisualTestContext| {
        app.read_with(cx, |app, _| app.recovery.browser.clone())
            .and_then(|browser| browser.upgrade())
            .expect("Stashes is open")
    };
    let listed = |cx: &mut gpui::VisualTestContext, path: &str| {
        app.read_with(cx, |app, _| {
            app.work_status.as_ref().is_some_and(|status| {
                status
                    .entries
                    .iter()
                    .any(|entry| entry.path == std::path::Path::new(path))
            })
        })
    };
    for (index, cancel) in ["Index only chosen", "Stashes closed"]
        .into_iter()
        .enumerate()
    {
        open_selected_stash(&app, cx).await;
        let stashes = browser(cx);
        // Review restore…, held as a slow disk holds it, and Refresh.
        let held = app.update(cx, |app, _| app.operations.hold());
        press_review_restore(&stashes, cx);
        assert_eq!(
            app.read_with(cx, |app, _| app.operation_busy),
            Some(PREPARING),
            "{cancel}: the restoration is prepared"
        );
        let later = format!("later-{index}.txt");
        std::fs::write(repository.join(&later), "later\n").unwrap();
        cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
        assert!(
            app.read_with(cx, |app, _| app.working_read_deferred.is_some()),
            "{cancel}: Refresh waits for the preparation"
        );
        if index == 0 {
            let row = cx
                .debug_bounds("saved-stash-row-1")
                .expect("Index only's row");
            cx.simulate_click(row.center(), Modifiers::none());
            StashBrowser::lands(&stashes, cx);
            drop(stashes);
        } else {
            // The dialog holds the browser's only handle, whose release
            // cancels.
            drop(stashes);
            cx.simulate_keystrokes("escape");
            crate::views::tests::draw(cx);
        }
        app.read_with(cx, |app, _| {
            assert_eq!(app.operation_busy, None, "{cancel}: cancelled");
            assert_eq!(
                app.working_read_deferred, None,
                "{cancel}: the read Refresh asked for is taken up"
            );
            assert!(app.status_task.is_some(), "{cancel}: and runs");
        });
        drop(held);
        recovery_lands(&app, cx);
        crate::views::tests::settle(&app, cx).await;
        assert!(
            listed(cx, &later),
            "{cancel}: Refresh read the working state"
        );
        cx.update(|window, cx| window.close_all_dialogs(cx));
        crate::views::tests::draw(cx);
    }
    drop(fixture);
}

/// Review restore… in Stashes reads the pause in the core rather than
/// refuse from the one the window read last. A merge aborted in a
/// terminal, unseen, no longer refuses it: Stashes gives way to the
/// Restore stash review, as before the window refused from its cache,
/// and the window reads its working state again. A merge that is paused
/// refuses it in place, in 461 × 490 and 1480 × 980 windows at 13 and
/// 18 pt: Stashes stays open with its stash selected, the footer note
/// beside Review restore… says why, whole in the detail's view and
/// beneath the control, a status that the window's alert says at once
/// on each refusal, and nowhere else, and once a read finds the merge
/// ended the note says so, which the window's announcement says once
/// speech pauses. Refused from the
/// window's cache, Stashes closed and the window's error that said why
/// went with the quiet read that found the merge ended, within 0.3 s
/// natively, so nothing showed and the selection was lost. Pressed from
/// the keyboard, Review restore… keeps focus and its ring whole as the
/// refusal lands, so Space presses it again; at 18 pt in the 461 × 490
/// window, where the detail is about 60 px tall, the refusal keeps one
/// line beneath it. The detail scrolled to show the whole two-line
/// refusal there and cut Review restore…'s ring. The refusal's node is
/// static text that reports the part of it the window draws, cut at the
/// detail's foot once the detail scrolls it half past there, where it
/// reported its whole layout.
#[gpui::test]
async fn review_restore_reads_the_pause_and_answers_in_stashes(cx: &mut gpui::TestAppContext) {
    let (fixture, app, cx) =
        crate::views::tests::history_window_from(cx, crate::views::tests::history_script(3, 3))
            .await;
    // The app's palette, whose accent draws the keyboard ring.
    crate::focus_ring::sweep::prepare(&app, cx);
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let git = two_stashes(&repository);
    let browser = |cx: &mut gpui::VisualTestContext| {
        app.read_with(cx, |app, _| app.recovery.browser.clone())
            .and_then(|browser| browser.upgrade())
    };
    let slack = px(0.5);
    let inside = |inner: Bounds<Pixels>, outer: Bounds<Pixels>| {
        inner.left() >= outer.left() - slack
            && inner.right() <= outer.right() + slack
            && inner.top() >= outer.top() - slack
            && inner.bottom() <= outer.bottom() + slack
    };

    // Aborted unseen: the core accepts and the review opens.
    cx.simulate_resize(size(px(1480.), px(980.)));
    git(&["merge", "-q", "--no-commit", "--no-ff", "side"]);
    read_pause(&app, cx).await;
    open_selected_stash(&app, cx).await;
    git(&["merge", "--abort"]);
    let stashes = browser(cx).expect("Stashes is open");
    press_review_restore(&stashes, cx);
    drop(stashes);
    recovery_lands(&app, cx);
    assert!(
        cx.debug_bounds("operation-consequences").is_some()
            && cx.debug_bounds("stash-browser").is_none(),
        "the Restore stash review opens in place of Stashes"
    );
    assert_eq!(app.read_with(cx, |app, _| app.operation_error_text()), None);
    quiet_reads_land(&app, cx);
    assert!(
        app.read_with(cx, |app, _| app.integration_state.is_none()),
        "the window reads the merge ended"
    );
    cx.update(|window, cx| window.close_all_dialogs(cx));
    crate::views::tests::draw(cx);

    // Paused: refused in place, and the pause's end said there.
    let mut last_alert = None;
    for (width, height) in [(461., 490.), (1480., 980.)] {
        for interface in [13, 18] {
            let at = format!("{interface} pt in {width} × {height}");
            cx.update(|window, cx| appearance::apply_text_sizes(interface, 12, window, cx));
            cx.simulate_resize(size(px(width), px(height)));
            // Unread: the core's refusal is the first the window hears
            // of the pause.
            git(&["merge", "-q", "--no-commit", "--no-ff", "side"]);
            open_selected_stash(&app, cx).await;
            let stashes = browser(cx).expect("Stashes is open");
            press_review_restore(&stashes, cx);
            recovery_lands(&app, cx);
            assert!(
                cx.update(|window, cx| window.has_active_dialog(cx))
                    && cx.debug_bounds("operation-consequences").is_none(),
                "{at}: Stashes stays open"
            );
            assert_eq!(
                stashes.read_with(cx, |stashes, _| (
                    stashes.selected,
                    stashes.snapshot.is_some(),
                    stashes.restore_line.clone()
                )),
                (Some(0), true, Some(PAUSED_REFUSAL.to_owned())),
                "{at}: the stash stays selected and refused"
            );
            let [line, restore, detail, browser_bounds] = [
                "stash-restore-refusal",
                "restore-saved-stash",
                "stash-detail-column",
                "stash-browser",
            ]
            .map(|name| {
                cx.debug_bounds(name)
                    .unwrap_or_else(|| panic!("{at}: no {name}"))
            });
            assert!(
                inside(line, detail) && inside(line, browser_bounds),
                "{at}: the refusal {line:?} lies whole in the detail {detail:?}"
            );
            assert!(
                line.top() >= restore.bottom() && line.top() - restore.bottom() < px(24.),
                "{at}: the refusal {line:?} lies beneath Review restore… {restore:?}"
            );
            // Review restore… keeps focus, whole with its ring.
            assert_eq!(
                cx.update(|window, cx| stashes.read(cx).detail.focused(window)),
                Some("restore-saved-stash".into()),
                "{at}: Review restore… keeps focus"
            );
            let ring = ring_around(cx, restore)
                .unwrap_or_else(|| panic!("{at}: Review restore… {restore:?} draws no ring"));
            assert!(ring.whole, "{at}: Review restore…'s ring {ring:?} is whole");
            let one = cx.update(|window, _| {
                crate::image_compare::text_line(appearance::ui_text(10.), window)
            });
            let lines = (f32::from(line.size.height) / f32::from(one)).round() as usize;
            if width < 800. && interface == 18 {
                assert_eq!(lines, 1, "{at}: the refusal {line:?} keeps one line");
            }
            let (alert, said) = crate::copy_feedback::tests::alerted(cx)
                .unwrap_or_else(|| panic!("{at}: the window's alert says the refusal"));
            assert!(
                said == PAUSED_REFUSAL && last_alert.as_ref() != Some(&alert),
                "{at}: the window's alert says the refusal at once, not {said:?}"
            );
            assert_eq!(
                crate::native_accessibility::written::announced_from("stash-restore-"),
                Vec::new(),
                "{at}: the note is no live region of its own"
            );
            assert_eq!(
                app.read_with(cx, |app, _| app.operation_error_text()),
                None,
                "{at}: and nowhere else"
            );
            // Its node is static text that reports the part of it the
            // detail draws: all of it, revealed, and only what the
            // detail's foot leaves of it once the detail scrolls it half
            // past there, at 18 pt in the 461 × 490 window. It reported
            // its whole layout wherever the detail scrolled it.
            let scale = f64::from(cx.update(|window, _| window.scale_factor()));
            let physical = |edge: Pixels| f64::from(f32::from(edge)) * scale;
            let node = || {
                let written = crate::native_accessibility::written::get("stash-restore-refusal")
                    .unwrap_or_else(|| panic!("{at}: the refusal writes its node as static text"));
                assert_eq!(written.node.role(), Role::Status, "{at}");
                assert_eq!(written.node.label(), Some(PAUSED_REFUSAL), "{at}");
                written.node.bounds().expect("bounds")
            };
            let whole = node();
            assert!(
                (whole.y0 - physical(line.top())).abs() < 0.5
                    && (whole.y1 - physical(line.bottom())).abs() < 0.5,
                "{at}: the whole refusal {line:?} reports {whole:?}"
            );
            if width < 800. && interface == 18 {
                let scroll = stashes.read_with(cx, |stashes, _| stashes.detail.scroll().clone());
                let kept = scroll.offset();
                let foot = cx
                    .debug_bounds("stash-detail")
                    .expect("the detail")
                    .bottom();
                let middle = line.top() + line.size.height / 2.;
                scroll.set_offset(point(kept.x, kept.y + (foot - middle)));
                crate::views::tests::draw(cx);
                let cut = cx
                    .debug_bounds("stash-restore-refusal")
                    .expect("the refusal");
                let foot = cx
                    .debug_bounds("stash-detail")
                    .expect("the detail")
                    .bottom();
                assert!(
                    cut.top() < foot && cut.bottom() > foot,
                    "{at}: the detail's foot {foot:?} cuts the refusal {cut:?}"
                );
                let drawn = node();
                assert!(
                    (drawn.y0 - physical(cut.top())).abs() < 0.5
                        && (drawn.y1 - physical(foot)).abs() < 0.5,
                    "{at}: the refusal {cut:?}, cut at {foot:?}, reports {drawn:?}"
                );
                scroll.set_offset(kept);
                crate::views::tests::draw(cx);
            }
            quiet_reads_land(&app, cx);
            assert!(
                app.read_with(cx, |app, _| app.integration_state.is_some()),
                "{at}: the refusal has the window read the pause"
            );
            // Pressed again where it is, the window's alert says it once
            // more, a fresh node in the same words.
            space(cx);
            recovery_lands(&app, cx);
            let again = crate::copy_feedback::tests::alerted(cx);
            assert!(
                again
                    .as_ref()
                    .is_some_and(|(id, said)| *id != alert && said == PAUSED_REFUSAL),
                "{at}: each refusal is said again, not {again:?} after {alert:?}"
            );
            last_alert = again.map(|(id, _)| id);
            // The merge ends; the next read says so in the note.
            git(&["merge", "--abort"]);
            cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
            crate::views::tests::settle(&app, cx).await;
            quiet_reads_land(&app, cx);
            crate::views::tests::draw(cx);
            assert!(
                cx.debug_bounds("stash-restore-refusal").is_none(),
                "{at}: the refusal goes"
            );
            let ended = cx
                .debug_bounds("stash-restore-ended")
                .unwrap_or_else(|| panic!("{at}: the note says the merge ended"));
            let detail = cx.debug_bounds("stash-detail-column").unwrap();
            assert!(inside(ended, detail), "{at}: {ended:?} in {detail:?}");
            let restore = cx.debug_bounds("restore-saved-stash").unwrap();
            assert!(
                ring_around(cx, restore).is_some_and(|ring| ring.whole),
                "{at}: Review restore… {restore:?} keeps its ring whole"
            );
            assert_eq!(
                crate::copy_feedback::tests::announced(cx)
                    .map(|(_, said)| said)
                    .as_deref(),
                Some(PAUSE_ENDED),
                "{at}: the window's announcement says so, heard once speech pauses"
            );
            assert_eq!(
                crate::native_accessibility::written::announced_from("stash-restore-"),
                Vec::new(),
                "{at}: the note is no live region of its own"
            );
            drop(stashes);
            cx.update(|window, cx| window.close_all_dialogs(cx));
            crate::views::tests::draw(cx);
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    drop(fixture);
}

/// Stacked at 18 pt in a 461 × 490 window, where the detail is about
/// 60 px tall, the note that a merge has ended scrolls the detail only
/// while nothing else in it holds focus. Review restore… refused while
/// the merge pauses, focus moves to the saved files, as a click on one
/// moves it, and the merge is aborted in a terminal: once a read finds
/// it ended, the note says so, and the detail stays where it is, with
/// the saved files focused and whole in its view; the note below its
/// fold, out of AccessKit's reach, is said once by the window's
/// announcement, through AccessKit's filter and, on Linux, the AT-SPI
/// adapter, and scrolled to, it is a status in reach that no one hears
/// again. A polite note of its own there was left out by the filter
/// and heard by no one. Refused again with
/// focus on the saved-work list instead, outside the detail, and the
/// detail scrolled to its top: the end reveals Review restore… and the
/// note whole beneath it. The detail jumped to Review restore… and the note
/// on any read that found the merge ended, scrolling the focused saved
/// files out of view.
#[gpui::test]
async fn the_end_of_a_pause_leaves_focus_in_view_in_stashes(cx: &mut gpui::TestAppContext) {
    let (fixture, app, cx) =
        crate::views::tests::history_window_from(cx, crate::views::tests::history_script(3, 3))
            .await;
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let git = two_stashes(&repository);
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(461.), px(490.)));
    let slack = px(0.5);
    let inside = |inner: Bounds<Pixels>, outer: Bounds<Pixels>| {
        inner.left() >= outer.left() - slack
            && inner.right() <= outer.right() + slack
            && inner.top() >= outer.top() - slack
            && inner.bottom() <= outer.bottom() + slack
    };
    let ended = |stashes: &Entity<StashBrowser>, cx: &mut gpui::VisualTestContext| {
        stashes.read_with(cx, |stashes, _| {
            stashes.restore_line.is_none() && stashes.pause_ended.is_some()
        }) && cx.debug_bounds("stash-restore-ended").is_some()
    };

    // Refused while the merge pauses, unread, which the refusal has the
    // window read.
    git(&["merge", "-q", "--no-commit", "--no-ff", "side"]);
    open_selected_stash(&app, cx).await;
    let stashes = app
        .read_with(cx, |app, _| app.recovery.browser.clone())
        .and_then(|browser| browser.upgrade())
        .expect("Stashes is open");
    press_review_restore(&stashes, cx);
    recovery_lands(&app, cx);
    quiet_reads_land(&app, cx);
    assert_eq!(
        stashes.read_with(cx, |stashes, _| stashes.restore_line.clone()),
        Some(PAUSED_REFUSAL.to_owned())
    );
    assert!(app.read_with(cx, |app, _| app.integration_state.is_some()));
    // Focus moves to the saved files, as a click on one moves it, and
    // they scroll into the detail's view.
    let files = stashes.read_with(cx, |stashes, _| stashes.file_focus.clone());
    cx.update(|window, cx| window.focus(&files, cx));
    crate::views::tests::draw(cx);
    let scroll = stashes.read_with(cx, |stashes, _| stashes.detail.scroll().clone());
    let kept = scroll.offset();
    let in_view = |cx: &mut gpui::VisualTestContext| {
        let [files, view] =
            ["stash-files", "stash-detail"].map(|name| cx.debug_bounds(name).expect(name));
        // Whole in view, no taller than the detail shows.
        (inside(files, view), files, view)
    };
    let (shown, files_at, view) = in_view(cx);
    assert!(
        shown,
        "the saved files {files_at:?} are whole in view {view:?} at {kept:?}"
    );
    let mut heard = Heard::start(cx);
    // The merge ends in a terminal; the next read says so in the note.
    git(&["merge", "--abort"]);
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    crate::views::tests::settle(&app, cx).await;
    quiet_reads_land(&app, cx);
    crate::views::tests::draw(cx);
    assert!(ended(&stashes, cx), "the note says the merge ended");
    assert_eq!(
        scroll.offset(),
        kept,
        "the detail stays where the keyboard left it"
    );
    assert!(
        cx.update(|window, _| files.is_focused(window)) && in_view(cx).0,
        "the saved files keep focus, whole in view"
    );
    // Below the fold, the note is out of reach; the window's
    // announcement says it, once, as the read lands.
    let found = reached(cx);
    assert!(
        !found
            .iter()
            .any(|node| node.clip.is_some() && node.name.as_deref() == Some(PAUSE_ENDED)),
        "the note below the fold is out of reach: {found:?}"
    );
    assert_eq!(
        said_from_the_window(&found, PAUSE_ENDED, gpui::accesskit::Live::Polite),
        1,
        "the window's announcement says the merge ended, in reach: {found:?}"
    );
    assert_eq!(
        crate::native_accessibility::written::announced_from("stash-restore-"),
        Vec::new(),
        "the note is no live region of its own"
    );
    if let Some(heard) = heard.next(cx) {
        assert_eq!(
            heard.iter().filter(|said| *said == PAUSE_ENDED).count(),
            1,
            "AT-SPI announces the end once as the read lands: {heard:?}"
        );
    }
    // Scrolled to the note, it is in reach, read where it lies, and
    // nothing says it again.
    scroll.set_offset(point(kept.x, -scroll.max_offset().y));
    let found = reached(cx);
    assert!(
        found.iter().any(|node| node.role == Role::Status
            && node.clip.is_some()
            && node.live == gpui::accesskit::Live::Off
            && node.name.as_deref() == Some(PAUSE_ENDED)),
        "the note scrolled into view is a status in reach: {found:?}"
    );
    if let Some(heard) = heard.next(cx) {
        assert!(
            !heard.iter().any(|said| said == PAUSE_ENDED),
            "AT-SPI says the end once, not again on scroll: {heard:?}"
        );
    }

    // Refused again, the keyboard on the saved-work list, outside the
    // detail, and the detail at its top.
    git(&["merge", "-q", "--no-commit", "--no-ff", "side"]);
    read_pause(&app, cx).await;
    press_review_restore(&stashes, cx);
    recovery_lands(&app, cx);
    assert_eq!(
        stashes.read_with(cx, |stashes, _| stashes.restore_line.clone()),
        Some(PAUSED_REFUSAL.to_owned())
    );
    let list = stashes.read_with(cx, |stashes, _| stashes.stash_focus.clone());
    cx.update(|window, cx| window.focus(&list, cx));
    scroll.set_offset(Point::default());
    crate::views::tests::draw(cx);
    let restore = cx
        .debug_bounds("restore-saved-stash")
        .expect("Review restore…");
    let view = cx.debug_bounds("stash-detail").expect("the detail");
    assert!(
        !inside(restore, view),
        "Review restore… {restore:?} lies below the detail's view {view:?}"
    );
    git(&["merge", "--abort"]);
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    crate::views::tests::settle(&app, cx).await;
    quiet_reads_land(&app, cx);
    crate::views::tests::draw(cx);
    assert!(ended(&stashes, cx), "the note says the merge ended");
    let [note, restore, view] = ["stash-restore-ended", "restore-saved-stash", "stash-detail"]
        .map(|name| cx.debug_bounds(name).expect(name));
    assert!(
        inside(restore, view) && inside(note, view),
        "Review restore… {restore:?} and the note {note:?} are revealed in {view:?}"
    );
    assert!(
        cx.update(|window, _| list.is_focused(window)),
        "the saved-work list keeps focus"
    );
    drop(stashes);
    cx.update(|window, cx| window.close_all_dialogs(cx));
    crate::views::tests::draw(cx);
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    drop(fixture);
}

/// Stacked at 18 pt in a 461 × 490 window, where the detail is about
/// 60 px tall, the answer to a press of Review restore… leaves the
/// control the keyboard reached while Git prepared it in view. With a
/// merge paused and the window's operations held, so Git has not
/// answered, a click on Review restore…, focus on the saved-work list,
/// then Tab onto the saved files, which the detail reveals whole: once
/// the refusal lands, the detail stays where it is, the saved files
/// focused and whole in its view, and the note below its fold, out of
/// AccessKit's reach, is said once by the window's alert, through
/// AccessKit's filter and, on Linux, the AT-SPI adapter; scrolled to
/// the note, the detail brings it into reach, a status no one hears
/// again. Pressed with Space instead, then Shift+Tab back onto the
/// saved files: the same. The press's answer scrolled the detail to
/// Review restore… and the note wherever focus lay, taking the saved
/// files out of view; then, left where it was, the note was an alert
/// that AccessKit's filter left out below the fold, heard by no one.
#[gpui::test]
async fn a_late_restore_answer_leaves_the_control_tabbed_to_in_view(cx: &mut gpui::TestAppContext) {
    let (fixture, app, cx) =
        crate::views::tests::history_window_from(cx, crate::views::tests::history_script(3, 3))
            .await;
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let git = two_stashes(&repository);
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(461.), px(490.)));
    let slack = px(0.5);
    let inside = |inner: Bounds<Pixels>, outer: Bounds<Pixels>| {
        inner.left() >= outer.left() - slack
            && inner.right() <= outer.right() + slack
            && inner.top() >= outer.top() - slack
            && inner.bottom() <= outer.bottom() + slack
    };
    git(&["merge", "-q", "--no-commit", "--no-ff", "side"]);
    open_selected_stash(&app, cx).await;
    let stashes = app
        .read_with(cx, |app, _| app.recovery.browser.clone())
        .and_then(|browser| browser.upgrade())
        .expect("Stashes is open");
    let files = stashes.read_with(cx, |stashes, _| stashes.file_focus.clone());
    let list = stashes.read_with(cx, |stashes, _| stashes.stash_focus.clone());
    let on_files =
        |cx: &mut gpui::VisualTestContext| cx.update(|window, _| files.is_focused(window));
    let scroll = stashes.read_with(cx, |stashes, _| stashes.detail.scroll().clone());
    let files_in_view = |cx: &mut gpui::VisualTestContext| {
        let [files, view] =
            ["stash-files", "stash-detail"].map(|name| cx.debug_bounds(name).expect(name));
        (inside(files, view), files, view)
    };
    // Moves focus onto the saved files with `key`, which the detail
    // reveals whole.
    let move_to_files = |key: &str, cx: &mut gpui::VisualTestContext| {
        for _ in 0..12 {
            cx.simulate_keystrokes(key);
            crate::views::tests::draw(cx);
            if on_files(cx) {
                break;
            }
        }
        assert!(on_files(cx), "{key} reaches the saved files");
        let (shown, files_at, view) = files_in_view(cx);
        assert!(
            shown,
            "the saved files {files_at:?} are revealed whole in {view:?}"
        );
    };

    for press in ["click", "space"] {
        let held = if press == "click" {
            // Focus on the saved-work list, outside the detail, and
            // Review restore… scrolled into the detail's view.
            assert!(
                cx.update(|window, _| list.is_focused(window)),
                "the saved-work list holds focus"
            );
            let [restore, view] = ["restore-saved-stash", "stash-detail"]
                .map(|name| cx.debug_bounds(name).expect(name));
            let room = cx.read(appearance::button_ring_room);
            let offset = scroll.offset();
            scroll.set_offset(point(
                offset.x,
                (offset.y + view.bottom() - room - restore.bottom())
                    .clamp(-scroll.max_offset().y, px(0.)),
            ));
            crate::views::tests::draw(cx);
            let restore = cx
                .debug_bounds("restore-saved-stash")
                .expect("Review restore…");
            let held = app.update(cx, |app, _| app.operations.hold());
            cx.simulate_click(restore.center(), Modifiers::none());
            held
        } else {
            tab_to(&stashes, "restore-saved-stash", cx);
            let held = app.update(cx, |app, _| app.operations.hold());
            space(cx);
            held
        };
        crate::views::tests::draw(cx);
        assert!(
            stashes.read_with(cx, |stashes, cx| stashes.preparing(cx)),
            "{press}: Git prepares the restoration"
        );
        // The keyboard moves on to the saved files while Git prepares.
        move_to_files(if press == "click" { "tab" } else { "shift-tab" }, cx);
        let kept = scroll.offset();
        let mut heard = Heard::start(cx);

        drop(held);
        recovery_lands(&app, cx);
        quiet_reads_land(&app, cx);
        crate::views::tests::draw(cx);
        assert_eq!(
            stashes.read_with(cx, |stashes, _| stashes.restore_line.clone()),
            Some(PAUSED_REFUSAL.to_owned()),
            "{press}: the press is refused"
        );
        let (shown, files_at, view) = files_in_view(cx);
        assert!(
            on_files(cx) && shown && scroll.offset() == kept,
            "{press}: the saved files {files_at:?} keep focus, whole in {view:?}, \
             the detail kept at {kept:?}, not {:?}",
            scroll.offset()
        );
        // Below the fold, the note is out of reach; the window's alert
        // says it, once, as it lands.
        let found = reached(cx);
        assert!(
            !found
                .iter()
                .any(|node| node.clip.is_some() && node.name.as_deref() == Some(PAUSED_REFUSAL)),
            "{press}: the note below the fold is out of reach: {found:?}"
        );
        assert_eq!(
            said_from_the_window(&found, PAUSED_REFUSAL, gpui::accesskit::Live::Assertive),
            1,
            "{press}: the window's alert says the refusal, in reach: {found:?}"
        );
        assert_eq!(
            crate::native_accessibility::written::announced_from("stash-restore-"),
            Vec::new(),
            "{press}: the note is no live region of its own"
        );
        if let Some(heard) = heard.next(cx) {
            assert_eq!(
                heard.iter().filter(|said| *said == PAUSED_REFUSAL).count(),
                1,
                "{press}: AT-SPI announces the refusal once as it lands: {heard:?}"
            );
        }
        // Scrolled to the note, it is in reach, read where it lies, and
        // nothing says it again.
        scroll.set_offset(point(kept.x, -scroll.max_offset().y));
        let found = reached(cx);
        assert!(
            found.iter().any(|node| node.role == Role::Status
                && node.clip.is_some()
                && node.live == gpui::accesskit::Live::Off
                && node.name.as_deref() == Some(PAUSED_REFUSAL)),
            "{press}: the note scrolled into view is a status in reach: {found:?}"
        );
        if let Some(heard) = heard.next(cx) {
            assert!(
                !heard.iter().any(|said| said == PAUSED_REFUSAL),
                "{press}: AT-SPI says the refusal once, not again on scroll: {heard:?}"
            );
        }
        scroll.set_offset(kept);
        crate::views::tests::draw(cx);
    }
    git(&["merge", "--abort"]);
    drop(stashes);
    cx.update(|window, cx| window.close_all_dialogs(cx));
    crate::views::tests::draw(cx);
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    drop(fixture);
}

/// The reveal of a press's answer expires with the frame that draws it.
/// At 18 pt in a 1480 × 980 window, Stashes beside the list, the saved
/// files focused, a click on Review restore… while a merge pauses is
/// refused in the footer, always in view. The window narrowed to 461 ×
/// 490 afterwards, the detail stacked beneath the list is not scrolled
/// to the refusal; Tab and Shift+Tab back onto the saved files reveal
/// them whole, and once a read finds the merge ended the note says so
/// with the saved files still focused and whole in view.
///
/// A refactor guard, not a regression test: the code before Stashes
/// took the reveal as it renders passed it too, since a frame beside
/// the list cleared the reveal and every stacked frame's footer spent
/// it, so no frame it could reach left one due. It holds that take
/// (`NoteReveal::due_in`) to its promise for every frame that draws
/// Stashes: a press's reveal kept past the frame beside the list would
/// scroll the first stacked frame to Review restore… and the note,
/// whatever focus had done since, and win over any end of the pause
/// before that frame.
#[gpui::test]
async fn a_press_answer_beside_the_list_expires_with_its_frame(cx: &mut gpui::TestAppContext) {
    let (fixture, app, cx) =
        crate::views::tests::history_window_from(cx, crate::views::tests::history_script(3, 3))
            .await;
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let git = two_stashes(&repository);
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(1480.), px(980.)));
    let slack = px(0.5);
    let inside = |inner: Bounds<Pixels>, outer: Bounds<Pixels>| {
        inner.left() >= outer.left() - slack
            && inner.right() <= outer.right() + slack
            && inner.top() >= outer.top() - slack
            && inner.bottom() <= outer.bottom() + slack
    };
    git(&["merge", "-q", "--no-commit", "--no-ff", "side"]);
    open_selected_stash(&app, cx).await;
    let stashes = app
        .read_with(cx, |app, _| app.recovery.browser.clone())
        .and_then(|browser| browser.upgrade())
        .expect("Stashes is open");
    let files = stashes.read_with(cx, |stashes, _| stashes.file_focus.clone());
    let on_files =
        |cx: &mut gpui::VisualTestContext| cx.update(|window, _| files.is_focused(window));
    // Focus on the saved files, as a click on one moves it.
    cx.update(|window, cx| window.focus(&files, cx));
    crate::views::tests::draw(cx);

    // Beside the list, a click on Review restore… in the footer, which
    // leaves focus on the saved files, is refused there.
    let restore = cx
        .debug_bounds("restore-saved-stash")
        .expect("Review restore…");
    cx.simulate_click(restore.center(), Modifiers::none());
    recovery_lands(&app, cx);
    quiet_reads_land(&app, cx);
    crate::views::tests::draw(cx);
    assert_eq!(
        stashes.read_with(cx, |stashes, _| stashes.restore_line.clone()),
        Some(PAUSED_REFUSAL.to_owned()),
        "the click is refused"
    );
    assert!(
        cx.debug_bounds("stash-restore-refusal").is_some() && on_files(cx),
        "the refusal is in the footer, the saved files focused"
    );

    // Narrowed, the detail stacks beneath the list and is not scrolled
    // to the refusal answered beside it.
    cx.simulate_resize(size(px(461.), px(490.)));
    for _ in 0..3 {
        crate::views::tests::draw(cx);
    }
    let scroll = stashes.read_with(cx, |stashes, _| stashes.detail.scroll().clone());
    let [note, view] =
        ["stash-restore-refusal", "stash-detail"].map(|name| cx.debug_bounds(name).expect(name));
    assert!(
        on_files(cx) && !inside(note, view),
        "stacked, the saved files keep focus and the refusal {note:?} is not revealed \
         in {view:?} at {:?}",
        scroll.offset()
    );
    // The keyboard moves off the saved files and back, which the detail
    // reveals whole.
    for key in ["tab", "shift-tab"] {
        cx.simulate_keystrokes(key);
        crate::views::tests::draw(cx);
    }
    let files_in_view = |cx: &mut gpui::VisualTestContext| {
        let [files, view] =
            ["stash-files", "stash-detail"].map(|name| cx.debug_bounds(name).expect(name));
        (inside(files, view), files, view)
    };
    let (shown, files_at, view) = files_in_view(cx);
    assert!(
        on_files(cx) && shown,
        "the saved files {files_at:?} are focused, whole in {view:?}"
    );
    let kept = scroll.offset();

    // The merge ends in a terminal; the next read says so in the note.
    git(&["merge", "--abort"]);
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    crate::views::tests::settle(&app, cx).await;
    quiet_reads_land(&app, cx);
    crate::views::tests::draw(cx);
    assert!(
        stashes.read_with(cx, |stashes, _| stashes.pause_ended.is_some())
            && cx.debug_bounds("stash-restore-ended").is_some(),
        "the note says the merge ended"
    );
    let (shown, files_at, view) = files_in_view(cx);
    assert!(
        on_files(cx) && shown && scroll.offset() == kept,
        "the saved files {files_at:?} keep focus, whole in {view:?}, the detail kept at \
         {kept:?}, not {:?}",
        scroll.offset()
    );
    drop(stashes);
    cx.update(|window, cx| window.close_all_dialogs(cx));
    crate::views::tests::draw(cx);
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    drop(fixture);
}

/// Stacked at 18 pt in a 461 × 490 window, where the detail is about
/// 60 px tall, a stashed document's open control is one of the detail's
/// controls. Review restore… refused while a merge pauses, Shift+Tab
/// onto After's Open in default app scrolls it into the detail's view
/// with its ring, and once a read finds the merge ended the note says
/// so and the detail stays where it is, the control focused and whole
/// in view. Unknown to the detail, the control was not revealed, and the
/// note's reveal, which scrolls only while nothing else in the detail
/// holds focus, found none there and scrolled it away.
#[cfg(target_os = "linux")]
#[gpui::test]
async fn a_focused_open_control_stays_in_view_as_a_pause_ends(cx: &mut gpui::TestAppContext) {
    let (fixture, app, cx) =
        crate::views::tests::history_window_from(cx, crate::views::tests::history_script(3, 3))
            .await;
    // The app's palette, whose accent draws the keyboard ring.
    crate::focus_ring::sweep::prepare(&app, cx);
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let git = two_stashes(&repository);
    // The newest stash saves a document's second version.
    let pdf =
        |text: &str| format!("%PDF-1.4\n% {text}\n1 0 obj\n<<>>\nendobj\ntrailer\n<<>>\n%%EOF\n");
    let document = repository.join("document.pdf");
    std::fs::write(&document, pdf("first")).unwrap();
    git(&["add", "document.pdf"]);
    git(&["commit", "-q", "-m", "Add a document"]);
    std::fs::write(&document, pdf("second")).unwrap();
    git(&["stash", "push", "-q", "-m", "Document"]);
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(461.), px(490.)));
    let slack = px(0.5);
    let inside = |inner: Bounds<Pixels>, outer: Bounds<Pixels>| {
        inner.left() >= outer.left() - slack
            && inner.right() <= outer.right() + slack
            && inner.top() >= outer.top() - slack
            && inner.bottom() <= outer.bottom() + slack
    };

    // Refused while the merge pauses, unread, which the refusal has the
    // window read, with the document chosen.
    git(&["merge", "-q", "--no-commit", "--no-ff", "side"]);
    open_selected_stash(&app, cx).await;
    let stashes = app
        .read_with(cx, |app, _| app.recovery.browser.clone())
        .and_then(|browser| browser.upgrade())
        .expect("Stashes is open");
    cx.update(|window, cx| stashes.update(cx, |stashes, cx| stashes.select_file(0, window, cx)));
    landed(&app, cx, "system-preview-1");
    press_review_restore(&stashes, cx);
    recovery_lands(&app, cx);
    quiet_reads_land(&app, cx);
    assert_eq!(
        stashes.read_with(cx, |stashes, _| stashes.restore_line.clone()),
        Some(PAUSED_REFUSAL.to_owned())
    );
    assert!(app.read_with(cx, |app, _| app.integration_state.is_some()));

    // Shift+Tab back onto After's open control, which scrolls into the
    // detail's view with its ring.
    let detail = stashes.read_with(cx, |stashes, _| stashes.detail.clone());
    let open = cx.update(|_, cx| detail.focus(("system-preview", 1_usize), cx));
    let mut reached = false;
    for _ in 0..12 {
        cx.simulate_keystrokes("shift-tab");
        crate::views::tests::draw(cx);
        if cx.update(|window, _| open.is_focused(window)) {
            reached = true;
            break;
        }
    }
    assert!(reached, "Shift+Tab reaches After's open control");
    crate::views::tests::draw(cx);
    let room = cx.read(appearance::button_ring_room);
    let in_view = |cx: &mut gpui::VisualTestContext| {
        let [control, view] =
            ["system-preview-1", "stash-detail"].map(|name| cx.debug_bounds(name).expect(name));
        (inside(control.dilate(room), view), control, view)
    };
    let (shown, control, view) = in_view(cx);
    assert!(
        shown,
        "the open control {control:?} and its ring lie in the detail's view {view:?}"
    );
    let ring = ring_around(cx, control)
        .unwrap_or_else(|| panic!("the open control {control:?} draws no ring"));
    assert!(ring.whole, "its ring {ring:?} is whole");
    let kept = detail.scroll().offset();

    // The merge ends in a terminal; the next read says so in the note.
    git(&["merge", "--abort"]);
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    crate::views::tests::settle(&app, cx).await;
    quiet_reads_land(&app, cx);
    crate::views::tests::draw(cx);
    assert!(
        stashes.read_with(cx, |stashes, _| stashes.restore_line.is_none()
            && stashes.pause_ended.is_some())
            && cx.debug_bounds("stash-restore-ended").is_some(),
        "the note says the merge ended"
    );
    assert_eq!(
        detail.scroll().offset(),
        kept,
        "the detail stays where the keyboard left it"
    );
    let (shown, control, view) = in_view(cx);
    assert!(
        cx.update(|window, _| open.is_focused(window)) && shown,
        "the open control {control:?} keeps focus in the detail's view {view:?}"
    );
    drop(stashes);
    cx.update(|window, cx| window.close_all_dialogs(cx));
    crate::views::tests::draw(cx);
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    drop(fixture);
}
