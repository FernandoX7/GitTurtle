use super::*;
use ::core::prelude::v1::test;

/// A side whose Git LFS object is missing offers its download in the
/// review as in Compare, Download Before… alone where only the old
/// object is missing, in Diagrams and beneath a failing After's line in
/// Patch, its frame on the line's text edge at 13 and 18 pt; a press
/// opens the download's form over the review, and as the write it asks
/// for ends the file's preview is read again. The review said the object
/// was missing and offered nothing.
#[gpui::test]
async fn the_review_offers_a_missing_side_s_download(cx: &mut gpui_kit::TestAppContext) {
    use crate::native_accessibility::written;
    use crate::tags::tests::{git, tagged_repository, window};
    use sha2::{Digest, Sha256};
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    let store = |text: &str, bytes: &str| {
        let oid = gitturtle_core::lower_hex(Sha256::digest(text));
        let directory = repo
            .path()
            .join(".git/lfs/objects")
            .join(&oid[..2])
            .join(&oid[2..4]);
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join(&oid), bytes).unwrap();
    };
    let pointer = |text: &str| {
        format!(
            "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize {}\n",
            gitturtle_core::lower_hex(Sha256::digest(text)),
            text.len()
        )
    };
    let (diagram, damaged) = ("flowchart LR\n  A --> B\n", "flowchart LR\n  C --> D\n");
    store(diagram, diagram);
    store(damaged, &"x".repeat(damaged.len()));
    let gone = |name: &str| pointer(&format!("flowchart LR\n  {name} --> Gone\n"));
    let sides = [
        ("flow.mmd", gone("One"), pointer(diagram)),
        ("damaged.mmd", gone("Two"), pointer(damaged)),
    ];
    for (path, before, _) in &sides {
        std::fs::write(repo.path().join(path), before).unwrap();
    }
    git(repo.path(), &["add", "."]);
    git(repo.path(), &["commit", "--quiet", "-m", "Before"]);
    for (path, _, after) in &sides {
        std::fs::write(repo.path().join(path), after).unwrap();
    }
    git(repo.path(), &["add", "."]);
    git(repo.path(), &["commit", "--quiet", "-m", "After"]);
    let files = last_commit_files(&repo);
    let (app, cx) = window(cx, &repo);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1480.), px(973.)));
    let browser = inspecting(&app, cx, &files);
    let mode = |mode: usize, cx: &mut gpui::VisualTestContext| {
        cx.update(|window, cx| {
            browser.update(cx, |browser, cx| {
                browser.text_mode = mode;
                browser.prepare_editor(window, cx);
                cx.notify();
            })
        });
        crate::tags::tests::draw(cx);
    };
    // Diagrams, only the old object missing: Download Before… alone.
    choose(&browser, cx, file_index(&files, "flow.mmd"));
    mode(3, cx);
    let button = cx
        .debug_bounds("download-lfs-side-0")
        .expect("Before offers its download");
    assert!(
        cx.debug_bounds("download-lfs-side-1").is_none(),
        "After, whose object is local, offers none"
    );
    assert_eq!(
        written::get("download-lfs-side-0").and_then(|node| node.node.label().map(str::to_owned)),
        Some("Download Before…".to_owned()),
        "the review names the download as Compare does"
    );
    // Patch, beneath After's failure line: the frame on its text edge.
    choose(&browser, cx, file_index(&files, "damaged.mmd"));
    mode(0, cx);
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        crate::tags::tests::draw(cx);
        let line = cx
            .debug_bounds("series-lfs-failure-region")
            .expect("After's failure line");
        let button = cx
            .debug_bounds("download-lfs-side-0")
            .expect("Before offers its download beneath the line");
        let edge = cx.update(|window, _| window.rem_size() * 0.75);
        assert!(
            (button.left() - (line.left() + edge)).abs() <= px(0.25)
                && button.top() >= line.bottom() - px(0.25),
            "{text} pt: {button:?} stands its frame on the line's text edge, {edge:?} \
             into {line:?}, beneath it"
        );
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    // Back to Diagrams' file: a press opens the form over the review.
    choose(&browser, cx, file_index(&files, "flow.mmd"));
    mode(3, cx);
    let _ = button;
    let button = cx
        .debug_bounds("download-lfs-side-0")
        .expect("Before offers its download");
    written::forget();
    cx.simulate_click(button.center(), Modifiers::none());
    crate::tags::tests::draw(cx);
    assert!(
        written::get("lfs-download-file")
            .and_then(|node| node.node.value().map(str::to_owned))
            .is_some_and(|file| file.contains("flow.mmd")),
        "the download's form opens for the file's object"
    );
    assert!(
        browser.read_with(cx, |browser, _| browser.has_asking()),
        "the review records the download it asked for"
    );
    // The write runs and ends: the file's preview is read again.
    // By its showing: a comparison read again may land at the address
    // the one it replaces was freed from, as with seed 2.
    let shown = |cx: &mut gpui::VisualTestContext| {
        browser.read_with(cx, |browser, _| {
            browser.content.is_some().then_some(browser.showing)
        })
    };
    let before = shown(cx);
    cx.update(|window, cx| window.close_dialog(cx));
    let me = crate::lfs_download::Asker::Review(browser.entity_id());
    cx.update(|window, cx| app.update(cx, |app, cx| app.simulate_lfs_download(me, window, cx)));
    crate::tags::tests::draw(cx);
    assert_eq!(shown(cx), before, "nothing is read while the write runs");
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.simulate_lfs_download_end(None, window, cx)
        })
    });
    browser.read_with(cx, |browser, _| browser.worker.wait_idle());
    crate::tags::tests::draw(cx);
    assert!(
        shown(cx).is_some() && shown(cx) != before,
        "the file's preview is read again as the write ends"
    );
    assert!(
        browser.read_with(cx, |browser, _| !browser.has_lfs_download()),
        "and the review follows it no further"
    );
}

