use super::*;
use ::core::prelude::v1::test;

/// The review of `app`'s repository inspecting `files`, `flow.mmd`
/// chosen in Diagrams, which offers Download Before….
fn reviewing_download(
    host: &Rc<TestRecoveryHost>,
    repo: &GitRepository,
    cx: &mut VisualTestContext,
    files: &[FileChange],
) -> Entity<SeriesBrowser> {
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1480.), px(973.)));
    let browser = inspecting(host, repo, cx, files);
    choose(&browser, cx, file_index(files, "flow.mmd"));
    cx.update(|window, cx| {
        browser.update(cx, |browser, cx| {
            browser.text_mode = 3;
            browser.prepare_editor(window, cx);
            cx.notify();
        })
    });
    draw(cx);
    browser
}

/// Whether `which` of `browser`'s focus handles holds focus.
fn holds_focus(
    browser: &Entity<SeriesBrowser>,
    cx: &mut VisualTestContext,
    which: fn(&SeriesBrowser) -> &FocusHandle,
) -> bool {
    cx.update(|window, cx| which(browser.read(cx)).is_focused(window))
}

/// The review's Download row in QA's window, 18 pt in 461 × 490 at
/// scales 2 and 1.2, gives way in Compare's order: beneath a failing
/// After's line in Patch, the line gives way first, the row keeps its
/// height, its sentence in the button's tooltip and description, and the
/// comparison keeps one whole row inside the preview's box, whether the
/// row rests, its download runs or it failed. A failure's words stand
/// on the button's line and end in an ellipsis, whole in their tooltip,
/// so a failure landing never grows the row: wrapped, they took a line
/// of their own, about 25 px at 18 pt, as they landed. With both sides'
/// objects missing, the buttons' word gives way, Cancel download's with
/// it, and the two share a line in every state, the sentence given way,
/// their whole names their accessible names, the comparison keeping a
/// whole row (kept "Cancel download", whose running form left them no
/// shared line, they stacked with their word and the comparison's least
/// row ended 1.5 px past the box's foot). Where they share one with
/// their word, at
/// 18 pt in a 1,000 × 680 window, the sentence a measurement stands
/// beside them stands on their line, ending inside the row.
#[gpui_kit::test]
async fn the_review_s_download_row_keeps_its_height_and_a_row_at_18_pt(
    cx: &mut gpui_kit::TestAppContext,
) {
    use {draw, git, tagged_repository, window};
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    let pointer = |text: &str| {
        format!(
            "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize {}\n",
            sha256_hex(text.as_bytes()),
            text.len()
        )
    };
    // After's object stored with the wrong bytes: damaged.
    let damaged = "flowchart LR\n  C --> D\n";
    let oid = sha256_hex(damaged.as_bytes());
    let directory = repo
        .path()
        .join(".git/lfs/objects")
        .join(&oid[..2])
        .join(&oid[2..4]);
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join(&oid), "x".repeat(damaged.len())).unwrap();
    let gone = |name: &str| pointer(&format!("flowchart LR\n  {name} --> Gone\n"));
    let sides = [
        ("damaged.mmd", gone("One"), pointer(damaged)),
        ("both.mmd", gone("Two"), gone("Three")),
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
    let (host, _root, cx) = window(cx, &repo);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(461.), px(490.)));
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    let browser = inspecting(&host, &repo, cx, &files);
    let patch = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            browser.update(cx, |browser, cx| {
                browser.text_mode = 0;
                browser.prepare_editor(window, cx);
                cx.notify();
            })
        });
        draw(cx);
        draw(cx);
    };
    // The preview lies below the body's fold here: its own handle,
    // focused, reveals it, as Tab into it does.
    let reveal = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let body = &browser.read(cx).body;
            body.reveal_next_focus();
            body.focus("series-file-preview", cx).focus(window, cx);
        });
        draw(cx);
        draw(cx);
    };
    // The row's bounds, its first button's, and the comparison's,
    // checked to stand in order inside the preview's box.
    let drawn = |at: &str, cx: &mut VisualTestContext| {
        let device = cx.update(|window, _| px(1. / window.scale_factor()));
        let floor = cx.update(|window, _| comparison_floor(1., window));
        let preview = cx
            .debug_bounds("series-file-preview")
            .expect("the preview's box");
        let button = cx
            .debug_bounds("download-lfs-side-0")
            .or_else(|| cx.debug_bounds("cancel-lfs-download"))
            .expect("the row's first control");
        let body = cx
            .debug_bounds("lfs-comparison")
            .expect("the comparison beneath the row");
        if let Some(line) = cx.debug_bounds("series-lfs-failure-region") {
            assert!(
                line.top() >= preview.top() - device / 2.
                    && line.bottom() <= button.top() + device / 2.,
                "{at}: the line, {line:?}, stands above the row, {button:?}, in {preview:?}"
            );
        }
        assert!(
            button.bottom() <= body.top() + device / 2.
                && body.size.height >= floor - device / 2.
                && body.bottom() <= preview.bottom() + device / 2.,
            "{at}: beneath {button:?} the comparison, {body:?}, keeps a whole row, \
             {floor:?}, inside {preview:?}"
        );
        (button, body, device)
    };
    choose(&browser, cx, file_index(&files, "damaged.mmd"));
    patch(cx);
    for scale in [2.0f32, 1.2] {
        cx.update(|window, _| window.set_scale_factor(scale));
        reveal(cx);
        drawn(&format!("damaged.mmd at scale {scale}"), cx);
        assert!(
            cx.debug_bounds("lfs-preview-download-explanation")
                .is_none(),
            "scale {scale}: beside the line the sentence moves to the button"
        );
    }
    cx.update(|window, _| window.set_scale_factor(2.));
    reveal(cx);
    let (pressed, rest, device) = drawn("resting", cx);
    // Running: the progress and Cancel where Download stood.
    start_download(&host, &browser, cx, pressed.center());
    cx.executor().advance_clock(BUSY_LOOK_DELAY);
    draw(cx);
    draw(cx);
    let (cancel, body, _) = drawn("running", cx);
    cx.debug_bounds("lfs-download-progress")
        .expect("the progress stands in the row");
    assert!(
        (cancel.top() - pressed.top()).abs() <= device / 2.
            && (body.top() - rest.top()).abs() <= device / 2.,
        "running, the row keeps its height: {cancel:?} for {pressed:?}, {body:?} for {rest:?}"
    );
    // Failed: words longer than the row ends on the button's line.
    let words = "Git LFS could not reach origin: the remote refused the batch \
                 request for this object after three attempts";
    end_download(&host, &browser, cx, Some(words));
    draw(cx);
    let (button, body, _) = drawn("failed", cx);
    let failure = cx
        .debug_bounds("lfs-download-failure")
        .expect("the failure is said in the row");
    // After the button, which keeps the place where it was pressed.
    assert!(
        (failure.center().y - button.center().y).abs() <= device / 2.
            && failure.left() >= button.right() - device / 2.
            && (button.left() - pressed.left()).abs() <= device / 2.,
        "the failure's words, {failure:?}, stand after the button on its line, \
         {button:?}, which stays where it was pressed, {pressed:?}"
    );
    assert!(
        (button.top() - pressed.top()).abs() <= device / 2.
            && (body.top() - rest.top()).abs() <= device / 2.,
        "a failure landing keeps the row's height: {button:?} for {pressed:?}, {body:?} \
         for {rest:?}"
    );
    // Both sides missing: the review keeps each side's widest state, its
    // Download or the running form, so in the preview's 358 px at scale
    // 2 the buttons' word gives way, and with it Cancel download's, the
    // progress and a failure's words giving way first, and the two share
    // a line in every state, their whole names their accessible names
    // (`both_sides_keep_their_lines_as_either_runs_or_fails_at_18_pt`):
    // beneath them the comparison keeps a whole row inside the box.
    use written;
    let both = |fits: Option<bool>, cx: &mut VisualTestContext| {
        choose(&browser, cx, file_index(&files, "both.mmd"));
        lfs_download::SENTENCE_FITS.set(fits);
        patch(cx);
        reveal(cx);
        let sentence = cx.debug_bounds("lfs-preview-download-explanation");
        let before = cx.debug_bounds("download-lfs-side-0").expect("Before");
        let after = cx.debug_bounds("download-lfs-side-1").expect("After");
        lfs_download::SENTENCE_FITS.set(None);
        let names = ["download-lfs-side-0", "download-lfs-side-1"]
            .map(|id| written::get(id).and_then(|node| node.node.label().map(str::to_owned)));
        (sentence, before, after, names)
    };
    let (sentence, before, after, names) = both(None, cx);
    let inset = cx.update(|window, _| window.pixel_snap(window.rem_size() * 0.75));
    let preview = cx
        .debug_bounds("series-file-preview")
        .expect("the preview's box");
    assert!(
        sentence.is_none()
            && (after.center().y - before.center().y).abs() <= device / 2.
            && before.right() <= after.left() + device / 2.
            && after.right() <= preview.right() - inset + device / 2.,
        "the sentence, {sentence:?}, gives way and {before:?} and {after:?} share a line \
         inside {preview:?}"
    );
    assert_eq!(
        names,
        ["Download Before…", "Download After…"].map(|name| Some(name.to_owned())),
        "the whole names stay their accessible names"
    );
    let floor = cx.update(|window, _| comparison_floor(1., window));
    let body = cx
        .debug_bounds("lfs-comparison")
        .expect("the comparison beneath the row");
    assert!(
        after.bottom() <= body.top() + device / 2.
            && body.size.height >= floor - device / 2.
            && body.bottom() <= preview.bottom() + device / 2.,
        "beneath {after:?} the comparison, {body:?}, keeps a whole row, {floor:?}, inside \
         {preview:?}"
    );
    // Where they share a line with their word, at 18 pt in a 1,000 ×
    // 680 window, the sentence a measurement stands beside them stands
    // there on their line, ending inside the row.
    cx.simulate_resize(size(px(1000.), px(680.)));
    let (sentence, before, after, _) = both(Some(true), cx);
    let preview = cx
        .debug_bounds("series-file-preview")
        .expect("the preview's box");
    let sentence = sentence.expect("the sentence is stood beside the buttons");
    assert!(
        sentence.left() >= preview.left() + inset - device / 2.
            && sentence.right() <= before.left() + device / 2.
            && before.right() <= after.left() + device / 2.
            && after.right() <= preview.right() - inset + device / 2.
            && (before.center().y - sentence.center().y).abs() <= device / 2.
            && (after.center().y - sentence.center().y).abs() <= device / 2.,
        "{sentence:?} stands beside {before:?} and {after:?} on one line, inside {preview:?}"
    );
    drawn("both sides at 1,000 × 680", cx);
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A repository whose last commit changes `both.mmd`, a Git LFS pointer
/// whose objects on both sides are missing from the local store, and
/// that commit's changed files.
fn missing_both() -> (tempfile::TempDir, GitRepository, Vec<FileChange>) {
    missing_both_with(&[])
}

/// [`missing_both`], its last commit also adding each of `others`, a
/// text file, so the review can show another file of that commit.
fn missing_both_with(others: &[&str]) -> (tempfile::TempDir, GitRepository, Vec<FileChange>) {
    use {git, tagged_repository};
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    for (message, name) in [("Before", "Two"), ("After", "Three")] {
        let text = format!("flowchart LR\n  {name} --> Gone\n");
        let pointer = format!(
            "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize {}\n",
            sha256_hex(text.as_bytes()),
            text.len()
        );
        std::fs::write(repo.path().join("both.mmd"), pointer).unwrap();
        if message == "After" {
            for other in others {
                std::fs::write(repo.path().join(other), "Notes\n").unwrap();
            }
        }
        git(repo.path(), &["add", "."]);
        git(repo.path(), &["commit", "--quiet", "-m", message]);
    }
    let files = last_commit_files(&repo);
    (fixture, repo, files)
}

