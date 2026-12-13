use super::*;
use ::core::prelude::v1::test;

/// A stash whose read fails is said from the window's alert in the frame
/// that draws its line, but a failure for a stash the person moved off
/// before any frame drew it is taken back unheard, as Review restore…'s
/// refusal is: the older stash's commit gone, choosing it and then the
/// newest stash before a frame says nothing, and choosing it and waiting
/// says its failure. The failure was said whatever had been chosen since.
#[gpui_kit::test]
async fn a_failed_read_left_before_it_shows_is_never_said(cx: &mut gpui_kit::TestAppContext) {
    let (_fixture, repo, _host, _root, stashes, cx) = setup_two_stashes(cx).await;
    let repository = repo.path().to_path_buf();
    cx.simulate_resize(size(px(1480.), px(980.)));

    assert_eq!(alerted(cx), None, "nothing is said as Stashes opens");
    // The older stash's saved tree goes, which no other stash holds, so
    // reading it fails while the newest still reads.
    let commit = stashes.read_with(cx, |stashes, _| {
        stashes.page.as_ref().expect("the list").entries[1]
            .oid
            .clone()
    });
    let tree = std::process::Command::new("git")
        .arg("-C")
        .arg(&repository)
        .args(["rev-parse", &format!("{commit}^{{tree}}")])
        .env(
            gitturtle_core::test_fixture::FSYNC_NONE_ENV.0,
            gitturtle_core::test_fixture::FSYNC_NONE_ENV.1,
        )
        .output()
        .unwrap();
    let oid = String::from_utf8(tree.stdout).unwrap().trim().to_owned();
    std::fs::remove_file(
        repository
            .join(".git/objects")
            .join(&oid[..2])
            .join(&oid[2..]),
    )
    .unwrap();
    let choose = |index: usize, cx: &mut gpui_kit::VisualTestContext| {
        cx.update(|window, cx| {
            stashes.update(cx, |stashes, cx| stashes.select_stash(index, window, cx))
        });
    };
    // Failed, then left before a frame draws it, as a click handled
    // before the display's next frame is: the test window draws as soon
    // as the failure's update ends, so the choice is made from an
    // observer, which runs first.
    choose(1, cx);
    let chooses = cx.update(|window, cx| {
        window.observe(&stashes, cx, |stashes, window, cx| {
            let failed = stashes.read(cx);
            if failed.error.is_some() && failed.selected == Some(1) {
                stashes.update(cx, |stashes, cx| stashes.select_stash(0, window, cx));
            }
        })
    });
    stashes.read_with(cx, |stashes, _| stashes.metadata.drain());
    draw(cx);
    drop(chooses);
    StashBrowser::lands(&stashes, cx);
    assert_eq!(
        stashes.read_with(cx, |stashes, _| (stashes.selected, stashes.error.clone())),
        (Some(0), None),
        "the newest stash is chosen and reads"
    );
    assert_eq!(
        alerted(cx),
        None,
        "a failure for the stash moved off is never said"
    );
    // Failed and shown: said with its line.
    choose(1, cx);
    StashBrowser::lands(&stashes, cx);
    let error = stashes
        .read_with(cx, |stashes, _| stashes.error.clone())
        .expect("the read fails again");
    let (_, said) = alerted(cx).expect("the failure shown is said");
    assert_eq!(said, error);
}