/// The review of `app`'s repository inspecting `files`, `flow.mmd`
/// chosen in Diagrams, which offers Download Before….
fn reviewing_download(
    app: &Entity<GitTurtle>,
    cx: &mut gpui::VisualTestContext,
    files: &[FileChange],
) -> Entity<SeriesBrowser> {
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1480.), px(973.)));
    let browser = inspecting(app, cx, files);
    choose(&browser, cx, file_index(files, "flow.mmd"));
    cx.update(|window, cx| {
        browser.update(cx, |browser, cx| {
            browser.text_mode = 3;
            browser.prepare_editor(window, cx);
            cx.notify();
        })
    });
    crate::tags::tests::draw(cx);
    browser
}

/// Whether `which` of `browser`'s focus handles holds focus.
fn holds_focus(
    browser: &Entity<SeriesBrowser>,
    cx: &mut gpui::VisualTestContext,
    which: fn(&SeriesBrowser) -> &FocusHandle,
) -> bool {
    cx.update(|window, cx| which(browser.read(cx)).is_focused(window))
}

/// The review covers the operation bar, so the download it asked for
/// says its progress, offers its Cancel and says how it failed in the
/// review's own Download row: once the write looks busy, where the
/// pressed Download stood, the row keeping its height and place, focus
/// moving to Cancel; then a failure's words, announced at once, and the
/// Download back with focus. The review showed none of them, while its
/// confirmation said the download could be cancelled from the operation
/// bar, which it covered.
#[gpui::test]
async fn the_review_s_download_says_its_progress_cancel_and_outcome(
    cx: &mut gpui_kit::TestAppContext,
) {
    use crate::native_accessibility::written;
    let (_fixture, repo, files) = missing_before();
    let (app, cx) = crate::tags::tests::window(cx, &repo);
    let browser = reviewing_download(&app, cx, &files);
    let pressed = cx
        .debug_bounds("download-lfs-side-0")
        .expect("Download Before… is offered");
    // Pressed from the keyboard, as a mouse press takes no focus.
    cx.update(|window, cx| browser.read(cx).download_focus[0].clone().focus(window, cx));
    crate::tags::tests::draw(cx);
    enter(cx, true);
    enter(cx, false);
    assert!(
        cx.debug_bounds("lfs-download-file").is_some(),
        "Enter on Download Before… opens its form"
    );
    // Its form gives way to its confirmation, whose write runs for the
    // review, and focus comes back to the Download pressed.
    cx.update(|window, cx| window.close_dialog(cx));
    crate::tags::tests::draw(cx);
    assert!(
        holds_focus(&browser, cx, |browser| &browser.download_focus[0]),
        "focus is back on Download Before…"
    );
    let me = crate::lfs_download::Asker::Review(browser.entity_id());
    cx.update(|window, cx| app.update(cx, |app, cx| app.simulate_lfs_download(me, window, cx)));
    crate::tags::tests::draw(cx);
    assert!(
        cx.debug_bounds("lfs-download-progress").is_none()
            && cx.debug_bounds("download-lfs-side-0").is_some(),
        "through the busy delay the row stands as it was"
    );
    cx.executor()
        .advance_clock(crate::workspace::BUSY_LOOK_DELAY);
    crate::tags::tests::draw(cx);
    assert!(
        cx.debug_bounds("download-lfs-side-0").is_none(),
        "the pressed Download gives its place"
    );
    let progress = cx
        .debug_bounds("lfs-download-progress")
        .expect("the window's progress stands where it stood");
    let cancel = cx
        .debug_bounds("cancel-lfs-download")
        .expect("beside Cancel download");
    assert!(
        (progress.left() - pressed.left()).abs() <= px(0.5),
        "where the Download stood: {progress:?}, {pressed:?}"
    );
    assert!(
        (cancel.top() - pressed.top()).abs() <= px(0.5)
            && (cancel.size.height - pressed.size.height).abs() <= px(0.5),
        "the row keeps its height and place: {cancel:?}, {pressed:?}"
    );
    assert_eq!(
        written::get("lfs-download-progress")
            .and_then(|node| node.node.label().map(str::to_owned))
            .as_deref(),
        Some("Download object"),
        "it says the operation's busy label"
    );
    assert!(
        holds_focus(&browser, cx, |browser| &browser.download_cancel),
        "focus moves from the vanished Download to Cancel"
    );
    // Unpressed, as a download the person cancelled is no failure
    // (`a_download_the_person_cancels_ends_as_no_failure`).
    let words = "Git LFS could not reach origin";
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.simulate_lfs_download_end(Some(words), window, cx)
        })
    });
    crate::tags::tests::draw(cx);
    cx.debug_bounds("lfs-download-failure")
        .expect("the failure is said in the row");
    assert_eq!(
        written::get("lfs-download-failure")
            .and_then(|node| node.node.value().map(str::to_owned))
            .as_deref(),
        Some(words),
        "in its own words"
    );
    assert!(
        cx.debug_bounds("download-lfs-side-0").is_some()
            && holds_focus(&browser, cx, |browser| &browser.download_focus[0]),
        "Download Before… returns, with focus"
    );
    let (_, alerted) = crate::copy_feedback::tests::alerted(cx).expect("the failure is announced");
    assert_eq!(alerted, words, "at once");
}