/// The review's two Download buttons share a line only where they would
/// in every state its row takes: each side in its widest state, its
/// Download or its running form, one side running at a time, and a
/// failure's words kept beside them (`lfs_download::buttons_share_line`).
/// With both sides' objects missing at 18 pt in QA's 461 × 490 window at
/// scale 2, the comparison's row takes the buttons' word, and with it
/// Cancel download's, which reads "Cancel" (its accessible name and
/// tooltip saying what it cancels), the progress and a failure's words
/// giving way first: so the two sides share one line at rest, as either
/// side's download runs and as it fails, Cancel and the other Download
/// apart, and the comparison keeps a whole row inside the preview's box
/// throughout. Pressed, Cancel reads "Cancelling…", as wide as before,
/// and no longer cancels. In a 600 × 490 window the progress stays whole
/// and the two share a line in every state.
/// Kept "Cancel download", whose running form left the two no shared
/// line, the two stacked in every state and the comparison's row ended
/// 1.5 px past the box's foot; before that, decided from the Downloads
/// alone, Before's running form drew Cancel over After… by 7 px.
#[gpui_kit::test]
async fn both_sides_keep_their_lines_as_either_runs_or_fails_at_18_pt(
    cx: &mut gpui_kit::TestAppContext,
) {
    use draw;
    use written;
    let (_fixture, repo, files) = missing_both();
    let (host, _root, cx) = window(cx, &repo);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(461.), px(490.)));
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.update(|window, _| window.set_scale_factor(2.));
    let browser = inspecting(&host, &repo, cx, &files);
    let device = cx.update(|window, _| px(1. / window.scale_factor()));
    let floor = cx.update(|window, _| comparison_floor(1., window));
    let whole = cx.update(|window, _| {
        laid_out_text_width(
            line_widths(&[("Download object", appearance::ui_text(12.))], window),
            window,
        )
    });
    // Patch, its preview revealed below the body's fold by its own
    // handle, focused, as Tab into it does.
    let shown = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            browser.update(cx, |browser, cx| {
                browser.text_mode = 0;
                browser.prepare_editor(window, cx);
                let body = &browser.body;
                body.reveal_next_focus();
                body.focus("series-file-preview", cx).focus(window, cx);
                cx.notify();
            })
        });
        draw(cx);
        draw(cx);
    };
    let apart = |a: Bounds<Pixels>, b: Bounds<Pixels>| {
        a.right() <= b.left() + device / 2.
            || b.right() <= a.left() + device / 2.
            || a.bottom() <= b.top() + device / 2.
            || b.bottom() <= a.top() + device / 2.
    };
    let one_line = |parts: &[Bounds<Pixels>]| {
        parts
            .iter()
            .all(|part| (part.center().y - parts[0].center().y).abs() <= device / 2.)
    };
    // The comparison beneath the row keeps a whole row inside the box.
    let comparison = |at: &str, cx: &mut VisualTestContext| {
        let preview = cx
            .debug_bounds("series-file-preview")
            .expect("the preview's box");
        let body = cx
            .debug_bounds("lfs-comparison")
            .expect("the comparison beneath the row");
        assert!(
            body.size.height >= floor - device / 2.
                && body.bottom() <= preview.bottom() + device / 2.,
            "{at}: the comparison, {body:?}, keeps a whole row, {floor:?}, inside \
             {preview:?}"
        );
        body
    };
    let label =
        || COMPACT_LABELS.with(|labels| labels.borrow().get("cancel-lfs-download").cloned());
    let words = "Git LFS could not reach origin: the remote refused the batch request";
    for width in [461., 600.] {
        cx.simulate_resize(size(px(width), px(490.)));
        choose(&browser, cx, file_index(&files, "both.mmd"));
        shown(cx);
        let downloads = |cx: &mut VisualTestContext| {
            ["download-lfs-side-0", "download-lfs-side-1"].map(|id| cx.debug_bounds(id))
        };
        let rest = downloads(cx).map(|side| side.expect("both sides offer a download"));
        let body = comparison(&format!("{width} px wide, at rest"), cx);
        let shares = one_line(&rest);
        assert!(shares, "at {width} px the two share a line: {rest:?}");
        for side in [0, 1] {
            let at = format!("{width} px wide, side {side}");
            // Where it stands now: a failure's words before the two on
            // their shared line move them along it.
            let pressed = downloads(cx)[side].expect("the side's Download");
            start_download(&host, &browser, cx, pressed.center());
            cx.executor().advance_clock(BUSY_LOOK_DELAY);
            shown(cx);
            let progress = cx
                .debug_bounds("lfs-download-progress")
                .expect("the progress stands in the row");
            let cancel = cx
                .debug_bounds("cancel-lfs-download")
                .expect("beside Cancel download");
            let other = downloads(cx)[1 - side].expect("the other side's Download");
            assert!(
                progress.size.width > Pixels::ZERO
                    && apart(progress, cancel)
                    && apart(cancel, other)
                    && apart(progress, other)
                    && (!shares || one_line(&[progress, cancel, other])),
                "{at}: the progress, {progress:?}, Cancel, {cancel:?}, and the other \
                 Download, {other:?}, stand apart, on one line where the two share it"
            );
            if width > 461. {
                assert!(
                    progress.size.width >= whole - device / 2.,
                    "{at}: the progress, {progress:?}, is whole, {whole:?}"
                );
            } else {
                let name = ["Before", "After"][side];
                assert_eq!(
                    (
                        label().as_ref().map(|label| label.to_string()),
                        written::get("cancel-lfs-download")
                            .and_then(|node| node.node.label().map(str::to_owned)),
                    ),
                    (
                        Some("Cancel".to_owned()),
                        Some(format!("Cancel download of both.mmd's {name} object")),
                    ),
                    "{at}: Cancel's word gives way with the Downloads', its name whole"
                );
            }
            let running = comparison(&format!("{at}, running"), cx);
            assert!(
                (running.top() - body.top()).abs() <= device / 2.
                    && (other.top() - rest[1 - side].top()).abs() <= device / 2.,
                "{at}: running, the row keeps its height and lines: {running:?} for \
                 {body:?}, {other:?} for {:?}",
                rest[1 - side]
            );
            if width == 461. && side == 0 {
                // Pressed, it reads "Cancelling…" at its width and no
                // longer cancels.
                cx.simulate_click(cancel.center(), Modifiers::none());
                shown(cx);
                assert_eq!(
                    (
                        label().as_ref().map(|label| label.to_string()),
                        cx.debug_bounds("cancel-lfs-download"),
                        written::get("cancel-lfs-download").map(|node| node.node.is_disabled()),
                    ),
                    (Some("Cancelling…".to_owned()), Some(cancel), Some(true)),
                    "{at}: pressed, Cancel reads Cancelling… where it stood, unpressable"
                );
                // Ended by that press, the download is no failure: the
                // row is back at rest, both Downloads where they stood.
                // Started again, it fails below.
                end_download(&host, &browser, cx, Some(words));
                shown(cx);
                let back = downloads(cx).map(|side| side.expect("both Downloads are back"));
                assert!(
                    cx.debug_bounds("lfs-download-failure").is_none()
                        && lfs_download::drawn_glyph(true, side).as_deref()
                            != Some("icons/warning.svg")
                        && back.iter().zip(&rest).all(|(back, rest)| {
                            (back.left() - rest.left()).abs() <= device / 2.
                                && (back.top() - rest.top()).abs() <= device / 2.
                        }),
                    "{at}: cancelled, the row is at rest, {back:?}, as it stood, {rest:?}"
                );
                start_download(&host, &browser, cx, pressed.center());
                cx.executor().advance_clock(BUSY_LOOK_DELAY);
                shown(cx);
            }
            end_download(&host, &browser, cx, Some(words));
            shown(cx);
            // The failed Download's warning glyph, and its words where
            // they keep "Failed…".
            let sides = downloads(cx).map(|side| side.expect("both Downloads are back"));
            assert_eq!(
                lfs_download::drawn_glyph(true, side).as_deref(),
                Some("icons/warning.svg"),
                "{at}: the failed Download draws the warning glyph"
            );
            if let Some(failure) = cx.debug_bounds("lfs-download-failure") {
                assert!(
                    failure.size.width > Pixels::ZERO
                        && sides.iter().all(|side| apart(failure, *side))
                        && (!shares || one_line(&[failure, sides[0], sides[1]])),
                    "{at}: the failure's words, {failure:?}, stand beside {sides:?}"
                );
            }
            let ended = comparison(&format!("{at}, failed"), cx);
            assert!(
                (ended.top() - body.top()).abs() <= device / 2.
                    && sides
                        .iter()
                        .zip(&rest)
                        .all(|(side, rest)| (side.top() - rest.top()).abs() <= device / 2.),
                "{at}: failed, the row keeps its height and lines: {ended:?} for {body:?}, \
                 {sides:?} for {rest:?}"
            );
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A failure's words stand on the line of the side that failed, where
/// the person pressed: with both sides' objects missing at 18 pt in a
/// 461 × 680 window, where the two Downloads keep their word and stack,
/// After…'s failure stands after Download After…, which keeps the place
/// where it was pressed, and while it is drawn that Download's
/// accessible description says it ("Failed: …"), Before… keeping the
/// row's sentence. The words stood beside the first line's Download
/// Before…, which had not failed, and then before Download After…,
/// which moved right by their width as it failed, its ring with it.
#[gpui_kit::test]
async fn a_failure_stands_beside_the_download_that_failed(cx: &mut gpui_kit::TestAppContext) {
    use draw;
    use written;
    let (_fixture, repo, files) = missing_both();
    let (host, _root, cx) = window(cx, &repo);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(461.), px(680.)));
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.update(|window, _| window.set_scale_factor(2.));
    let browser = inspecting(&host, &repo, cx, &files);
    let device = cx.update(|window, _| px(1. / window.scale_factor()));
    choose(&browser, cx, file_index(&files, "both.mmd"));
    let shown = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            browser.update(cx, |browser, cx| {
                browser.text_mode = 0;
                browser.prepare_editor(window, cx);
                let body = &browser.body;
                body.reveal_next_focus();
                body.focus("series-file-preview", cx).focus(window, cx);
                cx.notify();
            })
        });
        draw(cx);
        draw(cx);
    };
    shown(cx);
    let downloads = |cx: &mut VisualTestContext| {
        ["download-lfs-side-0", "download-lfs-side-1"]
            .map(|id| cx.debug_bounds(id).unwrap_or_else(|| panic!("{id}")))
    };
    let [before, pressed] = downloads(cx);
    assert!(
        pressed.top() >= before.bottom() - device / 2.,
        "the two stack: {before:?}, {pressed:?}"
    );
    start_download(&host, &browser, cx, pressed.center());
    cx.executor().advance_clock(BUSY_LOOK_DELAY);
    shown(cx);
    let words = "Git LFS could not reach origin";
    end_download(&host, &browser, cx, Some(words));
    shown(cx);
    let failure = cx
        .debug_bounds("lfs-download-failure")
        .expect("the failure is said in the row");
    let [before, after] = downloads(cx);
    assert!(
        (failure.center().y - after.center().y).abs() <= device / 2.
            && failure.left() >= after.right() - device / 2.,
        "the words, {failure:?}, stand after Download After…, {after:?}, not \
         {before:?}"
    );
    assert!(
        (after.left() - pressed.left()).abs() <= device / 2.,
        "Download After…, {after:?}, keeps the place where it was pressed, {pressed:?}"
    );
    let described =
        |id: &str| written::get(id).and_then(|node| node.node.description().map(str::to_owned));
    assert_eq!(
        [
            described("download-lfs-side-0"),
            described("download-lfs-side-1")
        ],
        [
            Some(lfs_download::DOWNLOAD_EXPLANATION.to_owned()),
            Some(format!("Failed: {words}")),
        ],
        "the Download that failed says the words it stands beside"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The glyphs both sides' Downloads draw where only side `failed`'s
/// failure stands: its warning glyph, the other's pull glyph.
fn glyphs_with(failed: Option<usize>) -> [Option<String>; 2] {
    [0, 1].map(|side| {
        Some(if Some(side) == failed {
            "icons/warning.svg".to_owned()
        } else {
            "icons/pull.svg".to_owned()
        })
    })
}

/// A failure never shrinks to a bare ellipsis (decision, 2026-11-10):
/// with both sides' objects missing at 18 pt in QA's 461 × 490 window at
/// scale 2, where the two Downloads share a line without their word, a
/// long failure of After… leaves its words no room for "After:
/// Failed…", so nothing is drawn for them: Download After…'s warning
/// glyph, in place of its pull glyph, is the last thing standing, the
/// whole words in its tooltip and accessible description, said nowhere
/// else on screen. At 13 pt in a 1480 × 973 window the words are drawn,
/// naming the side that failed, as two sides on one line would not tell
/// which did. The words were drawn as "…".
#[gpui_kit::test]
async fn a_failure_never_shrinks_to_a_bare_ellipsis(cx: &mut gpui_kit::TestAppContext) {
    use draw;
    use written;
    let (_fixture, repo, files) = missing_both();
    let (host, _root, cx) = window(cx, &repo);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(461.), px(490.)));
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.update(|window, _| window.set_scale_factor(2.));
    let browser = inspecting(&host, &repo, cx, &files);
    choose(&browser, cx, file_index(&files, "both.mmd"));
    let shown = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            browser.update(cx, |browser, cx| {
                browser.text_mode = 0;
                browser.prepare_editor(window, cx);
                let body = &browser.body;
                body.reveal_next_focus();
                body.focus("series-file-preview", cx).focus(window, cx);
                cx.notify();
            })
        });
        draw(cx);
        draw(cx);
    };
    shown(cx);
    let after = cx
        .debug_bounds("download-lfs-side-1")
        .expect("Download After… is offered");
    start_download(&host, &browser, cx, after.center());
    cx.executor().advance_clock(BUSY_LOOK_DELAY);
    shown(cx);
    let words = "Git LFS could not reach origin: the remote refused the batch request \
                 for this object because its credentials have expired";
    end_download(&host, &browser, cx, Some(words));
    shown(cx);
    assert!(
        cx.debug_bounds("lfs-download-failure").is_none(),
        "the words, without room for \"After: Failed…\", are not drawn"
    );
    assert_eq!(
        [0, 1].map(|side| lfs_download::drawn_glyph(true, side)),
        glyphs_with(Some(1)),
        "Download After…'s warning glyph stands for them"
    );
    assert!(
        hover_shows(
            cx,
            "download-lfs-side-1",
            &format!("Download After… · Failed: {words}")
        ),
        "its tooltip says the whole words"
    );
    assert_eq!(
        written::get("download-lfs-side-1")
            .and_then(|node| node.node.description().map(str::to_owned)),
        Some(format!("Failed: {words}")),
        "Download After…'s accessible description says them"
    );
    // The test platform sets scale 2 on every resize: the scale after it.
    cx.simulate_resize(size(px(1480.), px(973.)));
    cx.update(|window, _| window.set_scale_factor(1.));
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    assert_eq!(cx.update(|window, _| window.scale_factor()), 1.);
    shown(cx);
    let failure = cx
        .debug_bounds("lfs-download-failure")
        .expect("the words are drawn");
    // They take the sentence's place at its width, which keeps the side's
    // name and "Failed…".
    let device = cx.update(|window, _| px(1. / window.scale_factor()));
    let [slot, least] = cx.update(|window, _| {
        [lfs_download::DOWNLOAD_EXPLANATION, "After: Failed…"].map(|text| {
            laid_out_text_width(
                line_widths(&[(text, appearance::ui_text(12.))], window),
                window,
            )
        })
    });
    assert!(
        (failure.size.width - slot).abs() <= device / 2.
            && failure.size.width >= least - device / 2.,
        "at 13 pt in a 1480 × 973 window the words, {failure:?}, stand in the sentence's \
         place, {slot:?} wide, at least {least:?}"
    );
    assert_eq!(
        written::get("lfs-download-failure").and_then(|node| node.node.value().map(str::to_owned)),
        Some(format!("After: {words}")),
        "beside both sides' Downloads the words name the side that failed"
    );
}