/// When Git itself fails to prepare Review restore…'s restoration, as a
/// status read of a damaged index does, Stashes stays open and its note
/// gives the first line of Git's report, in 1480 × 980 and 461 × 490
/// windows at 13 and 18 pt, whether the report runs past that line, as
/// a corrupt index's does, or is that one line, as a truncated index's
/// is: one or two lines, one where the stacked detail is about 60 px
/// tall (18 pt in 461 × 490), whole in what the window shows of the
/// detail, its scrolling view stacked and its column beside the list,
/// and not in the window's error. Review restore…, which the press left
/// focused, keeps focus, whole in that view with its ring. Details…
/// beside the note, whole there with its ring as Tab reaches it, opens
/// the whole report with Copy details above Stashes, and Escape closes
/// it back to Stashes with focus on Details… again, whole with its ring.
/// A report that opens with an empty line gives its first line that
/// says anything, and one that says nothing gives that Git could not
/// prepare the restoration, with no Details…. The stash shown, chosen
/// again after a terminal saved another stash, is not read again, and
/// Review restore…'s own plan finds the list changed. The note took
/// Git's whole report, its stderr line after line, unclamped beside the
/// list and with no Details… to read or copy it; a report of one line
/// had no Details…, so stacked at 18 pt its rest lay only in a tooltip
/// the keyboard never opens; a report that opened with an empty line, or
/// said nothing, showed an empty note; and a first line longer than an
/// accessible text carries reached the window's alert and the note's
/// name whole.
#[gpui_kit::test]
async fn a_failed_restore_preparation_says_its_first_line_with_details(
    cx: &mut gpui_kit::TestAppContext,
) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    two_stashes(repo.path());
    let (host, _root, cx) = window(cx, &repo);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let repository = repo.path().to_path_buf();
    // The palette whose accent draws the keyboard ring.
    cx.update(|window, cx| ThemeChoice::Midnight.apply(Some(window), cx));
    let index = repository.join(".git").join("index");
    let kept = std::fs::read(&index).expect("the index");
    let slack = px(0.5);
    let inside = |inner: Bounds<Pixels>, outer: Bounds<Pixels>| {
        inner.left() >= outer.left() - slack
            && inner.right() <= outer.right() + slack
            && inner.top() >= outer.top() - slack
            && inner.bottom() <= outer.bottom() + slack
    };
    let note_label = || {
        written::get("stash-restore-refusal").and_then(|note| note.node.label().map(str::to_owned))
    };
    // Git cannot read the status of a corrupt index, and says so on two
    // lines, or of a truncated one, and says so on one.
    let damaged: [(&str, &[u8], bool); 2] = [
        ("a corrupt index", &[b'x'; 128], true),
        ("a truncated index", b"DIRC", false),
    ];
    for (width, height) in [(1480., 980.), (461., 490.)] {
        for interface in [13, 18] {
            for (damage, bytes, more) in damaged {
                let at = format!("{damage} at {interface} pt in {width} × {height}");
                cx.update(|window, cx| appearance::apply_text_sizes(interface, 12, window, cx));
                cx.simulate_resize(size(px(width), px(height)));
                let stashes = open_selected_stash(&host, &repo, cx).await;
                std::fs::write(&index, bytes).unwrap();
                press_review_restore(&stashes, cx);
                recovery_lands(&host, cx);
                std::fs::write(&index, &kept).unwrap();
                let report = stashes
                    .read_with(cx, |stashes, _| stashes.restore_line.clone())
                    .unwrap_or_else(|| panic!("{at}: Review restore… is refused"));
                assert_eq!(
                    report.trim_end().lines().count() > 1,
                    more,
                    "{at}: Git's report: {report}"
                );
                assert_eq!(
                    note_label().as_deref(),
                    report.lines().next(),
                    "{at}: the note gives the report's first line"
                );
                assert_eq!(
                    alerted(cx).map(|(_, said)| said).as_deref(),
                    report.lines().next(),
                    "{at}: the window's alert says that line, not the whole report"
                );
                assert!(
                    host.state.borrow().reported_errors.is_empty(),
                    "{at}: Stashes says it, not the window"
                );
                // What the window shows of the detail: stacked, the
                // detail's scrolling view, which the footer scrolls in;
                // beside the list, its column, whose footer lies below
                // the view.
                let stacked = width < 800.;
                let shown = if stacked {
                    "stash-detail"
                } else {
                    "stash-detail-column"
                };
                let [note, restore, view] = ["stash-restore-refusal", "restore-saved-stash", shown]
                    .map(|name| {
                        cx.debug_bounds(name)
                            .unwrap_or_else(|| panic!("{at}: no {name}"))
                    });
                let one = cx
                    .update(|window, _| image_compare::text_line(appearance::ui_text(10.), window));
                let lines = (f32::from(note.size.height) / f32::from(one)).round() as usize;
                // One line where the stacked detail is about 60 px tall,
                // and two at most elsewhere.
                let keeps = if stacked && interface == 18 { 1 } else { 2 };
                assert!(
                    (1..=keeps).contains(&lines) && inside(note, view),
                    "{at}: the note {note:?} keeps {lines} lines, at most {keeps}, whole in {view:?}"
                );
                // Review restore…, which the press left focused, keeps
                // focus, whole in view with its ring, as the failure
                // lands: its row is taller than the paused refusal's,
                // with Details… beside the note.
                assert_eq!(
                    cx.update(|window, cx| stashes.read(cx).detail.focused(window)),
                    Some("restore-saved-stash".into()),
                    "{at}: Review restore… keeps focus"
                );
                let ring = ring_around(cx, restore)
                    .unwrap_or_else(|| panic!("{at}: Review restore… {restore:?} draws no ring"));
                assert!(
                    ring.whole && inside(restore, view),
                    "{at}: Review restore… {restore:?} and its ring {ring:?} are whole in {view:?}"
                );
                // Details… opens the whole report above Stashes, and
                // Escape closes it back to Stashes, focus on Details…
                // again, whole in view with its ring.
                let details_whole = |cx: &mut gpui_kit::VisualTestContext, when: &str| {
                    assert_eq!(
                        cx.update(|window, cx| stashes.read(cx).detail.focused(window)),
                        Some("stash-restore-details".into()),
                        "{at}: Details… holds focus {when}"
                    );
                    let [details, view] = ["stash-restore-details", shown].map(|name| {
                        cx.debug_bounds(name)
                            .unwrap_or_else(|| panic!("{at}: no {name} {when}"))
                    });
                    let ring = ring_around(cx, details)
                        .unwrap_or_else(|| panic!("{at}: Details… draws no ring {when}"));
                    assert!(
                        ring.whole && inside(details, view),
                        "{at}: Details… {details:?} and its ring {ring:?} are whole in {view:?} {when}"
                    );
                };
                tab_to(&stashes, "stash-restore-details", cx);
                details_whole(cx, "as Tab reaches it");
                space(cx);
                draw(cx);
                assert!(
                    cx.debug_bounds("copy-operation-details").is_some(),
                    "{at}: Details… opens the report, with Copy details"
                );
                cx.simulate_keystrokes("escape");
                cx.executor()
                    .advance_clock(std::time::Duration::from_millis(300));
                draw(cx);
                assert!(
                    cx.debug_bounds("copy-operation-details").is_none()
                        && cx.update(|window, cx| window.has_active_dialog(cx))
                        && cx.debug_bounds("stash-browser").is_some(),
                    "{at}: Escape closes the report back to Stashes"
                );
                details_whole(cx, "once the report closes");
                drop(stashes);
                cx.update(|window, cx| window.close_all_dialogs(cx));
                draw(cx);
            }
        }
    }
    let stashes = open_selected_stash(&host, &repo, cx).await;
    // A report that opens with an empty line gives the first line that
    // says anything, with Details… beside it.

    let refuse = |message: &str, cx: &mut gpui_kit::VisualTestContext| {
        cx.update(|window, cx| {
            stashes.update(cx, |stashes, cx| {
                stashes.refuse(message.into(), None, window, cx)
            })
        });
        draw(cx);
        alerted(cx).map(|(_, said)| said)
    };
    let said = refuse(
        "\n  \nUnable to read working-copy status: fatal: index file corrupt\n",
        cx,
    );
    let first = "Unable to read working-copy status: fatal: index file corrupt";
    assert_eq!(note_label().as_deref(), Some(first));
    assert_eq!(said.as_deref(), Some(first), "the window's alert says it");
    assert!(cx.debug_bounds("stash-restore-details").is_some());
    // A report that says nothing still says that Git could not prepare
    // the restoration, with no Details… to open nothing.
    let said = refuse("\n  \n", cx);
    assert_eq!(
        note_label().as_deref(),
        Some(RESTORE_UNEXPLAINED),
        "a blank report gives the fallback line"
    );
    assert_eq!(
        said.as_deref(),
        Some(RESTORE_UNEXPLAINED),
        "the window's alert says it"
    );
    assert!(cx.debug_bounds("stash-restore-details").is_none());
    // A first line past what an accessible text carries, as one line of
    // Git's stderr can be, is said and named by at most 16 KiB of it,
    // ending in an ellipsis, alike: whole, the alert and the note carried
    // what core keeps of the stream, up to 4 MiB.
    let long = "Unable to read working-copy status: ".to_owned() + &"x".repeat(64 * 1024);
    let said = refuse(&format!("{long}\nmore\n"), cx).expect("the window's alert says it");
    assert!(
        said.len() <= 16 * 1024
            && said.ends_with('…')
            && long.starts_with(said.trim_end_matches('…')),
        "the window's alert says {} bytes of the {}-byte line",
        said.len(),
        long.len()
    );
    assert!(
        note_label().is_some_and(|named| named == said),
        "the note is named by the line the alert says"
    );
    assert!(cx.debug_bounds("stash-restore-details").is_some());
    drop(stashes);
    cx.update(|window, cx| window.close_all_dialogs(cx));
    draw(cx);
    // Chosen again after a terminal saved another stash, the stash shown
    // is not read again: Review restore…'s own plan finds the list
    // changed, and the note says so.

    let stashes = open_selected_stash(&host, &repo, cx).await;
    std::fs::write(repository.join("notes.txt"), "third\n").unwrap();
    git_identity(
        &repository,
        &["stash", "push", "-q", "-m", "Saved in a terminal"],
    );
    let row = cx
        .debug_bounds("saved-stash-row-0")
        .expect("Layout experiment's row");
    cx.simulate_click(row.center(), Modifiers::none());
    draw(cx);
    assert!(
        stashes.read_with(cx, |stashes, _| stashes.metadata_task.is_none()),
        "chosen again, the stash shown is not read again"
    );
    press_review_restore(&stashes, cx);
    recovery_lands(&host, cx);
    assert_eq!(
        note_label().as_deref(),
        Some(
            "The stash list changed. Refresh and review the selected stash again; no stash was removed."
        ),
        "Review restore…'s plan finds the list changed"
    );
    drop(stashes);
    cx.update(|window, cx| window.close_all_dialogs(cx));
    draw(cx);
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    drop(fixture);
}