/// The review's download runs for the review through its own form and
/// confirmation, whose Review download records who asked: driven from
/// the keyboard, Tab onto Download Before… and Enter, then the form's
/// Review download and the confirmation's Download object, the write
/// runs for the review, the confirmation says where its Cancel stands,
/// focus stays on the Download through the busy delay and moves to
/// Cancel as the progress shows. Every other test said who asked
/// itself, so with the form's record gone the write ran for Compare,
/// whose header the review covers, and every test stayed green.
#[gpui::test]
async fn the_review_s_form_and_confirmation_run_its_download(cx: &mut gpui_kit::TestAppContext) {
    use crate::native_accessibility::written;
    let (_fixture, repo, files) = missing_before();
    let (app, cx) = crate::tags::tests::window(cx, &repo);
    let browser = reviewing_download(&app, cx, &files);
    // The write waits, as a transfer would, while the test looks.
    let held = app.read_with(cx, |app, _| app.operations.hold());
    for _ in 0..40 {
        if holds_focus(&browser, cx, |browser| &browser.download_focus[0]) {
            break;
        }
        cx.simulate_keystrokes("tab");
        crate::tags::tests::draw(cx);
    }
    assert!(
        holds_focus(&browser, cx, |browser| &browser.download_focus[0]),
        "Tab reaches Download Before…"
    );
    enter(cx, true);
    enter(cx, false);
    assert!(
        cx.debug_bounds("lfs-download-file").is_some(),
        "Enter on Download Before… opens its form"
    );
    app.update(cx, |app, cx| app.stand_in_plan("origin", cx));
    crate::tags::tests::draw(cx);
    let review = cx
        .debug_bounds("dialog-ok: Review download")
        .expect("the form offers Review download");
    cx.simulate_click(review.center(), Modifiers::none());
    crate::tags::tests::draw(cx);
    let consequences = written::get("operation-consequences")
        .and_then(|node| node.node.value().or(node.node.label()).map(str::to_owned))
        .expect("the confirmation says the download's consequences");
    assert!(
        consequences
            .contains("While it runs, Cancel download stands in the review's Download row."),
        "it says where the review's Cancel stands: {consequences}"
    );
    let confirm = cx
        .debug_bounds("dialog-ok: Download object")
        .expect("the confirmation offers Download object");
    cx.simulate_click(confirm.center(), Modifiers::none());
    crate::tags::tests::draw(cx);
    let me = crate::lfs_download::Asker::Review(browser.entity_id());
    assert_eq!(
        app.read_with(cx, |app, _| app.lfs_downloads.running()),
        Some(me),
        "the write runs for the review"
    );
    assert!(
        cx.debug_bounds("lfs-download-progress").is_none()
            && holds_focus(&browser, cx, |browser| &browser.download_focus[0]),
        "through the busy delay focus is back on Download Before…"
    );
    cx.executor()
        .advance_clock(crate::workspace::BUSY_LOOK_DELAY);
    crate::tags::tests::draw(cx);
    assert!(
        cx.debug_bounds("lfs-download-progress").is_some()
            && cx.debug_bounds("cancel-lfs-download").is_some(),
        "the progress and Cancel download stand in the review's row"
    );
    assert!(
        holds_focus(&browser, cx, |browser| &browser.download_cancel),
        "focus moves to Cancel download as the progress shows"
    );
    // The stand-in's write refuses as it runs, before any command.
    drop(held);
    app.read_with(cx, |app, _| app.operations.drain());
    crate::tags::tests::draw(cx);
    assert!(
        app.read_with(cx, |app, _| app.lfs_downloads.running())
            .is_none(),
        "the write ends"
    );
}