/// A failure never moves a Download, and the failed side's own Download
/// says which side failed (decisions, 2026-11-10): with both sides'
/// objects missing, at 18 pt in QA's 461 × 490 window at scale 2, where
/// the two share a line without their word and a long failure's words
/// have no room, and at 13 pt in a 1480 × 973 window, where the sentence
/// leads the line at rest and the words take its place at its width, a
/// failure of After… and then one of Before… leave both Downloads where
/// they stood at rest, the failed side's Download drawing the warning
/// glyph in place of its pull glyph, the other its pull glyph; once the
/// failure clears, as the person presses Download Before… again, its
/// glyph is the pull glyph again. Put before them, the failure's icon
/// moved both right by its width and the gap, at 13 pt the long words
/// pushed them to the row's end, and then, after them, a Before…
/// failure's icon stood after Download After… and read as After…'s.
#[gpui_kit::test]
async fn a_failure_moves_neither_download_and_marks_its_own(cx: &mut gpui_kit::TestAppContext) {
    use draw;
    let (_fixture, repo, files) = missing_both();
    let (host, _root, cx) = window(cx, &repo);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1480.), px(973.)));
    let initial = cx.update(|window, _| window.scale_factor());
    let browser = inspecting(&host, &repo, cx, &files);
    choose(&browser, cx, file_index(&files, "both.mmd"));
    let shown = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            browser.update(cx, |browser, cx| {
                browser.text_mode = 0;
                browser.prepare_editor(window, cx);
                let body = &browser.body;
                body.reveal_next_focus();
                body.focus("series-file-preview", cx).focus(window, cx);
                cx.notify();
            })
        });
        draw(cx);
        draw(cx);
    };
    let downloads = |cx: &mut VisualTestContext| {
        ["download-lfs-side-0", "download-lfs-side-1"]
            .map(|id| cx.debug_bounds(id).unwrap_or_else(|| panic!("{id}")))
    };
    let kept =
        |rest: &[gpui::Bounds<Pixels>; 2], now: &[gpui::Bounds<Pixels>; 2], device: Pixels| {
            rest.iter()
                .zip(now)
                .all(|(rest, now)| (rest.left() - now.left()).abs() <= device / 2.)
        };
    let narrow = |cx: &mut VisualTestContext| {
        cx.simulate_resize(size(px(461.), px(490.)));
        cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
        cx.update(|window, _| window.set_scale_factor(2.));
    };
    let wide = |cx: &mut VisualTestContext| {
        cx.simulate_resize(size(px(1480.), px(973.)));
        cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
        cx.update(|window, _| window.set_scale_factor(initial));
    };
    shown(cx);
    assert!(
        cx.debug_bounds("lfs-preview-download-explanation")
            .is_some(),
        "at 13 pt in a 1480 × 973 window the sentence leads the line"
    );
    let wide_rest = downloads(cx);
    narrow(cx);
    shown(cx);
    let narrow_rest = downloads(cx);
    assert!(
        (narrow_rest[0].center().y - narrow_rest[1].center().y).abs()
            <= cx.update(|window, _| px(1. / window.scale_factor())),
        "at 18 pt the two share a line: {narrow_rest:?}"
    );
    assert_eq!(
        [0, 1].map(|side| lfs_download::drawn_glyph(true, side)),
        glyphs_with(None)
    );
    let words = "Git LFS could not reach origin: the remote refused the batch request \
                 for this object because its credentials have expired";
    for side in [1, 0] {
        start_download(&host, &browser, cx, narrow_rest[side].center());
        cx.executor().advance_clock(BUSY_LOOK_DELAY);
        shown(cx);
        end_download(&host, &browser, cx, Some(words));
        shown(cx);
        let device = cx.update(|window, _| px(1. / window.scale_factor()));
        let failed = downloads(cx);
        assert!(
            kept(&narrow_rest, &failed, device)
                && cx.debug_bounds("lfs-download-failure").is_none(),
            "side {side} at 18 pt: both Downloads, {failed:?}, keep their places at rest, \
             {narrow_rest:?}, and the words have no room"
        );
        assert_eq!(
            [0, 1].map(|side| lfs_download::drawn_glyph(true, side)),
            glyphs_with(Some(side)),
            "side {side} at 18 pt: the failed Download draws the warning glyph"
        );
        wide(cx);
        shown(cx);
        let device = cx.update(|window, _| px(1. / window.scale_factor()));
        let failure = cx
            .debug_bounds("lfs-download-failure")
            .expect("the words are drawn");
        let failed = downloads(cx);
        assert!(
            kept(&wide_rest, &failed, device) && failure.right() <= failed[0].left() + device / 2.,
            "side {side} at 13 pt: the words, {failure:?}, take the sentence's place, and \
             both Downloads, {failed:?}, keep their places at rest, {wide_rest:?}"
        );
        assert_eq!(
            [0, 1].map(|side| lfs_download::drawn_glyph(true, side)),
            glyphs_with(Some(side)),
            "side {side} at 13 pt: the failed Download draws the warning glyph"
        );
        narrow(cx);
        shown(cx);
    }
    // Pressed again, Download Before… opens its form: the failure clears
    // and the row rests.
    cx.simulate_click(narrow_rest[0].center(), Modifiers::none());
    draw(cx);
    shown(cx);
    assert!(
        browser.read_with(cx, |browser, _| {
            browser.lfs_download.is_none() && browser.asking.is_some()
        }),
        "the press asks for a download again"
    );
    assert_eq!(
        [0, 1].map(|side| lfs_download::drawn_glyph(true, side)),
        glyphs_with(None),
        "once the failure clears, Download Before… draws its pull glyph again"
    );
    cx.update(|window, cx| window.close_dialog(cx));
    wide(cx);
}

/// A lone missing side's failure takes the sentence's place too
/// (decision, 2026-11-10): at 13 pt in a 1480 × 973 window, where the
/// sentence leads Download Before…'s line at rest, a failure's words
/// stand in its place at its width, and the Download keeps the place
/// where it was pressed. At their own width before it, the words moved
/// it 137 px left as the download failed.
#[gpui_kit::test]
async fn a_lone_side_s_failure_keeps_its_download_in_place(cx: &mut gpui_kit::TestAppContext) {
    use draw;
    let (_fixture, repo, files) = missing_before();
    let (host, _root, cx) = window(cx, &repo);
    let browser = reviewing_download(&host, &repo, cx, &files);
    let sentence = cx
        .debug_bounds("lfs-preview-download-explanation")
        .expect("the sentence leads the line");
    let pressed = cx
        .debug_bounds("download-lfs-side-0")
        .expect("Download Before… is offered");
    start_download(&host, &browser, cx, pressed.center());
    cx.executor().advance_clock(BUSY_LOOK_DELAY);
    draw(cx);
    end_download(&host, &browser, cx, Some("Git LFS could not reach origin"));
    draw(cx);
    let device = cx.update(|window, _| px(1. / window.scale_factor()));
    let failure = cx
        .debug_bounds("lfs-download-failure")
        .expect("the words are drawn");
    let button = cx
        .debug_bounds("download-lfs-side-0")
        .expect("Download Before… is back");
    assert!(
        (button.left() - pressed.left()).abs() <= device / 2.
            && (failure.left() - sentence.left()).abs() <= device / 2.
            && (failure.size.width - sentence.size.width).abs() <= device / 2.,
        "the words, {failure:?}, take the sentence's place, {sentence:?}, and Download \
         Before…, {button:?}, keeps where it was pressed, {pressed:?}"
    );
}