/// Stacked at 18 pt in a 461 × 490 window, where the detail is about
/// 60 px tall, a click on Review restore… shows its answer wherever
/// focus lies. Tab leaves focus on the saved files, the detail is
/// scrolled to show Review restore… at its foot with the note below its
/// fold, and a click on Review restore… while a merge pauses, which
/// focuses no Button and so leaves focus on the saved files, is
/// refused: the detail scrolls to Review restore… and the refusal
/// beneath it, whole in its view. The note's reveal scrolled only while
/// Review restore… or nothing in the detail held focus, as only the end
/// of a pause should, so the click's refusal lay below the fold with
/// nothing in view saying anything.
#[gpui_kit::test]
async fn a_clicked_review_restore_shows_its_answer_wherever_focus_lies(
    cx: &mut gpui_kit::TestAppContext,
) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    two_stashes(repo.path());
    let (host, _root, cx) = window(cx, &repo);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(461.), px(490.)));
    let slack = px(0.5);
    let inside = |inner: Bounds<Pixels>, outer: Bounds<Pixels>| {
        inner.left() >= outer.left() - slack
            && inner.right() <= outer.right() + slack
            && inner.top() >= outer.top() - slack
            && inner.bottom() <= outer.bottom() + slack
    };
    git_identity(
        repo.path(),
        &["merge", "-q", "--no-commit", "--no-ff", "side"],
    );
    let stashes = open_selected_stash(&host, &repo, cx).await;
    let files = stashes.read_with(cx, |stashes, _| stashes.file_focus.clone());
    let on_files =
        |cx: &mut gpui_kit::VisualTestContext| cx.update(|window, _| files.is_focused(window));
    for _ in 0..12 {
        cx.simulate_keystrokes("tab");
        draw(cx);
        if on_files(cx) {
            break;
        }
    }
    assert!(on_files(cx), "Tab reaches the saved files");
    // The detail scrolled to show Review restore… at its foot, with the
    // note below its fold.
    let scroll = stashes.read_with(cx, |stashes, _| stashes.detail.scroll().clone());
    let room = cx.read(appearance::button_ring_room);
    let [restore, view] =
        ["restore-saved-stash", "stash-detail"].map(|name| cx.debug_bounds(name).expect(name));
    let offset = scroll.offset();
    scroll.set_offset(point(
        offset.x,
        (offset.y + view.bottom() - room - restore.bottom()).clamp(-scroll.max_offset().y, px(0.)),
    ));
    draw(cx);
    let [restore, note, view] = ["restore-saved-stash", "stash-restore-note", "stash-detail"]
        .map(|name| cx.debug_bounds(name).expect(name));
    assert!(
        inside(restore, view) && note.top() >= view.bottom() - slack,
        "Review restore… {restore:?} lies in the detail's view {view:?}, the note {note:?} below it"
    );
    let kept = scroll.offset();

    // A click on Review restore… leaves focus on the saved files.
    cx.simulate_click(restore.center(), Modifiers::none());
    assert!(on_files(cx), "the click leaves focus on the saved files");
    recovery_lands(&host, cx);
    draw(cx);
    assert_eq!(
        stashes.read_with(cx, |stashes, _| stashes.restore_line.clone()),
        Some(PAUSED_REFUSAL.to_owned()),
        "the click is refused"
    );
    let [note, restore, view] = [
        "stash-restore-refusal",
        "restore-saved-stash",
        "stash-detail",
    ]
    .map(|name| cx.debug_bounds(name).expect(name));
    assert!(
        inside(note, view) && inside(restore, view),
        "Review restore… {restore:?} and the refusal {note:?} are revealed in {view:?}, \
         scrolled from {kept:?} to {:?}",
        scroll.offset()
    );
    assert!(on_files(cx), "the saved files keep focus");
    git_identity(repo.path(), &["merge", "--abort"]);
    drop(stashes);
    cx.update(|window, cx| window.close_all_dialogs(cx));
    draw(cx);
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    drop(fixture);
}