/// Ends the review's download, failing with `failure` or succeeding,
/// and lands any read its end asks for.
fn end_download(
    app: &Entity<GitTurtle>,
    browser: &Entity<SeriesBrowser>,
    cx: &mut gpui::VisualTestContext,
    failure: Option<&str>,
) {
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.simulate_lfs_download_end(failure, window, cx)
        })
    });
    browser.read_with(cx, |browser, _| browser.worker.wait_idle());
    crate::tags::tests::draw(cx);
}

/// Only the caller that asked reads again: a review download reads only
/// the review's preview, whose unchanged file it once read again too,
/// while one Compare asked for captures Compare's.
#[gpui::test]
async fn only_the_caller_that_asked_reads_again(cx: &mut gpui_kit::TestAppContext) {
    let (_fixture, repo, files) = missing_before();
    let (app, cx) = crate::tags::tests::window(cx, &repo);
    let browser = reviewing_download(&app, cx, &files);
    app.update(cx, |app, _| {
        app.files = files.clone();
        app.selected_file = Some(0);
    });
    for (asker, captures) in [
        (
            crate::lfs_download::Asker::Review(browser.entity_id()),
            false,
        ),
        (crate::lfs_download::Asker::Compare, true),
    ] {
        let captured = cx.update(|window, cx| {
            app.update(cx, |app, cx| app.simulate_lfs_download(asker, window, cx))
        });
        assert_eq!(
            captured.is_some(),
            captures,
            "{asker:?} captures Compare's preview only where Compare asked"
        );
        end_download(&app, &browser, cx, None);
    }
}