/// A failure's mark is the failed Download's own glyph, and every
/// tooltip says what is drawn (decisions, 2026-11-10): with both sides'
/// objects missing and After…'s download failed, at 18 pt in QA's
/// 461 × 490 window at scale 2, where the two share a line without their
/// word and the words have no room, Download After… draws
/// `icons/warning.svg` in place of its pull glyph and its tooltip names it
/// with the failure's whole words; at 13 pt in a 1480 × 973 window the
/// words drawn on that shared line say themselves with the side's name in
/// theirs; at 18 pt in a 461 × 680 window, where the two stack, the words
/// beside Download After… say themselves without the name, as drawn, and
/// Download After…'s tooltip still names it with them. A warning icon of
/// its own once stood after the Downloads, read as the last one's, and
/// the failed Download's tooltip still gave the sentence.
#[gpui_kit::test]
async fn a_failure_s_glyph_and_tooltips_say_what_is_drawn(cx: &mut gpui_kit::TestAppContext) {
    use draw;
    let (_fixture, repo, files) = missing_both();
    let (host, _root, cx) = window(cx, &repo);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let initial = cx.update(|window, _| window.scale_factor());
    cx.simulate_resize(size(px(461.), px(490.)));
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.update(|window, _| window.set_scale_factor(2.));
    let browser = inspecting(&host, &repo, cx, &files);
    choose(&browser, cx, file_index(&files, "both.mmd"));
    let shown = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            browser.update(cx, |browser, cx| {
                browser.text_mode = 0;
                browser.prepare_editor(window, cx);
                let body = &browser.body;
                body.reveal_next_focus();
                body.focus("series-file-preview", cx).focus(window, cx);
                cx.notify();
            })
        });
        draw(cx);
        draw(cx);
    };
    shown(cx);
    let after = cx
        .debug_bounds("download-lfs-side-1")
        .expect("Download After… is offered");
    start_download(&host, &browser, cx, after.center());
    cx.executor().advance_clock(BUSY_LOOK_DELAY);
    shown(cx);
    let words = "Git LFS could not reach origin: the remote refused the batch request \
                 for this object because its credentials have expired";
    end_download(&host, &browser, cx, Some(words));
    shown(cx);
    let failed = format!("Download After… · Failed: {words}");
    let named = format!("After: {words}");
    assert!(
        cx.debug_bounds("lfs-download-failure").is_none(),
        "the words have no room on the shared line"
    );
    assert_eq!(
        [0, 1].map(|side| lfs_download::drawn_glyph(true, side)),
        glyphs_with(Some(1)),
        "Download After… draws the warning glyph"
    );
    assert!(
        hover_shows(cx, "download-lfs-side-1", &failed),
        "on the shared line Download After…'s tooltip names it with the failure"
    );
    cx.simulate_resize(size(px(1480.), px(973.)));
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    cx.update(|window, _| window.set_scale_factor(initial));
    shown(cx);
    assert!(
        hover_shows(cx, "lfs-download-failure", &named)
            && hover_shows(cx, "download-lfs-side-1", &failed),
        "at 13 pt the drawn words and Download After… say the same"
    );
    cx.simulate_resize(size(px(461.), px(680.)));
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.update(|window, _| window.set_scale_factor(2.));
    shown(cx);
    let [before, after] = ["download-lfs-side-0", "download-lfs-side-1"]
        .map(|id| cx.debug_bounds(id).unwrap_or_else(|| panic!("{id}")));
    assert!(
        after.top() >= before.bottom() - px(0.25),
        "the two stack: {before:?}, {after:?}"
    );
    assert_eq!(
        [0, 1].map(|side| lfs_download::drawn_glyph(true, side)),
        glyphs_with(Some(1)),
        "stacked, Download After… draws the warning glyph"
    );
    assert!(
        hover_shows(cx, "lfs-download-failure", words)
            && hover_shows(cx, "download-lfs-side-1", &failed),
        "stacked, the words say themselves as drawn, without the side, and Download \
         After… names itself with them"
    );
    cx.update(|window, _| window.set_scale_factor(initial));
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Neither a press nor a progress update moves Cancel download or the
/// other side's Download (decision, 2026-11-10): with both sides'
/// objects missing, at 18 pt in a 600 × 490 window at scale 2 and at
/// 13 pt in a 1480 × 973 window, Before…'s running form keeps its
/// progress the room the row reserved for it, so Cancel keeps its bounds
/// and After… its place before the press, after it and after a long
/// progress update, the progress ending in an ellipsis with its whole
/// text in its tooltip and accessible name; and on the dialog's footer,
/// while the review shows another file, Cancel keeps its bounds through
/// the same steps. The progress grew into the line's spare room as the
/// press turned it to "Cancelling… Inspect the result before
/// retrying.", pushing Cancel, and After… with it, right.
#[gpui_kit::test]
async fn cancel_and_the_other_download_stand_still_as_the_progress_grows(
    cx: &mut gpui_kit::TestAppContext,
) {
    use draw;
    use written;
    let (_fixture, repo, files) = missing_both_with(&["notes.txt"]);
    let (host, _root, cx) = window(cx, &repo);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let initial = cx.update(|window, _| window.scale_factor());
    let browser = inspecting(&host, &repo, cx, &files);
    let shown = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            browser.update(cx, |browser, cx| {
                browser.text_mode = 0;
                browser.prepare_editor(window, cx);
                let body = &browser.body;
                body.reveal_next_focus();
                body.focus("series-file-preview", cx).focus(window, cx);
                cx.notify();
            })
        });
        draw(cx);
        draw(cx);
    };
    let long = "Receiving objects: 50% (1/2), 1.20 MiB | 3.40 MiB/s, and a long report \
                from Git LFS that runs well past the room the line keeps for it";
    // Cancel's bounds and, in the row, After…'s left edge.
    let placed = |cx: &mut VisualTestContext| {
        (
            cx.debug_bounds("cancel-lfs-download")
                .expect("Cancel download is drawn"),
            cx.debug_bounds("download-lfs-side-1")
                .map(|after| after.left()),
        )
    };
    for (width, height, text, scale) in [(600., 490., 18, 2.), (1480., 973., 13, initial)] {
        let at = format!("{width} × {height} at {text} pt");
        cx.simulate_resize(size(px(width), px(height)));
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.update(|window, _| window.set_scale_factor(scale));
        for footer in [false, true] {
            let at = format!("{at}, {}", if footer { "footer" } else { "row" });
            choose(&browser, cx, file_index(&files, "both.mmd"));
            shown(cx);
            let before = cx
                .debug_bounds("download-lfs-side-0")
                .expect("Download Before… is offered");
            start_download(&host, &browser, cx, before.center());
            if footer {
                choose(&browser, cx, file_index(&files, "notes.txt"));
            }
            cx.executor().advance_clock(BUSY_LOOK_DELAY);
            shown(cx);
            let resting = placed(cx);
            assert_eq!(
                resting.1.is_some(),
                !footer,
                "{at}: After… is drawn beside Before…'s running form in the row only"
            );
            cx.simulate_click(resting.0.center(), Modifiers::none());
            shown(cx);
            assert!(
                host.state.borrow().lfs_cancelling,
                "{at}: the press cancels the write"
            );
            assert_eq!(placed(cx), resting, "{at}: the press moves nothing");
            cx.update(|_, cx| host.set_lfs_progress(Some(long), cx));
            shown(cx);
            let updated = placed(cx);
            let said = written::get("lfs-download-progress")
                .and_then(|node| node.node.label().map(str::to_owned));
            let tooltip = !footer && hover_shows(cx, "lfs-download-progress", long);
            cx.update(|_, cx| host.set_lfs_progress(None, cx));
            assert_eq!(updated, resting, "{at}: a long progress moves nothing");
            if !footer {
                assert_eq!(
                    (said.as_deref(), tooltip),
                    (Some(long), true),
                    "{at}: the progress says its whole text in its accessible name \
                     and its tooltip"
                );
            }
            end_download(&host, &browser, cx, Some("Cancelled"));
        }
    }
    cx.update(|window, _| window.set_scale_factor(initial));
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The footer's progress keeps a room of its own as the row's does
/// (decisions, 2026-11-10 and 2026-11-11): the narrower of what its line
/// leaves beside Cancel download and its name with the first words its
/// progress says once pressed, "Downloading both.mmd's Before object ·
/// Cancelling…", measured once for the download's object. At 13 pt and
/// scale 1 in a 1480 × 973 window the room is that wide, so before any
/// press the blank between the name, all the line says, and Cancel is
/// at most "· Cancelling…" and the line's gap; Cancel stands a gap after
/// the room and keeps its bounds through a long Git LFS progress before
/// any press, the press and "Cancelling…", nothing measured again; once
/// pressed the text draws those words whole, as GPUI cuts the sentence
/// at the text's drawn width, the rest of it cut, whole in its tooltip
/// and accessible name; the text's tooltip shows over its words, never
/// over the blank room after shorter words or the footer past Cancel; a
/// text size changed while it runs measures them again, once. At 18 pt
/// in 600 × 490 and 461 × 490 windows, as before, the room takes what
/// the line leaves and Cancel stands at its end. Taking all the line
/// left, the text drew Cancel at the line's end, far from its words in
/// the wide window, so it read as a pair with Back to repository, and
/// the text's tooltip showed over the blank footer between them; kept
/// for the whole cancelling sentence, the room still stood Cancel far
/// from the name before any press.
#[gpui_kit::test]
async fn the_footer_s_progress_keeps_its_room_with_cancel_beside_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    use draw;
    use lfs_download::FOOTER_MEASURES;
    use written;
    let (_fixture, repo, files) = missing_both_with(&["notes.txt"]);
    let (host, _root, cx) = window(cx, &repo);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let initial = cx.update(|window, _| window.scale_factor());
    let browser = inspecting(&host, &repo, cx, &files);
    let shown = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            browser.update(cx, |browser, cx| {
                browser.text_mode = 0;
                browser.prepare_editor(window, cx);
                let body = &browser.body;
                body.reveal_next_focus();
                body.focus("series-file-preview", cx).focus(window, cx);
                cx.notify();
            })
        });
        draw(cx);
        draw(cx);
    };
    let name = "Downloading both.mmd's Before object";
    let kept = format!("{name} · Cancelling…");
    let cancelling = format!("{name} · {CANCELLING_PROGRESS}");
    // The kept words and what they keep past the name as layout places
    // them, the line's gap and a device pixel.
    let measure = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            let placed = |text: &str| {
                laid_out_text_width(
                    line_widths(&[(text, appearance::ui_text(12.))], window),
                    window,
                )
            };
            (
                placed(&kept),
                placed(" · Cancelling…"),
                window.pixel_snap(window.rem_size() * 0.5),
                px(1. / window.scale_factor()),
            )
        })
    };
    // What GPUI's cut of `text` draws in a text `width` wide, as the
    // progress's text element cuts it.
    let cut = |cx: &mut VisualTestContext, text: &str, width: Pixels| {
        cx.update(|window, _| {
            let style = window.text_style();
            window
                .text_system()
                .line_wrapper(style.font(), appearance::ui_text(12.))
                .truncate_line(
                    SharedString::from(text.to_owned()),
                    width,
                    "…",
                    &[style.to_run(text.len())],
                    gpui::TruncateFrom::End,
                )
                .0
                .to_string()
        })
    };
    let long = "Receiving objects: 50% (1/2), 1.20 MiB | 3.40 MiB/s, and a long report \
                from Git LFS that runs well past the room the line keeps for it";
    let said = format!("{name} · {long}");
    for (width, height, text, scale) in [
        (1480., 973., 13, 1.),
        (600., 490., 18, 2.),
        (461., 490., 18, 2.),
    ] {
        let at = format!("{width} × {height} at {text} pt");
        cx.simulate_resize(size(px(width), px(height)));
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        // After the resize, which sets the test window's scale back.
        cx.update(|window, _| window.set_scale_factor(scale));
        assert_eq!(
            cx.update(|window, _| window.scale_factor()),
            scale,
            "{at}: the window draws at {scale}"
        );
        choose(&browser, cx, file_index(&files, "both.mmd"));
        shown(cx);
        let before = cx
            .debug_bounds("download-lfs-side-0")
            .expect("Download Before… is offered");
        start_download(&host, &browser, cx, before.center());
        choose(&browser, cx, file_index(&files, "notes.txt"));
        cx.executor().advance_clock(BUSY_LOOK_DELAY);
        shown(cx);
        let (reserved, beyond, gap, device) = measure(cx);
        let [line, room, progress, rest] = [
            "series-download-status",
            "lfs-download-progress-room",
            "lfs-download-progress",
            "cancel-lfs-download",
        ]
        .map(|id| {
            cx.debug_bounds(id)
                .unwrap_or_else(|| panic!("{at}: the footer draws {id}"))
        });
        // The room keeps the words, past them by a device pixel at most,
        // where GPUI's cut keeps them whole.
        let keeps = |room: Bounds<Pixels>, reserved: Pixels, device: Pixels| {
            room.size.width >= reserved - device / 2.
                && room.size.width <= reserved + device + device / 2.
        };
        let wide = width > 1000.;
        if wide {
            assert!(
                keeps(room, reserved, device)
                    && (rest.left() - (room.right() + gap)).abs() <= device / 2.
                    && rest.right() < line.right() - device,
                "{at}: the progress's room, {room:?}, keeps {reserved:?}, and Cancel, \
                 {rest:?}, stands a gap after it, short of the line's end, {line:?}"
            );
            // Before any press the line says the name alone: Cancel
            // stands at most "· Cancelling…" and the gap from it, and the
            // device pixel the room may lie past those words.
            assert!(
                rest.left() - progress.right() <= beyond + gap + device,
                "{at}: the blank between the name, {progress:?}, and Cancel, {rest:?}, \
                 is at most {beyond:?} and the gap, {gap:?}"
            );
            // The words before any press, the name alone, are shorter
            // than the room: the text, and its tooltip, take them only,
            // and neither the blank room after them nor the footer past
            // Cancel shows it.
            let between = point((progress.right() + rest.left()) / 2., line.center().y);
            let past = point((rest.right() + line.right()) / 2., line.center().y);
            assert!(
                progress.right() < between.x - px(4.) && line.right() - rest.right() >= px(4.),
                "{at}: the text, {progress:?}, leaves the room, {room:?}, blank before \
                 Cancel, {rest:?}, and the line, {line:?}, has room past Cancel"
            );
            let shows = [between, past].map(|at| tooltip_at(cx, at, name));
            assert_eq!(
                (hover_shows(cx, "lfs-download-progress", name), shows),
                (true, [false, false]),
                "{at}: the text's tooltip says its words over them alone, none over the \
                 blank room after them, {between:?}, or past Cancel, {past:?}"
            );
        } else {
            assert!(
                (rest.right() - line.right()).abs() <= device / 2.
                    && (room.left() - line.left()).abs() <= device / 2.
                    && (rest.left() - (room.right() + gap)).abs() <= device / 2.
                    && room.size.width < reserved,
                "{at}: the progress's room, {room:?}, takes what the line, {line:?}, \
                 leaves beside Cancel, {rest:?}, at its end"
            );
        }
        FOOTER_MEASURES.set(0);
        cx.update(|_, cx| host.set_lfs_progress(Some(long), cx));
        shown(cx);
        let updated = cx.debug_bounds("cancel-lfs-download");
        let named = written::get("lfs-download-progress")
            .and_then(|node| node.node.label().map(str::to_owned));
        // A long progress fills the room, ending in an ellipsis inside
        // it, its tooltip and accessible name saying it whole.
        let filled = cx.debug_bounds("lfs-download-progress");
        let tooltip = hover_shows(cx, "lfs-download-progress", &said);
        cx.update(|_, cx| host.set_lfs_progress(None, cx));
        assert_eq!(
            updated,
            Some(rest),
            "{at}: a long progress before any press moves nothing"
        );
        assert!(
            filled.is_some_and(|filled| {
                filled.left() >= room.left() - device / 2.
                    && filled.right() <= room.right() + device / 2.
            }),
            "{at}: a long progress, {filled:?}, stays inside its room, {room:?}"
        );
        assert_eq!(
            (tooltip, named.as_deref()),
            (true, Some(said.as_str())),
            "{at}: the text's tooltip and accessible name say its words whole"
        );
        cx.simulate_click(rest.center(), Modifiers::none());
        shown(cx);
        if wide {
            // Once pressed, the name with "· Cancelling…" is drawn whole
            // inside the room, as GPUI cuts the sentence at the text's
            // drawn width, the rest of it cut, and the tooltip and the
            // accessible name say it whole.
            let drawn = cx
                .debug_bounds("lfs-download-progress")
                .expect("the progress is drawn");
            let shows = cut(cx, &cancelling, drawn.size.width);
            let named = written::get("lfs-download-progress")
                .and_then(|node| node.node.label().map(str::to_owned));
            assert!(
                drawn.size.width >= reserved - device / 2.
                    && drawn.left() >= room.left() - device / 2.
                    && drawn.right() <= room.right() + device / 2.,
                "{at}: the cancelling text, {drawn:?}, holds {reserved:?} inside its room, \
                 {room:?}"
            );
            assert_eq!(
                (
                    shows.as_str(),
                    hover_shows(cx, "lfs-download-progress", &cancelling),
                    named.as_deref(),
                ),
                (kept.as_str(), true, Some(cancelling.as_str())),
                "{at}: the text draws its name and \"Cancelling…\" whole and cuts the \
                 rest, saying it whole in its tooltip and accessible name"
            );
        }
        // Its tooltip is its name in every form once pressed.
        let pressed =
            CONTROL_TOOLTIPS.with(|tooltips| tooltips.borrow().get("cancel-lfs-download").cloned());
        assert!(
            host.state.borrow().lfs_cancelling
                && pressed.as_deref() == Some("Cancelling download of both.mmd's Before object"),
            "{at}: the press cancels the write: {pressed:?}"
        );
        assert_eq!(
            cx.debug_bounds("cancel-lfs-download"),
            Some(rest),
            "{at}: the press and \"Cancelling…\" move nothing"
        );
        assert_eq!(
            FOOTER_MEASURES.get(),
            0,
            "{at}: the line's kept words are measured once for its object"
        );
        if wide {
            // A text size changed while it runs: the words are measured
            // again, once, and the room follows them; a smaller size, so
            // they stay whole.
            cx.update(|window, cx| appearance::apply_text_sizes(12, 12, window, cx));
            shown(cx);
            shown(cx);
            let (reserved, _, _, device) = measure(cx);
            let room = cx
                .debug_bounds("lfs-download-progress-room")
                .expect("the progress's room");
            assert!(
                FOOTER_MEASURES.get() == 1 && keeps(room, reserved, device),
                "{at}: at 12 pt the words are measured again, once ({}), and the \
                 progress's room, {room:?}, keeps {reserved:?}",
                FOOTER_MEASURES.get()
            );
        }
        end_download(&host, &browser, cx, Some("Cancelled"));
    }
    cx.update(|window, _| window.set_scale_factor(initial));
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Whether Cancel download was pressed is read from the window's write,
/// never from the words its progress then reads: with those words
/// changed, a press still turns the review's Cancel to "Cancelling…",
/// no longer pressable, and the window says it was pressed. It was read
/// from the progress starting "Cancelling", so other words there left it
/// reading "Cancel download" and pressable.
#[gpui_kit::test]
async fn a_pressed_cancel_is_read_from_the_write_not_its_words(cx: &mut gpui_kit::TestAppContext) {
    use written;
    let (_fixture, repo, files) = missing_before();
    let (host, _root, cx) = window(cx, &repo);
    let browser = reviewing_download(&host, &repo, cx, &files);
    let at = cx
        .debug_bounds("download-lfs-side-0")
        .expect("Download Before… is offered")
        .center();
    start_download(&host, &browser, cx, at);
    cx.executor().advance_clock(BUSY_LOOK_DELAY);
    draw(cx);
    let cancel = cx
        .debug_bounds("cancel-lfs-download")
        .expect("Cancel download stands in the row");
    let name = || {
        written::get("cancel-lfs-download").and_then(|node| node.node.label().map(str::to_owned))
    };
    assert_eq!(
        name().as_deref(),
        Some("Cancel download of flow.mmd's Before object"),
        "before the press it is named for what it cancels"
    );
    host.set_lfs_cancelling_words(Some("Stopping the transfer…"));
    cx.simulate_click(cancel.center(), Modifiers::none());
    draw(cx);
    let pressed = (
        COMPACT_LABELS
            .with(|labels| labels.borrow().get("cancel-lfs-download").cloned())
            .map(|label| label.to_string()),
        written::get("cancel-lfs-download").map(|node| node.node.is_disabled()),
        name(),
        (
            host.state.borrow().lfs_cancelling,
            host.state.borrow().lfs_progress.clone(),
        ),
    );
    cx.update(|_, cx| host.set_lfs_progress(None, cx));
    assert_eq!(
        pressed,
        (
            Some("Cancelling…".to_owned()),
            Some(true),
            Some("Cancelling download of flow.mmd's Before object".to_owned()),
            (true, Some("Stopping the transfer…".to_owned())),
        ),
        "pressed, whatever the progress says, Cancel reads Cancelling…, unpressable, and \
         its name says it is cancelling"
    );
    end_download(&host, &browser, cx, Some("Cancelled"));
}