/// While Git prepares Review restore…'s restoration, Review restore…
/// says so in place, at 13 pt in a 1480 × 980 window and at 18 pt in a
/// 461 × 490 one, where it lies in the stacked detail: pressed from the
/// keyboard, its name says it is preparing at once, and once the
/// preparation looks busy it reads "Preparing…", keeping focus, whole
/// with its ring, and its width, so Drop… and the footer stay where they
/// were. Once Git answers, the review opens in Stashes' place. At rest
/// its label is drawn as Drop…'s beside it, as large and as heavy, in
/// the primary label colour. Nothing in Stashes said Git was preparing:
/// the window's progress label that said so lay beneath the dialog's
/// backdrop; and the label took the kit's small size, 11.375 px beside
/// Drop…'s 12 px at 13 pt.
#[gpui_kit::test]
async fn review_restore_says_it_is_preparing_in_place(cx: &mut gpui_kit::TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    two_stashes(repo.path());
    let (host, _root, cx) = window(cx, &repo);
    cx.update(|window, cx| ThemeChoice::Midnight.apply(Some(window), cx));
    // Review restore…'s accessibility node as the window would write it
    // now, built inside a draw as `tags::tests` builds Review tag's.
    let name = |stashes: &Entity<StashBrowser>, cx: &mut gpui_kit::VisualTestContext| {
        let stashes = stashes.clone();
        view_node(cx, move |window, cx| {
            use gpui_kit::Element as _;
            let detail = stashes.read(cx).detail.clone();
            let focus = detail.focus("restore-saved-stash", cx);
            let button = stashes.read(cx).review_restore(&focus, cx);
            let button = button.base(window, cx);
            let element = RenderOnce::render(button, window, cx).into_element();
            let mut node = gpui_kit::accesskit::Node::new(
                element.a11y_role().expect("Review restore…'s role"),
            );
            element.write_a11y_info(&mut node);
            node
        })
        .label()
        .map(str::to_owned)
    };
    let footer = |cx: &mut gpui_kit::VisualTestContext| {
        ["restore-saved-stash", "drop-saved-stash", "stash-actions"]
            .map(|name| cx.debug_bounds(name).unwrap_or_else(|| panic!("no {name}")))
    };
    let label = |cx: &mut gpui_kit::VisualTestContext| match (
        cx.debug_bounds("restore-saved-stash/rest").is_some(),
        cx.debug_bounds("restore-saved-stash/preparing").is_some(),
    ) {
        (true, false) => "Review restore…",
        (false, true) => RESTORE_PREPARING,
        drawn => panic!("Review restore… draws one label, not {drawn:?}"),
    };
    for (width, height, interface) in [(1480., 980., 13), (461., 490., 18)] {
        let at = format!("{interface} pt in {width} × {height}");
        cx.update(|window, cx| appearance::apply_text_sizes(interface, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        let stashes = open_selected_stash(&host, &repo, cx).await;
        tab_to(&stashes, "restore-saved-stash", cx);
        let at_rest = footer(cx);
        assert_eq!(label(cx), "Review restore…", "{at}");
        assert_eq!(
            name(&stashes, cx).as_deref(),
            Some("Review restore…"),
            "{at}"
        );
        // At rest its label is drawn as Drop…'s beside it, the compact
        // helper's: as large and as heavy, in the kit's primary label
        // colour.
        let text = |key: &str| {
            (
                appearance::drawn_size(key),
                appearance::drawn_weight(key),
                appearance::drawn_color(key),
            )
        };
        let (size, weight, color) = text("restore-saved-stash/rest/text");
        let (drop_size, drop_weight, _) = text("drop-saved-stash/text");
        assert!(
            size.is_some() && size == drop_size,
            "{at}: Review restore…'s label, {size:?}, is as large as Drop…'s, {drop_size:?}"
        );
        assert!(
            weight.is_some() && weight == drop_weight,
            "{at}: Review restore…'s label, {weight:?}, is as heavy as Drop…'s, {drop_weight:?}"
        );
        let primary =
            cx.read(|cx| gpui_kit::component::Theme::global(cx).button_primary_foreground);
        assert_eq!(
            color,
            Some(primary),
            "{at}: Review restore…'s label is in the primary label colour"
        );

        let held = host.hold_operations();
        space(cx);
        draw(cx);
        assert!(
            stashes.read_with(cx, |stashes, cx| stashes.preparing(cx)),
            "{at}: Git prepares the restoration"
        );
        // Heard at once; the look waits as the busy look does.
        assert_eq!(
            name(&stashes, cx).as_deref(),
            Some(RESTORE_PREPARING_NAME),
            "{at}: its name says it is preparing at once"
        );
        assert_eq!(label(cx), "Review restore…", "{at}: the look waits");
        cx.executor().advance_clock(BUSY_LOOK_DELAY);
        draw(cx);
        assert_eq!(
            label(cx),
            RESTORE_PREPARING,
            "{at}: it reads Preparing… once the preparation looks busy"
        );
        let preparing = footer(cx);
        for ((before, now), name) in
            at_rest
                .iter()
                .zip(&preparing)
                .zip(["Review restore…", "Drop…", "the footer"])
        {
            assert_eq!(before, now, "{at}: {name} keeps its place and width");
        }
        assert_eq!(
            cx.update(|window, cx| stashes.read(cx).detail.focused(window)),
            Some("restore-saved-stash".into()),
            "{at}: Review restore… keeps focus"
        );
        let ring = ring_around(cx, preparing[0])
            .unwrap_or_else(|| panic!("{at}: Review restore… draws no ring"));
        assert!(ring.whole, "{at}: Review restore…'s ring {ring:?} is whole");

        drop(held);
        recovery_lands(&host, cx);
        assert!(
            cx.debug_bounds("operation-consequences").is_some()
                && cx.debug_bounds("stash-browser").is_none(),
            "{at}: the review opens in place of Stashes"
        );
        drop(stashes);
        cx.update(|window, cx| window.close_all_dialogs(cx));
        draw(cx);
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    drop(fixture);
}

/// Review restore… answers only what Stashes still shows, with the
/// window's operations held so Git has not answered. Pressed on "Layout
/// experiment", then "Index only" chosen: the preparation is cancelled
/// at once, Review restore… can be pressed again, and once Git would
/// have answered no review of "Layout experiment" opens; pressed again,
/// it reviews "Index only". "Layout experiment" chosen again meanwhile,
/// by a click on its row, Up on the first row and Home: nothing is read
/// again and its review opens, where each read it again and cancelled
/// the preparation with nothing said. The list read again meanwhile, as
/// Refresh reads it: cancelled at once, and no review opens. Restore staged
/// state chosen meanwhile: no review of the restoration without it
/// opens, and pressed again the review restores it. Stashes closed with
/// Escape: its browser's release cancels, and nothing opens or is said.
/// An answer that outruns the
/// cancellations, here for a choice changed behind their back, is
/// dropped by the answer check: no review for the other Restore staged
/// state, no refusal under a selection moved on. Stacked at 18 pt in a
/// 461 × 490 window, with a merge paused: no refusal lands under the
/// stash chosen meanwhile, and a refusal that lands with another stash
/// chosen before a frame draws it is never heard and does not scroll
/// that stash's detail to its foot once its inspection lands, while one
/// a frame drew keeps its alert as another stash is chosen. Each
/// answered what had been asked once it landed: the old stash's review
/// opened, the refusal lay under the other stash, the review restored
/// without the staged state, and the review popped up after Stashes had
/// closed; the refusal's reveal, still due, scrolled the next stash's
/// detail to its foot; and the window's alert said the refusal no frame
/// had shown, for 1.5 s beside the stash chosen.
#[gpui_kit::test]
async fn review_restore_answers_only_what_stashes_still_shows(cx: &mut gpui::TestAppContext) {
    let (fixture, repo, host, _root, stashes, cx) = setup_two_stashes(cx).await;
    drop(stashes);
    cx.update(|window, cx| window.close_all_dialogs(cx));
    draw(cx);
    let repository = repo.path().to_path_buf();
    let git_cmd = |arguments: &[&str]| git_identity(&repository, arguments);
    let open_selected = |cx: &mut VisualTestContext| {
        let stashes = open_stash_browser(&host, &repo, cx);
        landed(&stashes, cx, "saved-stash-row-0");
        let row = cx.debug_bounds("saved-stash-row-0").expect("first stash");
        cx.simulate_click(row.center(), Modifiers::none());
        landed(&stashes, cx, "restore-saved-stash");
        stashes
    };
    let preparing = |_cx: &mut VisualTestContext| {
        host.state.borrow().operation_busy == Some(crate::recovery::PREPARING)
    };
    let pressable = || {
        gitturtle_ui::controls::refusals::get("restore-saved-stash")
            .is_some_and(|refusal| !refusal.announced && !refusal.dimmed)
    };
    // The review open, by its explanation.
    let reviewed = |cx: &mut VisualTestContext| {
        cx.debug_bounds("operation-consequences").map(|_| {
            written::get("operation-consequences")
                .and_then(|text| text.node.value().map(str::to_owned))
                .unwrap_or_default()
        })
    };
    let close = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| window.close_all_dialogs(cx));
        draw(cx);
    };
    cx.simulate_resize(size(px(1480.), px(980.)));

    // Another stash chosen while Git prepares.
    let stashes = open_selected(cx);
    let held = host.hold_operations();
    press_review_restore(&stashes, cx);
    assert!(
        preparing(cx),
        "Git prepares Layout experiment's restoration"
    );
    let row = cx
        .debug_bounds("saved-stash-row-1")
        .expect("Index only's row");
    cx.simulate_click(row.center(), Modifiers::none());
    StashBrowser::lands(&stashes, cx);
    assert!(!preparing(cx), "choosing Index only cancels it");
    assert!(pressable(), "Review restore… can be pressed again at once");
    drop(held);
    recovery_lands(&host, cx);
    assert_eq!(reviewed(cx), None, "no review of Layout experiment opens");
    assert_eq!(
        stashes.read_with(cx, |stashes, _| stashes.selected),
        Some(1)
    );
    press_review_restore(&stashes, cx);
    recovery_lands(&host, cx);
    let review = reviewed(cx).expect("Index only's review opens");
    assert!(
        review.starts_with("Restore “On main: Index only”"),
        "{review}"
    );
    drop(stashes);
    close(cx);

    // The stash shown chosen again while Git prepares, by a click on its
    // row, then Up on the first row and Home: nothing is read again, the
    // preparation goes on and its review opens.
    let stashes = open_selected(cx);
    let held = host.hold_operations();
    press_review_restore(&stashes, cx);
    let generation = stashes.read_with(cx, |stashes, _| stashes.generation);
    let row = cx
        .debug_bounds("saved-stash-row-0")
        .expect("Layout experiment's row");
    cx.simulate_click(row.center(), Modifiers::none());
    draw(cx);
    // The click chose the row, which focuses the list: one that missed
    // it, leaving focus on Review restore…, would change nothing too.
    let list = stashes.read_with(cx, |stashes, _| stashes.stash_focus.clone());
    assert!(
        cx.update(|window, _| list.is_focused(window)),
        "the click on Layout experiment's row focuses the list"
    );
    for key in ["up", "home"] {
        cx.simulate_keystrokes(key);
        draw(cx);
    }
    assert!(
        preparing(cx),
        "choosing Layout experiment again cancels nothing"
    );
    assert_eq!(
        stashes.read_with(cx, |stashes, _| (
            stashes.generation,
            stashes.metadata_task.is_none(),
            stashes.selected
        )),
        (generation, true, Some(0)),
        "nothing is read again"
    );
    drop(held);
    recovery_lands(&host, cx);
    let review = reviewed(cx).expect("Layout experiment's review opens");
    assert!(
        review.starts_with("Restore “On main: Layout experiment”"),
        "{review}"
    );
    drop(stashes);
    close(cx);

    // The list read again while Git prepares, as Refresh, Previous and
    // More read it.
    let stashes = open_selected(cx);
    let held = host.hold_operations();
    press_review_restore(&stashes, cx);
    assert!(preparing(cx), "Git prepares the restoration");
    cx.update(|window, cx| stashes.update(cx, |stashes, cx| stashes.load_page(0, window, cx)));
    StashBrowser::lands(&stashes, cx);
    assert!(!preparing(cx), "reading the list again cancels it");
    drop(held);
    recovery_lands(&host, cx);
    assert_eq!(
        reviewed(cx),
        None,
        "no review opens once the list is read again"
    );
    drop(stashes);
    close(cx);

    // The other Restore staged state chosen while Git prepares.
    let stashes = open_selected(cx);
    let held = host.hold_operations();
    press_review_restore(&stashes, cx);
    assert!(preparing(cx), "Git prepares the restoration");
    tab_to(&stashes, "stash-restore-index", cx);
    space(cx);
    draw(cx);
    assert!(stashes.read_with(cx, |stashes, _| stashes.restore_index));
    assert!(!preparing(cx), "choosing Restore staged state cancels it");
    assert!(pressable(), "Review restore… can be pressed again at once");
    drop(held);
    recovery_lands(&host, cx);
    assert_eq!(
        reviewed(cx),
        None,
        "no review without the staged state opens"
    );
    press_review_restore(&stashes, cx);
    recovery_lands(&host, cx);
    let review = reviewed(cx).expect("the review opens");
    assert!(
        review.contains("Restore the original staged state"),
        "{review}"
    );
    drop(stashes);
    close(cx);

    // Stashes closed while Git prepares, its dialog holding the
    // browser's only handle: the browser's release cancels.
    let stashes = open_selected(cx);
    let held = host.hold_operations();
    press_review_restore(&stashes, cx);
    drop(stashes);
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(
        !cx.update(|window, cx| window.has_active_dialog(cx)),
        "Escape closes Stashes"
    );
    assert!(!preparing(cx), "closing Stashes cancels it");
    drop(held);
    recovery_lands(&host, cx);
    assert_eq!(
        reviewed(cx),
        None,
        "no review opens once Stashes has closed"
    );
    assert!(
        host.state.borrow().reported_errors.is_empty(),
        "and nothing is said"
    );

    // An answer that outruns the cancellations, for the other Restore
    // staged state chosen behind their back: the answer check drops it.
    let stashes = open_selected(cx);
    let held = host.hold_operations();
    press_review_restore(&stashes, cx);
    stashes.update(cx, |stashes, _| {
        stashes.restore_index = !stashes.restore_index
    });
    assert!(preparing(cx), "nothing cancels the preparation");
    drop(held);
    recovery_lands(&host, cx);
    assert_eq!(
        reviewed(cx),
        None,
        "no review for the choice no longer shown"
    );
    assert!(
        cx.update(|window, cx| window.has_active_dialog(cx)),
        "Stashes stays open"
    );
    drop(stashes);
    close(cx);

    // Stacked, with a merge paused: another stash chosen while Git
    // prepares, a refusal that outruns the cancellations, and one that
    // lands as another stash is chosen.
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(461.), px(490.)));
    git_cmd(&["merge", "-q", "--no-commit", "--no-ff", "side"]);
    let stashes = open_selected(cx);
    let held = host.hold_operations();
    press_review_restore(&stashes, cx);
    cx.update(|window, cx| stashes.update(cx, |stashes, cx| stashes.select_stash(1, window, cx)));
    StashBrowser::lands(&stashes, cx);
    assert!(!preparing(cx), "choosing Index only cancels it");
    drop(held);
    recovery_lands(&host, cx);
    assert_eq!(
        stashes.read_with(cx, |stashes, _| (
            stashes.selected,
            stashes.restore_line.clone()
        )),
        (Some(1), None),
        "no refusal lands under Index only"
    );
    assert!(cx.debug_bounds("stash-restore-refusal").is_none());
    // The selection moved on behind the cancellations' back: the answer
    // check drops the refusal.
    let held = host.hold_operations();
    press_review_restore(&stashes, cx);
    stashes.update(cx, |stashes, _| {
        stashes.generation = stashes.generation.wrapping_add(1)
    });
    assert!(preparing(cx), "nothing cancels the preparation");
    drop(held);
    recovery_lands(&host, cx);
    assert_eq!(
        stashes.read_with(cx, |stashes, _| stashes.restore_line.clone()),
        None,
        "no refusal for the selection no longer shown"
    );
    // "Layout experiment" chosen as Index only's refusal lands, before a
    // frame draws it, as a click handled before the display's next
    // frame is: the test window draws as soon as the refusal's update
    // ends, so the choice is made from an observer, which runs first.
    let held = host.hold_operations();
    press_review_restore(&stashes, cx);
    let initial_alert = alerted(cx).map(|(id, _)| id);
    let chooses = cx.update(|window, cx| {
        window.observe(&stashes, cx, |stashes, window, cx| {
            let refused = stashes.read(cx);
            if refused.restore_line.is_some() && refused.selected == Some(1) {
                stashes.update(cx, |stashes, cx| stashes.select_stash(0, window, cx));
            }
        })
    });
    drop(held);
    recovery_lands(&host, cx);
    drop(chooses);
    let refused = alerted(cx)
        .filter(|(id, text)| Some(id) != initial_alert.as_ref() && text == PAUSED_REFUSAL);
    assert_eq!(
        stashes.read_with(cx, |stashes, _| (
            stashes.selected,
            stashes.restore_line.clone()
        )),
        (Some(0), None),
        "Layout experiment chosen"
    );
    assert_eq!(
        refused, None,
        "Index only's refusal, which no frame drew, is never said"
    );
    StashBrowser::lands(&stashes, cx);
    assert_eq!(
        stashes.read_with(cx, |stashes, _| stashes.detail.scroll().offset().y),
        px(0.),
        "Layout experiment's detail opens at its top"
    );
    // A refusal a frame has drawn has been said with it: choosing
    // another stash then leaves its alert to end in its own time.
    press_review_restore(&stashes, cx);
    recovery_lands(&host, cx);
    let said = alerted(cx).filter(|(_, text)| text == PAUSED_REFUSAL);
    assert!(said.is_some(), "Layout experiment is refused");
    cx.update(|window, cx| stashes.update(cx, |stashes, cx| stashes.select_stash(1, window, cx)));
    StashBrowser::lands(&stashes, cx);
    assert_eq!(
        alerted(cx),
        said,
        "the drawn refusal's alert stays as Index only is chosen"
    );
    git_cmd(&["merge", "--abort"]);
    drop(stashes);
    close(cx);
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    drop(fixture);
}