/// A review closed or released while its download runs hands it over
/// to Compare: as the write began, Compare's preview was kept where
/// Compare showed the object it fetches, and the end Compare now owns
/// reads that preview again, so Compare never keeps "not downloaded"
/// after a success. While the review is open its download reads none of
/// Compare's preview, and Compare showing another object keeps none.
/// Left to a closed review, the end reached no one.
#[gpui::test]
async fn a_review_closed_while_its_download_runs_hands_it_to_compare(
    cx: &mut gpui_kit::TestAppContext,
) {
    use crate::lfs_download::Asker;
    let (_fixture, repo, files) = missing_before();
    let (app, cx) = crate::tags::tests::window(cx, &repo);
    let flow = file_index(&files, "flow.mmd");
    let browser = reviewing_download(&app, cx, &files);
    let target = browser.read_with(cx, |browser, _| {
        let content = browser.content.as_deref().expect("flow.mmd's preview");
        gitturtle_recovery_ui::host::preview_targets(content, &files[flow])
            .into_iter()
            .find_map(|(side, target)| (side == 0).then_some(target))
            .expect("Before's missing object")
    });
    // Compare shows flow.mmd of the same commit.
    app.update(cx, |app, _| {
        app.files = files.clone();
        app.selected_file = Some(flow);
    });
    let begin = |browser: &Entity<SeriesBrowser>, cx: &mut gpui::VisualTestContext| {
        let me = Asker::Review(browser.entity_id());
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.simulate_lfs_download_of(me, Some(&target), window, cx)
            })
        })
    };
    let end = |kept, cx: &mut gpui::VisualTestContext| {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.simulate_lfs_download_end_with(None, kept, window, cx)
            })
        })
    };
    let kept = begin(&browser, cx);
    assert!(
        kept.is_some(),
        "Compare's preview is kept where it shows the object"
    );
    assert!(
        end(kept, cx).is_none(),
        "the review open, its end reads none of it"
    );
    let other = files[flow].new_oid.clone();
    app.update(cx, |app, _| app.files[flow].old_oid = other);
    assert!(
        begin(&browser, cx).is_none(),
        "Compare showing another object keeps nothing"
    );
    end(None, cx);
    app.update(cx, |app, _| app.files = files.clone());
    // Closed while it runs.
    let kept = begin(&browser, cx);
    cx.update(|window, cx| browser.update(cx, |browser, cx| browser.close(window, cx)));
    assert_eq!(
        app.read_with(cx, |app, _| app.lfs_downloads.running()),
        Some(Asker::Compare),
        "the closed review hands its download to Compare"
    );
    assert!(
        kept.is_some() && end(kept.clone(), cx) == kept,
        "whose end reads Compare's preview again"
    );
    // Released while it runs, its dialog closed by the window.
    let browser = reviewing_download(&app, cx, &files);
    let kept = begin(&browser, cx);
    cx.update(|window, cx| window.close_dialog(cx));
    let weak = browser.downgrade();
    drop(browser);
    // The last frame holds the dialog's content until the next.
    crate::tags::tests::draw(cx);
    cx.run_until_parked();
    assert!(weak.upgrade().is_none(), "the review is released");
    assert_eq!(
        app.read_with(cx, |app, _| app.lfs_downloads.running()),
        Some(Asker::Compare),
        "a released review hands its download to Compare"
    );
    assert!(kept.is_some() && end(kept.clone(), cx) == kept);
}