/// Cancel download cancels the window's write only while it is still
/// the download the review asked for, of the object its Cancel names: a
/// click on the review's Cancel delivered before the frame that takes it
/// away, once its download has ended and Compare's or another review's
/// runs, cancels nothing. It cancelled whatever write ran.
#[gpui_kit::test]
async fn a_cancel_left_from_an_ended_download_cancels_no_other(cx: &mut gpui_kit::TestAppContext) {
    use lfs_download::Asker;
    let (_fixture, repo, files) = missing_before();
    let (host, root, cx) = window(cx, &repo);
    let browser = reviewing_download(&host, &repo, cx, &files);
    for other in [Asker::Compare, Asker::Review(root.entity_id())] {
        let at = cx
            .debug_bounds("download-lfs-side-0")
            .expect("Download Before… is offered")
            .center();
        start_download(&host, &browser, cx, at);
        cx.executor().advance_clock(BUSY_LOOK_DELAY);
        draw(cx);
        let cancel = cx
            .debug_bounds("cancel-lfs-download")
            .expect("Cancel download stands in the row");
        // The review's download ends and another starts, and a click
        // lands on its Cancel before a frame takes it away: the update
        // that ends a write draws the next frame as it returns.
        let [down, up] = click_at(cancel.center(), 1);
        cx.update(|window, cx| {
            host.simulate_lfs_download_end(Some("Git LFS could not reach origin"), window, cx);
            host.simulate_lfs_download(other, window, cx);
            window.dispatch_event(down, cx);
            window.dispatch_event(up, cx);
        });
        draw(cx);
        assert!(
            !host.state.borrow().lfs_cancelling,
            "a click on the review's Cancel cancels none of {other:?}'s download"
        );
        // The other download ends, landing the read its end asks for:
        // read before it did, with the reader slow, the row had not
        // come back to offer Download Before….
        end_download(&host, &browser, cx, None);
    }
}