/// Delivers `events` to the window with no frame between them, as a
/// double-click's clicks arrive before the first one's frame
/// (`dialog_close_tests::deliver_before_a_frame`).
fn deliver_before_a_frame(cx: &mut gpui::VisualTestContext, events: Vec<PlatformInput>) {
    const EFFECT_ROUNDS: usize = 32;
    fn deliver(
        window: AnyWindowHandle,
        mut events: std::vec::IntoIter<PlatformInput>,
        rounds: usize,
        cx: &mut App,
    ) {
        if rounds > 0 {
            cx.defer(move |cx| deliver(window, events, rounds - 1, cx));
            return;
        }
        let Some(event) = events.next() else {
            return;
        };
        window
            .update(cx, |_, window, cx| window.dispatch_event(event, cx))
            .expect("the window is open");
        cx.defer(move |cx| deliver(window, events, EFFECT_ROUNDS, cx));
    }
    cx.update(|window, cx| {
        let handle = window.window_handle();
        let mut events = events.into_iter();
        if let Some(first) = events.next() {
            window.dispatch_event(first, cx);
        }
        cx.defer(move |cx| deliver(handle, events, EFFECT_ROUNDS, cx));
    });
    cx.run_until_parked();
}

/// A left click's press and release at `at`, the `count`th of a run.
fn click_at(at: Point<Pixels>, count: usize) -> [PlatformInput; 2] {
    [
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::default(),
            click_count: count,
            first_mouse: false,
        }),
        PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::default(),
            click_count: count,
        }),
    ]
}

/// A second press finds the download's form open and does nothing, in
/// the review and Compare alike: a double-click whose clicks arrived
/// before any frame opened two identical forms. A held Enter, whose
/// X11 repeats arrive as fresh presses, opens one too.
#[gpui::test]
async fn a_second_press_finds_the_form_open(cx: &mut gpui_kit::TestAppContext) {
    let (_fixture, repo, files) = missing_before();
    let (app, cx) = crate::tags::tests::window(cx, &repo);
    let browser = reviewing_download(&app, cx, &files);
    let at = cx
        .debug_bounds("download-lfs-side-0")
        .expect("Download Before… is offered")
        .center();
    let forms = crate::lfs_download::FORMS_OPENED.get();
    let [down, up] = click_at(at, 1);
    let [again, released] = click_at(at, 2);
    deliver_before_a_frame(cx, vec![down, up, again, released]);
    crate::tags::tests::draw(cx);
    assert_eq!(
        crate::lfs_download::FORMS_OPENED.get() - forms,
        1,
        "a double-click before any frame opens one form"
    );
    let target = browser.read_with(cx, |browser, _| {
        let content = browser.content.as_deref().expect("the preview landed");
        gitturtle_recovery_ui::host::preview_targets(
            content,
            &files[file_index(&files, "flow.mmd")],
        )
        .remove(0)
        .1
    });
    let opened = cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_lfs_download(target, crate::lfs_download::Asker::Compare, window, cx)
        })
    });
    assert!(!opened, "Compare's press finds the form open too");
    // Closed, it gives focus back to Download Before…, where a held
    // Enter opens one form.
    cx.update(|window, cx| window.close_dialog(cx));
    crate::tags::tests::draw(cx);
    cx.update(|window, cx| browser.read(cx).download_focus[0].clone().focus(window, cx));
    crate::tags::tests::draw(cx);
    let forms = crate::lfs_download::FORMS_OPENED.get();
    for _ in 0..7 {
        enter(cx, true);
    }
    enter(cx, false);
    assert_eq!(
        crate::lfs_download::FORMS_OPENED.get() - forms,
        1,
        "a held Enter opens one form"
    );
}