/// On the dialog's footer, where at 18 pt in QA's 461 × 490 window
/// Cancel download gives way to its icon, its tooltip leads with the
/// label the icon stands for, as the header's compact Cancel's does:
/// "Cancel · Cancel download of flow.mmd's Before object", and once
/// pressed its accessible name alone, "Cancelling download of flow.mmd's
/// Before object", which says it is cancelling, once (decision,
/// 2026-11-10). It said only what it cancels, pressed or not, and then
/// "Cancelling… · Cancelling download of …".
#[gpui_kit::test]
async fn the_footer_s_cancel_icon_says_its_label_in_its_tooltip(cx: &mut gpui_kit::TestAppContext) {
    use draw;
    let (_fixture, repo, files) = missing_before_with(&["notes.txt"]);
    let (host, _root, cx) = window(cx, &repo);
    let browser = reviewing_download(&host, &repo, cx, &files);
    let at = cx
        .debug_bounds("download-lfs-side-0")
        .expect("Download Before… is offered")
        .center();
    start_download(&host, &browser, cx, at);
    choose(&browser, cx, file_index(&files, "notes.txt"));
    cx.simulate_resize(size(px(461.), px(490.)));
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.update(|window, _| window.set_scale_factor(2.));
    cx.executor().advance_clock(BUSY_LOOK_DELAY);
    draw(cx);
    draw(cx);
    let said = || {
        (
            written::get("cancel-lfs-download")
                .and_then(|node| node.node.label().map(str::to_owned)),
            COMPACT_LABELS
                .with(|labels| labels.borrow().get("cancel-lfs-download").cloned())
                .map(|label| label.to_string()),
            CONTROL_TOOLTIPS.with(|tooltips| {
                tooltips
                    .borrow()
                    .get(&SharedString::from("cancel-lfs-download"))
                    .cloned()
            }),
        )
    };
    let name = "Cancel download of flow.mmd's Before object";
    assert_eq!(
        said(),
        (
            Some(name.to_owned()),
            Some(String::new()),
            Some(format!("Cancel · {name}"))
        ),
        "the footer's Cancel is its icon, its tooltip leading with its label"
    );
    let cancel = cx
        .debug_bounds("cancel-lfs-download")
        .expect("Cancel download stands on the footer");
    cx.simulate_click(cancel.center(), Modifiers::none());
    draw(cx);
    let name = "Cancelling download of flow.mmd's Before object";
    assert_eq!(
        said(),
        (
            Some(name.to_owned()),
            Some(String::new()),
            Some(name.to_owned())
        ),
        "pressed, its name says it is cancelling, and its tooltip is that name alone"
    );
    end_download(&host, &browser, cx, None);
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The comparison the review shows, by its identity.
/// By its showing, which each read starts: a comparison read again may
/// land at the address the one it replaces was freed from.
fn shown_key(
    browser: &Entity<SeriesBrowser>,
    cx: &mut VisualTestContext,
) -> Option<system_preview::Showing> {
    browser.read_with(cx, |browser, _| {
        browser.content.is_some().then_some(browser.showing)
    })
}

/// Presses the review's Download Before… at `at`, its form giving way
/// to its confirmation, and starts the write that confirmation asks
/// for, for the review.
fn start_download(
    host: &Rc<TestRecoveryHost>,
    browser: &Entity<SeriesBrowser>,
    cx: &mut VisualTestContext,
    at: Point<Pixels>,
) {
    cx.simulate_click(at, Modifiers::none());
    draw(cx);
    cx.update(|window, cx| window.close_dialog(cx));
    let me = lfs_download::Asker::Review(browser.entity_id());
    cx.update(|window, cx| host.simulate_lfs_download(me, window, cx));
    draw(cx);
}

/// Ends the review's download, failing with `failure` or succeeding,
/// and lands any read its end asks for.
fn end_download(
    host: &Rc<TestRecoveryHost>,
    browser: &Entity<SeriesBrowser>,
    cx: &mut VisualTestContext,
    failure: Option<&str>,
) {
    cx.update(|window, cx| host.simulate_lfs_download_end(failure, window, cx));
    browser.read_with(cx, |browser, _| browser.worker.wait_idle());
    draw(cx);
}

/// One caller's start never erases another's outcome (decision,
/// 2026-11-10): where the review's download fails in the same update in
/// which Compare's download, or another review's, starts, the review
/// keeps the failure, its row saying the words beside Download Before…,
/// and reads nothing again, through the other download's run and end.
/// The start cleared the window's record of how the review's download
/// ended before the review read it, so the review took the failure for a
/// success, read its file again, its row giving way to the read, and the
/// failure was lost. Meanwhile the failed Download's warning glyph
/// dims with its button while the other starts and runs, the window's
/// busy look carried over from the review's own write, in the kit's
/// disabled colour as its label is, and at rest once the other ended is
/// the warning colour again (decision, 2026-11-10 night: set on the
/// glyph, the warning colour outlasted the button's disabled look, so
/// the dimmed Download read half enabled); and the failed Download keeps
/// its width at rest, within half a device pixel. The glyph's colour is
/// read from the icon the Download is handed (`lfs_download::noted_glyph`):
/// read from the colour meant for it, a glyph drawn in another passed.
#[gpui_kit::test]
async fn another_caller_s_start_keeps_the_review_s_failure(cx: &mut gpui_kit::TestAppContext) {
    use draw;
    use lfs_download::Asker;
    let (_fixture, repo, files) = missing_before();
    let (host, root, cx) = window(cx, &repo);
    cx.update(|window, cx| appearance::ThemeChoice::Midnight.apply(Some(window), cx));
    let browser = reviewing_download(&host, &repo, cx, &files);
    let words = "Git LFS could not reach origin";
    let (warning, dimmed, device) = cx.update(|window, cx| {
        (
            gpui::Hsla::from(rgb(appearance::labels(cx).warning)),
            gpui_kit::component::Theme::global(cx).disabled_foreground(),
            px(1. / window.scale_factor()),
        )
    });
    assert_ne!(warning, dimmed, "the two colours differ");
    let rest = cx
        .debug_bounds("download-lfs-side-0")
        .expect("Download Before… is offered");
    for other in [Asker::Compare, Asker::Review(root.entity_id())] {
        let at = cx
            .debug_bounds("download-lfs-side-0")
            .expect("Download Before… is offered")
            .center();
        start_download(&host, &browser, cx, at);
        cx.executor().advance_clock(BUSY_LOOK_DELAY);
        draw(cx);
        cx.update(|window, cx| {
            host.simulate_lfs_download_end(Some(words), window, cx);
            host.simulate_lfs_download(other, window, cx);
        });
        let kept = |at: &str, glyph: gpui::Hsla, cx: &mut VisualTestContext| {
            browser.read_with(cx, |browser, _| browser.worker.wait_idle());
            draw(cx);
            assert_eq!(
                (
                    lfs_download::drawn_glyph(true, 0).as_deref(),
                    lfs_download::drawn_glyph_color(true, 0),
                ),
                (Some("icons/warning.svg"), Some(glyph)),
                "{other:?}, {at}: Download Before… draws the warning glyph, dimmed with \
                 it only while it is"
            );
            let failed = cx
                .debug_bounds("download-lfs-side-0")
                .expect("Download Before… is back");
            assert!(
                (failed.size.width - rest.size.width).abs() <= device / 2.,
                "{other:?}, {at}: the failed Download, {failed:?}, keeps its width, {rest:?}"
            );
            let failure = browser.read_with(cx, |browser, _| {
                browser
                    .lfs_download
                    .as_ref()
                    .and_then(|asked| asked.failure.clone())
            });
            assert_eq!(
                failure.as_deref(),
                Some(words),
                "{other:?}, {at}: the review keeps its failure"
            );
            assert!(
                cx.debug_bounds("download-lfs-side-0").is_some()
                    && cx.debug_bounds("lfs-download-failure").is_some()
                    && cx.debug_bounds("series-preview-reading").is_none(),
                "{other:?}, {at}: the row says it beside Download Before…, and nothing is \
                 read again"
            );
        };
        kept("as the other starts", dimmed, cx);
        cx.executor().advance_clock(BUSY_LOOK_DELAY);
        kept("as the other runs", dimmed, cx);
        cx.update(|window, cx| host.simulate_lfs_download_end(None, window, cx));
        cx.run_until_parked();
        kept("once the other ended", warning, cx);
    }
}

/// A press the window refuses while the review's download runs, as in
/// its busy delay, where the Download still stands, records nothing, so
/// the download's end still reads the file again: the press once
/// recorded a fresh request over the one in flight, whose end then read
/// nothing.
#[gpui_kit::test]
async fn a_refused_press_keeps_the_download_in_flight(cx: &mut gpui_kit::TestAppContext) {
    let (_fixture, repo, files) = missing_before();
    let (host, _root, cx) = window(cx, &repo);
    let browser = reviewing_download(&host, &repo, cx, &files);
    let at = cx
        .debug_bounds("download-lfs-side-0")
        .expect("Download Before… is offered")
        .center();
    start_download(&host, &browser, cx, at);
    let forms = host.state.borrow().opened_lfs_downloads.len();
    cx.simulate_click(at, Modifiers::none());
    draw(cx);
    assert_eq!(
        host.state.borrow().opened_lfs_downloads.len(),
        forms,
        "the window refuses a press while the download runs"
    );
    let before = shown_key(&browser, cx);
    end_download(&host, &browser, cx, None);
    assert!(
        shown_key(&browser, cx).is_some() && shown_key(&browser, cx) != before,
        "the download's end reads the file again"
    );
}

/// The download's end reads its file again only while the review shows
/// that file of the commit it was asked from: after Back and another
/// commit, whose list has a file at the same place, the end reads
/// nothing and moves no focus. Matched by its place in the list alone,
/// it read the other commit's file.
#[gpui_kit::test]
async fn a_late_download_end_reads_only_the_file_it_was_asked_from(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (_fixture, repo, files) = missing_before();
    let (host, _root, cx) = window(cx, &repo);
    let browser = reviewing_download(&host, &repo, cx, &files);
    browser.update(cx, |browser, _| browser.inspected = Some("asked".into()));
    draw(cx);
    let at = cx
        .debug_bounds("download-lfs-side-0")
        .expect("Download Before… is offered")
        .center();
    start_download(&host, &browser, cx, at);
    cx.update(|window, cx| browser.update(cx, |browser, cx| browser.back(window, cx)));
    draw(cx);
    browser.update(cx, |browser, cx| {
        browser.inspecting = true;
        browser.inspected = Some("another".into());
        browser.files = files.clone();
        cx.notify();
    });
    choose(&browser, cx, file_index(&files, "flow.mmd"));
    let focused = cx.update(|window, cx| window.focused(cx));
    let before = shown_key(&browser, cx);
    end_download(&host, &browser, cx, None);
    assert_eq!(
        shown_key(&browser, cx),
        before,
        "another commit's file at the same place is not read again"
    );
    assert_eq!(
        cx.update(|window, cx| window.focused(cx)),
        focused,
        "and focus stays"
    );
}

/// Whether the review's preview holds focus.
fn preview_focused(browser: &Entity<SeriesBrowser>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| {
        browser.update(cx, |browser, cx| {
            browser
                .body
                .focus("series-file-preview", cx)
                .is_focused(window)
        })
    })
}

/// Focus moves onto Cancel download only where the review draws it:
/// every file's row tracks the same handles, so after Back and another
/// commit, whose file's Download held focus as the download asked from
/// the first looked busy, focus moved onto a Cancel no row drew. Its
/// success there reads nothing and moves no focus, said only where its
/// line stood, on the dialog's footer.
#[gpui_kit::test]
async fn focus_moves_only_onto_a_cancel_the_review_draws(cx: &mut gpui_kit::TestAppContext) {
    let (_fixture, repo, files) = missing_before();
    let (host, _root, cx) = window(cx, &repo);
    let browser = reviewing_download(&host, &repo, cx, &files);
    browser.update(cx, |browser, _| browser.inspected = Some("asked".into()));
    draw(cx);
    let at = cx
        .debug_bounds("download-lfs-side-0")
        .expect("Download Before… is offered")
        .center();
    start_download(&host, &browser, cx, at);
    cx.update(|window, cx| browser.update(cx, |browser, cx| browser.back(window, cx)));
    draw(cx);
    browser.update(cx, |browser, cx| {
        browser.inspecting = true;
        browser.inspected = Some("another".into());
        browser.files = files.clone();
        cx.notify();
    });
    choose(&browser, cx, file_index(&files, "flow.mmd"));
    cx.update(|window, cx| browser.read(cx).download_focus[0].clone().focus(window, cx));
    draw(cx);
    cx.executor().advance_clock(BUSY_LOOK_DELAY);
    draw(cx);
    cx.update(|window, _| window.refresh());
    draw(cx);
    assert!(
        cx.debug_bounds("download-lfs-side-0").is_some()
            && holds_focus(&browser, cx, |browser| &browser.download_focus[0])
            && !holds_focus(&browser, cx, |browser| &browser.download_cancel),
        "focus stays on the other commit's Download, which is drawn"
    );
    end_download(&host, &browser, cx, None);
    assert!(
        holds_focus(&browser, cx, |browser| &browser.download_focus[0]),
        "the success elsewhere moves no focus"
    );
    assert_eq!(
        announced(cx).map(|(_, said)| said),
        Some("Downloaded flow.mmd's Before object".to_owned()),
        "and is said where its line stood, naming the file it read nothing of"
    );
}

/// A success moves focus from the side's Download or Cancel, which the
/// read again takes away, to the preview, also where the write ends
/// inside the busy delay with the Download still drawn and focused, and
/// says once, politely, what it downloaded: the window's notice says
/// it under the review, hidden from assistive technology while the
/// review is open. A quick success left focus on the vanished Download.
#[gpui_kit::test]
async fn a_quick_success_moves_focus_to_the_preview_and_says_so(cx: &mut gpui_kit::TestAppContext) {
    let (_fixture, repo, files) = missing_before();
    let (host, _root, cx) = window(cx, &repo);
    let browser = reviewing_download(&host, &repo, cx, &files);
    let at = cx
        .debug_bounds("download-lfs-side-0")
        .expect("Download Before… is offered")
        .center();
    start_download(&host, &browser, cx, at);
    cx.update(|window, cx| browser.read(cx).download_focus[0].clone().focus(window, cx));
    draw(cx);
    assert!(
        cx.debug_bounds("lfs-download-progress").is_none(),
        "inside the busy delay the Download still stands"
    );
    end_download(&host, &browser, cx, None);
    assert!(
        preview_focused(&browser, cx),
        "focus moves from the Download the read again takes away to the preview"
    );
    let (_, announced) = announced(cx).expect("the success is announced");
    assert_eq!(
        announced, "Downloaded flow.mmd's Before object",
        "once, politely"
    );
}

/// Starts the review's download of `flow.mmd`'s Before object from its
/// Download, focused, and lets its write look busy, Cancel download
/// taking focus in the row.
fn running_with_cancel_focused(
    host: &Rc<TestRecoveryHost>,
    browser: &Entity<SeriesBrowser>,
    cx: &mut VisualTestContext,
) {
    let at = cx
        .debug_bounds("download-lfs-side-0")
        .expect("Download Before… is offered")
        .center();
    start_download(host, browser, cx, at);
    cx.update(|window, cx| browser.read(cx).download_focus[0].clone().focus(window, cx));
    cx.executor().advance_clock(BUSY_LOOK_DELAY);
    draw(cx);
    cx.update(|window, _| window.refresh());
    draw(cx);
    assert!(
        cx.debug_bounds("lfs-download-progress").is_some()
            && holds_focus(browser, cx, |browser| &browser.download_cancel),
        "the progress stands in the row, Cancel download focused"
    );
}

/// The download stays in view while the review shows another file: the
/// dialog's footer says the progress and offers Cancel download, focus
/// on Cancel staying on it as it moves there. A failure that lands
/// meanwhile is announced at once, naming what failed, focus going from
/// the vanished Cancel to Back to series, never the window's root, and
/// kept: the footer says it in its warning words, "Couldn't download
/// flow.mmd's Before object: …", until the person comes back to the
/// file, where the row says it, and only leaving that file again drops
/// it. The line vanished, nothing on screen said the download failed,
/// and the alert said the words alone. The review covers the operation bar, so it said
/// nothing of a download that ran for a file it no longer showed, and
/// the failure that landed meanwhile was dropped unsaid.
#[gpui_kit::test]
async fn the_review_keeps_its_download_in_view_while_it_shows_another_file(
    cx: &mut gpui_kit::TestAppContext,
) {
    use written;
    let (_fixture, repo, files) = missing_before_with(&["notes.txt"]);
    let (host, _root, cx) = window(cx, &repo);
    let browser = reviewing_download(&host, &repo, cx, &files);
    running_with_cancel_focused(&host, &browser, cx);
    assert!(
        cx.debug_bounds("series-download-status").is_none(),
        "the row says it while the review shows its file"
    );
    choose(&browser, cx, file_index(&files, "notes.txt"));
    let status = cx
        .debug_bounds("series-download-status")
        .expect("the dialog's footer says the download");
    let progress = cx
        .debug_bounds("lfs-download-progress")
        .expect("its progress");
    let cancel = cx
        .debug_bounds("cancel-lfs-download")
        .expect("and its Cancel download");
    let [body, close] = ["rewrite-review-body", "close-series-review"]
        .map(|id| cx.debug_bounds(id).unwrap_or_else(|| panic!("{id}")));
    assert!(
        cx.debug_bounds("download-lfs-side-0").is_none()
            && status.contains(&progress.center())
            && status.contains(&cancel.center())
            && status.top() >= body.bottom()
            && cancel.right() <= close.left()
            && (cancel.center().y - close.center().y).abs() <= px(0.5),
        "the progress, {progress:?}, and Cancel, {cancel:?}, stand on the footer, \
         {status:?}, below the body, {body:?}, beside {close:?}"
    );
    assert!(
        holds_focus(&browser, cx, |browser| &browser.download_cancel),
        "focus stays on Cancel download where it moved"
    );
    let words = "Git LFS could not reach origin";
    end_download(&host, &browser, cx, Some(words));
    let failed = format!("Couldn't download flow.mmd's Before object: {words}");
    let footer = |cx: &mut VisualTestContext| {
        cx.debug_bounds("series-download-failure")?;
        written::get("series-download-failure")
            .and_then(|node| node.node.value().map(str::to_owned))
    };
    assert!(
        cx.debug_bounds("cancel-lfs-download").is_none()
            && footer(cx).as_deref() == Some(failed.as_str()),
        "the download's end takes Cancel away, the footer saying what failed"
    );
    let alert = alerted(cx).expect("the failure is announced");
    assert_eq!(alert.1, failed, "at once, naming what failed");
    assert!(
        holds_focus(&browser, cx, |browser| &browser.back),
        "focus goes from the vanished Cancel to Back to series"
    );
    let said = |cx: &mut VisualTestContext| {
        cx.debug_bounds("lfs-download-failure")?;
        written::get("lfs-download-failure").and_then(|node| node.node.value().map(str::to_owned))
    };
    choose(&browser, cx, file_index(&files, "flow.mmd"));
    assert_eq!(
        (said(cx).as_deref(), footer(cx)),
        (Some(words), None),
        "back on its file, the row says the failure kept for it, the footer no more"
    );
    assert_eq!(
        alerted(cx),
        Some(alert),
        "and it is announced once, as it landed"
    );
    choose(&browser, cx, file_index(&files, "notes.txt"));
    choose(&browser, cx, file_index(&files, "flow.mmd"));
    assert!(
        said(cx).is_none() && cx.debug_bounds("download-lfs-side-0").is_some(),
        "once said, leaving the file drops it"
    );
}

/// Back on its file while its download runs, the person's file read
/// again keeps the line on the dialog's footer away, as the row will say
/// the download once the read lands, so the line does not come and go;
/// but a read that ends without a preview, failed or interrupted,
/// leaves no row to say it, so the footer says the progress and offers
/// Cancel download again, focus on Cancel coming back with it. Counted
/// as the row's whenever the file had no preview, the download's
/// progress and Cancel were drawn nowhere after such a read.
#[gpui_kit::test]
async fn a_read_that_fails_on_return_leaves_the_download_on_the_footer(
    cx: &mut gpui_kit::TestAppContext,
) {
    use draw;
    let (_fixture, repo, files) = missing_before_with(&["notes.txt"]);
    let (host, _root, cx) = window(cx, &repo);
    let browser = reviewing_download(&host, &repo, cx, &files);
    running_with_cancel_focused(&host, &browser, cx);
    choose(&browser, cx, file_index(&files, "notes.txt"));
    cx.debug_bounds("series-download-status")
        .expect("the dialog's footer says the download");
    // Back on its file, whose read waits behind a slower one.
    let held = browser.read_with(cx, |browser, _| browser.worker.hold());
    let flow = file_index(&files, "flow.mmd");
    cx.update(|window, cx| browser.update(cx, |browser, cx| browser.file(flow, window, cx)));
    draw(cx);
    assert!(
        cx.debug_bounds("series-download-status").is_none()
            && cx.debug_bounds("lfs-download-progress").is_none(),
        "while its file is read again, the line stays away for the row"
    );
    // The read is dropped unanswered, as an interrupted one is.
    browser.read_with(cx, |browser, _| browser.worker.cancel());
    drop(held);
    browser.read_with(cx, |browser, _| browser.worker.wait_idle());
    draw(cx);
    assert!(
        browser.read_with(cx, |browser, _| browser.content.is_none()
            && !browser.reading_preview()
            && browser.preview_error.is_some()),
        "the read ended without a preview"
    );
    let status = cx
        .debug_bounds("series-download-status")
        .expect("the dialog's footer says the download again");
    let [progress, cancel] = ["lfs-download-progress", "cancel-lfs-download"]
        .map(|id| cx.debug_bounds(id).unwrap_or_else(|| panic!("{id}")));
    assert!(
        status.contains(&progress.center())
            && status.contains(&cancel.center())
            && cx.debug_bounds("download-lfs-side-0").is_none(),
        "its progress, {progress:?}, and Cancel, {cancel:?}, stand on the footer, {status:?}"
    );
    assert!(
        holds_focus(&browser, cx, |browser| &browser.download_cancel),
        "focus on Cancel download comes back with it"
    );
    end_download(&host, &browser, cx, None);
}

/// A failure kept for its file while the review shows another stays
/// kept as the person opens another file's download form and cancels
/// it, the footer still saying it: only a download that starts takes
/// its place, and then its file's row is at rest. Recorded as the form
/// merely opened, the other file's request took the failure's place,
/// so the footer stopped saying it and, back on its file, the person
/// never learnt that its download had failed.
#[gpui_kit::test]
async fn another_file_s_form_keeps_the_failure_until_its_download_starts(
    cx: &mut gpui_kit::TestAppContext,
) {
    use draw;
    use written;
    let (_fixture, repo, files) = missing_before_of(&["flow.mmd", "second.mmd"], &[]);
    let (host, _root, cx) = window(cx, &repo);
    let browser = reviewing_download(&host, &repo, cx, &files);
    running_with_cancel_focused(&host, &browser, cx);
    choose(&browser, cx, file_index(&files, "second.mmd"));
    let words = "Git LFS could not reach origin";
    end_download(&host, &browser, cx, Some(words));
    let failed = format!("Couldn't download flow.mmd's Before object: {words}");
    let footer = |cx: &mut VisualTestContext| {
        cx.debug_bounds("series-download-failure")?;
        written::get("series-download-failure")
            .and_then(|node| node.node.value().map(str::to_owned))
    };
    assert_eq!(
        footer(cx).as_deref(),
        Some(failed.as_str()),
        "the footer keeps the failure while the review shows another file"
    );
    // second.mmd's Download Before… opens its form, which is cancelled.
    let at = cx
        .debug_bounds("download-lfs-side-0")
        .expect("second.mmd offers Download Before…")
        .center();
    let forms = host.state.borrow().opened_lfs_downloads.len();
    cx.simulate_click(at, Modifiers::none());
    draw(cx);
    assert_eq!(
        host.state.borrow().opened_lfs_downloads.len(),
        forms + 1,
        "its form opens"
    );
    cx.update(|window, cx| window.close_dialog(cx));
    draw(cx);
    assert_eq!(
        footer(cx).as_deref(),
        Some(failed.as_str()),
        "a form opened and cancelled leaves the failure kept"
    );
    // Pressed again, its write starts, which takes the failure's place.
    start_download(&host, &browser, cx, at);
    cx.executor().advance_clock(BUSY_LOOK_DELAY);
    draw(cx);
    assert!(
        footer(cx).is_none() && cx.debug_bounds("lfs-download-progress").is_some(),
        "a download that starts replaces the failure, its row saying its progress"
    );
    choose(&browser, cx, file_index(&files, "flow.mmd"));
    assert!(
        cx.debug_bounds("lfs-download-failure").is_none()
            && cx.debug_bounds("download-lfs-side-0").is_some()
            && cx.debug_bounds("series-download-status").is_some(),
        "back on flow.mmd, its row is at rest"
    );
    assert_eq!(
        written::get("series-download-line")
            .and_then(|node| node.node.label().map(str::to_owned))
            .as_deref(),
        Some("Downloading second.mmd's Before object"),
        "and the footer says the download that runs"
    );
    end_download(&host, &browser, cx, None);
}

/// A download ended by the person's own Cancel is no failure (decided
/// 2026-11-10: feedback in place, and a person's own Cancel is not an
/// error). Where the row draws it, the row comes back at rest, its
/// Download Before… where it was pressed, with focus and its pull
/// glyph, and no words beside it; where the review shows another file,
/// the line on the dialog's footer says "Cancelled download of
/// flow.mmd's Before object" for 1.5 s in the normal text colour, never
/// the warning colour, focus going from the vanished Cancel to Back to
/// series; either way it is announced once, politely, never as an
/// alert, and nothing is kept for the person's return. Reported as a
/// failure, its warning words interrupted as an alert and, away from
/// the file, stayed on the footer until the person returned to it.
#[gpui_kit::test]
async fn a_download_the_person_cancels_ends_as_no_failure(cx: &mut gpui_kit::TestAppContext) {
    use draw;
    use written;
    use {alerted, announced, click};
    let (_fixture, repo, files) = missing_before_with(&["notes.txt"]);
    let (host, _root, cx) = window(cx, &repo);
    cx.update(|window, cx| appearance::ThemeChoice::Midnight.apply(Some(window), cx));
    let browser = reviewing_download(&host, &repo, cx, &files);
    let said = "Cancelled download of flow.mmd's Before object";
    // Cancelled in the row, where Cancel download holds focus.
    running_with_cancel_focused(&host, &browser, cx);
    click(cx, "cancel-lfs-download");
    draw(cx);
    assert!(
        host.state.borrow().lfs_cancelling,
        "Cancel download cancels the window's write"
    );
    let alert = alerted(cx);
    end_download(&host, &browser, cx, Some("Git LFS was stopped"));
    assert!(
        cx.debug_bounds("lfs-download-failure").is_none()
            && cx.debug_bounds("download-lfs-side-0").is_some()
            && lfs_download::drawn_glyph(true, 0).as_deref() != Some("icons/warning.svg")
            && cx.debug_bounds("series-download-status").is_none(),
        "the row comes back at rest, nothing beside its Download"
    );
    assert!(
        holds_focus(&browser, cx, |browser| &browser.download_focus[0]),
        "focus goes from the vanished Cancel to the Download back where it was pressed"
    );
    assert_eq!(alerted(cx), alert, "never as an alert");
    assert_eq!(
        announced(cx).map(|(_, said)| said).as_deref(),
        Some(said),
        "said once, politely"
    );
    wait(cx, copy_feedback::RESTORE_AFTER);
    draw(cx);
    // Cancelled on the dialog's footer, the review showing another file.
    running_with_cancel_focused(&host, &browser, cx);
    choose(&browser, cx, file_index(&files, "notes.txt"));
    click(cx, "cancel-lfs-download");
    draw(cx);
    let alert = alerted(cx);
    end_download(&host, &browser, cx, Some("Git LFS was stopped"));
    let footer = |cx: &mut VisualTestContext| {
        cx.debug_bounds("series-download-cancelled")?;
        written::get("series-download-cancelled")
            .and_then(|node| node.node.value().map(str::to_owned))
    };
    assert!(
        footer(cx).as_deref() == Some(said)
            && cx.debug_bounds("series-download-failure").is_none()
            && cx.debug_bounds("cancel-lfs-download").is_none(),
        "the footer says the download was cancelled where its line stood"
    );
    let (warning, normal) = cx.update(|_, cx| {
        (
            gpui::Hsla::from(rgb(appearance::labels(cx).warning)),
            gpui_kit::component::Theme::global(cx).foreground,
        )
    });
    assert_ne!(warning, normal, "the two colours differ");
    assert_eq!(
        ENDED_LINE_COLOR.get(),
        Some(normal),
        "in the normal text colour"
    );
    assert!(
        holds_focus(&browser, cx, |browser| &browser.back),
        "focus goes from the vanished Cancel to Back to series"
    );
    assert_eq!(alerted(cx), alert, "never as an alert");
    assert_eq!(
        announced(cx).map(|(_, said)| said).as_deref(),
        Some(said),
        "said once, politely"
    );
    wait(cx, copy_feedback::RESTORE_AFTER);
    draw(cx);
    assert!(
        footer(cx).is_none() && cx.debug_bounds("series-download-status").is_none(),
        "for 1.5 s"
    );
    choose(&browser, cx, file_index(&files, "flow.mmd"));
    assert!(
        cx.debug_bounds("lfs-download-failure").is_none()
            && cx.debug_bounds("download-lfs-side-0").is_some(),
        "nothing is kept for the person's return: the row is at rest"
    );
}

/// While the review shows another file, its download's line stands on
/// the leading side of the dialog's footer, beside Back to repository,
/// never in the scrolling body: at 18 pt in QA's 461 × 490 window at
/// scale 2, with the body scrolled to its end, the line and its Cancel
/// are whole inside the dialog and the window, and nothing in the body
/// moves as the line comes with the download's busy look and goes as it
/// ends. At the top of the body, the line scrolled away with it,
/// overflowed a body the series list's rows do not count, and moved
/// the content by about 50 px as it came and went. It names what
/// downloads, "Downloading flow.mmd's Before object", as its group's
/// name too, and its Cancel what it cancels: it said "Download object".
#[gpui_kit::test]
async fn the_review_s_download_line_stands_on_its_footer(cx: &mut gpui_kit::TestAppContext) {
    use draw;
    use written;
    let (_fixture, repo, files) = missing_before_with(&["notes.txt"]);
    let (host, _root, cx) = window(cx, &repo);
    let browser = reviewing_download(&host, &repo, cx, &files);
    let at = cx
        .debug_bounds("download-lfs-side-0")
        .expect("Download Before… is offered")
        .center();
    start_download(&host, &browser, cx, at);
    choose(&browser, cx, file_index(&files, "notes.txt"));
    cx.simulate_resize(size(px(461.), px(490.)));
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.update(|window, _| window.set_scale_factor(2.));
    draw(cx);
    draw(cx);
    let placed = |cx: &mut VisualTestContext| {
        ["back-rewrite-series", "series-files", "series-file-preview"]
            .map(|id| cx.debug_bounds(id).unwrap_or_else(|| panic!("{id}")))
    };
    let resting = placed(cx);
    assert!(
        cx.debug_bounds("series-download-status").is_none(),
        "through the busy delay no line stands"
    );
    cx.executor().advance_clock(BUSY_LOOK_DELAY);
    draw(cx);
    draw(cx);
    cx.debug_bounds("series-download-status")
        .expect("the line stands as the write looks busy");
    assert_eq!(
        placed(cx),
        resting,
        "the line coming moves nothing in the body"
    );
    // The body scrolled to its end, past the file list.
    cx.update(|_, cx| {
        let scroll = browser.read(cx).body.scroll().clone();
        scroll.set_offset(point(px(0.), -scroll.max_offset().y));
    });
    draw(cx);
    draw(cx);
    let frame = dialog_frame(cx);
    let window = Bounds::new(point(px(0.), px(0.)), size(px(461.), px(490.)));
    let [status, progress, cancel, close] = [
        "series-download-status",
        "lfs-download-progress",
        "cancel-lfs-download",
        "close-series-review",
    ]
    .map(|id| cx.debug_bounds(id).unwrap_or_else(|| panic!("{id}")));
    let inside = |part: Bounds<Pixels>, outer: Bounds<Pixels>| {
        part.left() >= outer.left()
            && part.right() <= outer.right()
            && part.top() >= outer.top()
            && part.bottom() <= outer.bottom()
    };
    assert!(
        progress.size.width > Pixels::ZERO
            && progress.right() <= cancel.left()
            && cancel.right() <= close.left()
            && inside(cancel, status)
            && inside(status, frame)
            && inside(frame, window),
        "the line's progress, {progress:?}, and Cancel, {cancel:?}, stand whole on the \
         footer, {status:?}, before {close:?}, inside the dialog, {frame:?}, and the window"
    );
    let said = |id: &str| written::get(id).and_then(|node| node.node.label().map(str::to_owned));
    assert_eq!(
        [
            said("series-download-line"),
            said("lfs-download-progress"),
            said("cancel-lfs-download"),
        ],
        [
            "Downloading flow.mmd's Before object",
            "Downloading flow.mmd's Before object",
            "Cancel download of flow.mmd's Before object",
        ]
        .map(|said| Some(said.to_owned())),
        "the line, its text and its Cancel name what downloads"
    );
    cx.update(|_, cx| {
        browser
            .read(cx)
            .body
            .scroll()
            .set_offset(point(px(0.), px(0.)));
    });
    draw(cx);
    end_download(&host, &browser, cx, None);
    draw(cx);
    assert!(
        cx.debug_bounds("series-download-status").is_none(),
        "the line goes as the download ends"
    );
    assert_eq!(
        placed(cx),
        resting,
        "and its going moves nothing in the body"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A download that ends while the review shows the series, Back to
/// series having left the commit, with Cancel download on the dialog's
/// footer focused, moves focus from the vanished Cancel to the series
/// list, never the window's root, and reads nothing. Its success is said
/// where the line stood: "Downloaded flow.mmd's Before object" with a
/// check for 1.5 s, announced once, politely. The line vanished and
/// nothing said the download had succeeded.
#[gpui_kit::test]
async fn a_download_ending_over_the_series_moves_focus_to_the_list(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (_fixture, repo, files) = missing_before();
    let (host, _root, cx) = window(cx, &repo);
    let browser = reviewing_download(&host, &repo, cx, &files);
    running_with_cancel_focused(&host, &browser, cx);
    cx.update(|window, cx| browser.update(cx, |browser, cx| browser.back(window, cx)));
    draw(cx);
    cx.debug_bounds("series-download-status")
        .expect("the dialog's footer says the download over the series");
    cx.update(|window, cx| browser.read(cx).download_cancel.clone().focus(window, cx));
    draw(cx);
    let before = shown_key(&browser, cx);
    end_download(&host, &browser, cx, None);
    assert!(
        cx.debug_bounds("cancel-lfs-download").is_none()
            && holds_focus(&browser, cx, |browser| &browser.focus),
        "focus goes from the vanished Cancel to the series list"
    );
    assert_eq!(shown_key(&browser, cx), before, "and nothing is read again");
    let done = "Downloaded flow.mmd's Before object";
    let said = |cx: &mut VisualTestContext| {
        cx.debug_bounds("series-download-done")?;
        written::get("series-download-done").and_then(|node| node.node.value().map(str::to_owned))
    };
    assert_eq!(
        said(cx).as_deref(),
        Some(done),
        "the footer says the success"
    );
    assert_eq!(
        announced(cx).map(|(_, said)| said),
        Some(done.to_owned()),
        "once, politely"
    );
    wait(cx, copy_feedback::RESTORE_AFTER);
    draw(cx);
    assert!(
        said(cx).is_none()
            && cx.debug_bounds("series-download-status").is_none()
            && announced(cx).is_none(),
        "for 1.5 s"
    );
}

/// A press acts only while the review is current, as Publish does: the
/// form takes the window's repository, so once the window had moved
/// on, to Settings here, a press opened a form for whatever it showed.
#[gpui_kit::test]
async fn a_press_after_the_window_moves_on_opens_no_form(cx: &mut gpui_kit::TestAppContext) {
    let (_fixture, repo, files) = missing_before();
    let (host, _root, cx) = window(cx, &repo);
    let _browser = reviewing_download(&host, &repo, cx, &files);
    host.set_repository(None);
    draw(cx);
    let at = cx
        .debug_bounds("download-lfs-side-0")
        .expect("the review still draws Download Before…")
        .center();
    let forms = host.state.borrow().opened_lfs_downloads.len();
    cx.simulate_click(at, Modifiers::none());
    draw(cx);
    assert_eq!(
        host.state.borrow().opened_lfs_downloads.len(),
        forms,
        "a review the window moved on from opens no form"
    );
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

/// Whether the pointer resting at `at` shows the progress's tooltip
/// saying `text`; the pointer then leaves the window until it has gone.
fn tooltip_at(cx: &mut VisualTestContext, at: Point<Pixels>, text: &str) -> bool {
    use draw;
    const SHOW_DELAY: std::time::Duration = std::time::Duration::from_millis(600);
    cx.simulate_mouse_move(point(px(-1.), px(-1.)), None, Modifiers::default());
    draw(cx);
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.executor().advance_clock(SHOW_DELAY);
    draw(cx);
    let shown = cx
        .debug_bounds(format!("lfs-download-progress/tooltip/{text}").leak())
        .is_some();
    cx.simulate_mouse_move(point(px(-1.), px(-1.)), None, Modifiers::default());
    cx.executor().advance_clock(SHOW_DELAY);
    draw(cx);
    shown
}
