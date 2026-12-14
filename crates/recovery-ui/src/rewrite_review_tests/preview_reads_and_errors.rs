use super::*;
use ::core::prelude::v1::test;

/// A failed read of an inspected commit's changed files is said in the
/// file box whose read failed, in view without scrolling, at 13 pt in a
/// 1,480 × 973 window and at 18 pt in a 461 × 490 half tile: its title
/// and message inside the box and the body's view, the box and the
/// preview where the read left them, its message wrapped rather than cut
/// and announced at once, the preview's box not claiming the commit has
/// no files, and Back finding the series list and its actions where
/// they were. Drawn at the body's end, the failure lay below the view,
/// and the preview's box said the commit changed no files.
#[gpui_kit::test]
async fn a_failed_changed_file_read_is_said_in_the_file_box(cx: &mut gpui_kit::TestAppContext) {
    use draw;
    let (_fixture, _host, review, cx) = rewritten_review(
        cx,
        &[&[
            "commit",
            "--quiet",
            "--amend",
            "-m",
            "fixture notes 2, reworded",
        ]],
    )
    .await;
    // The rewritten side names commits Git cannot find, so the real read
    // fails on the worker.
    cx.update(|_, cx| {
        review.update(cx, |review, _| {
            let mut broken = (**review.review.as_ref().expect("a series")).clone();
            for commit in &mut broken.rewritten {
                commit.commit.oid = "1".repeat(40);
            }
            review.review = Some(Arc::new(broken));
        })
    });
    let bounds = |cx: &mut VisualTestContext, id: &'static str| {
        cx.debug_bounds(id)
            .unwrap_or_else(|| panic!("{id} is drawn"))
    };
    for (text, width, height) in [(13, 1480., 973.), (18, 461., 490.)] {
        let at = format!("{text} pt in {width} × {height}");
        size_to(cx, text, width, height);
        let series = [bounds(cx, "series-focus-list"), bounds(cx, "reload-series")];
        cx.update(|window, cx| review.update(cx, |review, cx| review.inspect(false, window, cx)));
        // Asked and drawn in one frame, before the worker's reply lands.
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        let boxes = |cx: &mut VisualTestContext| {
            ["series-files", "series-file-preview"].map(|id| bounds(cx, id))
        };
        let reading = boxes(cx);
        review.read_with(cx, |review, _| review.worker.wait_idle());
        draw(cx);
        let error = review
            .read_with(cx, |review, _| review.files_error.clone())
            .unwrap_or_else(|| panic!("{at}: the read fails"));
        let [files, preview] = boxes(cx);
        assert_eq!(files.origin, reading[0].origin, "{at}: the box stays put");
        assert!(
            files.size.height >= reading[0].size.height
                && files.size.height <= px(FILES_FAILURE_MOST),
            "{at}: the box keeps its resting height or grows within its bound: {files:?}"
        );
        if text == 18 {
            assert!(
                files.size.height > reading[0].size.height,
                "{at}: the failure's three wrapped lines grow the box: {files:?}"
            );
        }
        assert!(
            ((preview.top() - reading[1].top()) - (files.size.height - reading[0].size.height))
                .abs()
                <= px(1.),
            "{at}: only the box's growth moves the preview: {preview:?} from {:?}",
            reading[1]
        );
        assert_eq!(
            empty_state::shown("series-files-failed").as_deref(),
            Some(error.as_str()),
            "{at}: the box says the read's error"
        );
        let body = bounds(cx, "rewrite-review-body");
        for id in ["series-files-failed-title", "series-files-failed-line"] {
            let drawn = bounds(cx, id);
            assert!(
                lies_in(drawn, files) && lies_in(drawn, body),
                "{at}: {id} at {drawn:?} lies in the box, {files:?}, and the body's view, \
                 {body:?}"
            );
        }
        assert!(
            cx.debug_bounds("series-review-error").is_none(),
            "{at}: said once, in the box"
        );
        assert_eq!(
            empty_state::shown("series-preview-empty").as_deref(),
            Some(NO_FILE_TO_PREVIEW),
            "{at}: the preview's box claims no empty commit"
        );
        let (_, announced) = alerted(cx).expect("the failure is announced");
        assert!(
            announced.starts_with(FILES_UNAVAILABLE) && announced.contains(error.as_str()),
            "{at}: announced at once: {announced:?}"
        );
        // Back finds the series list and its actions where the failure
        // left them, before any key has moved the body.
        cx.update(|window, cx| review.update(cx, |review, cx| review.back(window, cx)));
        draw(cx);
        assert_eq!(
            [bounds(cx, "series-focus-list"), bounds(cx, "reload-series"),],
            series,
            "{at}: the series list and its actions are where they were"
        );
        cx.update(|window, cx| review.update(cx, |review, cx| review.inspect(false, window, cx)));
        review.read_with(cx, |review, _| review.worker.wait_idle());
        draw(cx);
        assert!(
            review.read_with(cx, |review, _| review.files_error.is_some()),
            "{at}: the read fails again"
        );
        // A report longer than the box wraps inside it and stays whole,
        // scrolling where it is taller than the box.
        let long = format!(
            "fatal: {}",
            "could not read the changed files of this commit ".repeat(10)
        );
        cx.update(|_, cx| {
            review.update(cx, |review, cx| {
                review.files_error = Some(long.clone());
                cx.notify();
            })
        });
        draw(cx);
        let [files, _] = boxes(cx);
        assert!(
            files.origin == reading[0].origin && files.size.height <= px(FILES_FAILURE_MOST),
            "{at}: the box stays in its bound: {files:?}"
        );
        let line = bounds(cx, "series-files-failed-line");
        assert!(
            line.size.height >= empty_state::line_text() * 2.
                && line.left() >= files.left()
                && line.right() <= files.right(),
            "{at}: wrapped inside the box, {files:?}, at {line:?}"
        );
        if text == 18 {
            let scrollbar = "series-files-failure-scrollbar";
            assert!(
                cx.debug_bounds(scrollbar).is_some(),
                "{at}: the box's scrollbar cues the failure's rest"
            );
            for _ in 0..4 {
                cx.simulate_event(gpui::ScrollEvent {
                    position: files.center(),
                    delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-300.))),
                    modifiers: Modifiers::default(),
                    touch_phase: gpui::TouchPhase::Moved,
                    source: Default::default(),
                });
                draw(cx);
            }
            let line = bounds(cx, "series-files-failed-line");
            assert!(
                line.bottom() <= files.bottom() + px(0.25),
                "{at}: scrolled to its end, the message ends at {:?} inside the box, \
                 {files:?}",
                line.bottom()
            );
            // Too long for the box, it is a stop that rings the box's edge.
            let focus = review.read_with(cx, |review, _| review.files_failure_focus.clone());
            for _ in 0..30 {
                cx.simulate_keystrokes("tab");
                draw(cx);
                if cx.update(|window, _| focus.is_focused(window)) {
                    break;
                }
            }
            assert!(
                cx.update(|window, _| focus.is_focused(window)),
                "{at}: Tab reaches the failure"
            );
            let accent: gpui::Hsla = cx.read(|cx| rgb(palette(cx).accent).into());
            let edge = bounds(cx, "series-files");
            assert!(
                gitturtle_ui::focus_ring::painted_outlines(cx, accent)
                    .iter()
                    .any(|ring| ring.bounds == edge),
                "{at}: the box rings its own edge at {edge:?}"
            );
        }
        cx.update(|window, cx| review.update(cx, |review, cx| review.back(window, cx)));
        draw(cx);
    }
}

/// While an inspected commit's changed files are read, its file box says
/// so, and while a chosen file's preview is read, the preview's box does,
/// each line inside the box being read and in the body's view, at 13 pt
/// in a 1,480 × 973 window; at 18 pt in a 461 × 490 half tile, where the
/// preview lies below the view, the chosen row says it, in its accessible
/// description too. The file box and the preview keep their place and
/// size as each read comes and goes, and the body's scroll never moves: a
/// choice that scrolled ~170 px slid the file list out from under the
/// pointer. Said in a line after the preview, the read lay below the view
/// in the half tile and took a line's height from the preview at each
/// read at 13 pt.
#[gpui_kit::test]
async fn the_inspector_says_each_read_in_the_box_it_fills(cx: &mut gpui_kit::TestAppContext) {
    use draw;
    let (_fixture, _host, review, cx) = rewritten_review(
        cx,
        &[&[
            "commit",
            "--quiet",
            "--amend",
            "-m",
            "fixture notes 2, reworded",
        ]],
    )
    .await;
    // Asked and drawn in one frame, before the worker's reply lands.
    let frame = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
    };
    let boxes = |cx: &mut VisualTestContext| {
        ["series-files", "series-file-preview"].map(|id| {
            cx.debug_bounds(id)
                .unwrap_or_else(|| panic!("{id} is drawn"))
        })
    };
    // The body's scroll, which no choice moves.
    let offset = |cx: &mut VisualTestContext| {
        review.read_with(cx, |review, _| review.body.scroll().offset())
    };
    // The fills the last frame painted in exactly the bounds of `id`.
    let fills = |cx: &mut VisualTestContext, id: &'static str| {
        let bounds = cx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("{id} is drawn"));
        cx.update(|window, _| {
            let scale = window.scale_factor();
            let near =
                |device: f32, logical: Pixels| (device / scale - f32::from(logical)).abs() < 0.5;
            window
                .painted_quads()
                .iter()
                .filter(|quad| {
                    near(quad.bounds.origin.x.as_f32(), bounds.left())
                        && near(quad.bounds.origin.y.as_f32(), bounds.top())
                        && near(quad.bounds.size.width.as_f32(), bounds.size.width)
                        && near(quad.bounds.size.height.as_f32(), bounds.size.height)
                })
                .map(|quad| quad.background)
                .collect::<Vec<_>>()
        })
    };
    // The state `id` says `line` inside the box `within` and in the
    // body's view.
    let says =
        |cx: &mut VisualTestContext, id: &str, line: &str, within: &'static str, at: &str| {
            assert_eq!(
                empty_state::shown(id).as_deref(),
                Some(line),
                "{at}: {within} says its read"
            );
            let drawn = cx
                .debug_bounds(format!("{id}-line").leak())
                .unwrap_or_else(|| panic!("{at}: {id}'s line is drawn"));
            let within_bounds = cx.debug_bounds(within).expect("the box");
            let body = cx.debug_bounds("rewrite-review-body").expect("the body");
            assert!(drawn.size.height > px(0.), "{at}: {id} has a line");
            assert!(
                lies_in(drawn, within_bounds),
                "{at}: {id}'s line at {drawn:?} lies in {within}, {within_bounds:?}"
            );
            assert!(
                lies_in(drawn, body),
                "{at}: {id}'s line at {drawn:?} lies in the body's view, {body:?}"
            );
        };
    for (text, width, height) in [(13, 1480., 973.), (18, 461., 490.)] {
        let at = format!("{text} pt in {width} × {height}");
        size_to(cx, text, width, height);
        cx.update(|window, cx| review.update(cx, |review, cx| review.inspect(false, window, cx)));
        frame(cx);
        let reading = boxes(cx);
        says(
            cx,
            "series-files-reading",
            READING_FILES,
            "series-files",
            &at,
        );
        assert!(
            cx.debug_bounds("series-preview-reading").is_none(),
            "{at}: the preview reads nothing yet"
        );
        review.read_with(cx, |review, _| review.worker.wait_idle());
        draw(cx);
        assert!(
            cx.debug_bounds("series-files-reading").is_none(),
            "{at}: the line goes once the files land"
        );
        assert_eq!(boxes(cx), reading, "{at}: nothing moves as the files land");
        // The preview's box says which file to choose, as a designed
        // empty state in the box.
        assert_eq!(
            empty_state::shown("series-preview-empty").as_deref(),
            Some(CHOOSE_FILE),
            "{at}: the preview's box says which file to choose"
        );
        let prompt = cx
            .debug_bounds("series-preview-empty-line")
            .unwrap_or_else(|| panic!("{at}: the prompt is drawn"));
        assert!(
            lies_in(prompt, reading[1]),
            "{at}: the prompt at {prompt:?} lies in the preview's box, {:?}",
            reading[1]
        );
        let scrolled = offset(cx);
        cx.update(|window, cx| review.update(cx, |review, cx| review.file(0, window, cx)));
        frame(cx);
        assert_eq!(
            offset(cx),
            scrolled,
            "{at}: choosing a file scrolls nothing"
        );
        // In view in the wide window, the modes wait for the patch with
        // none drawn selected: Patch is painted as Before source is.
        if text == 13 {
            assert_eq!(
                fills(cx, "series-text-mode-0"),
                fills(cx, "series-text-mode-1"),
                "{at}: no mode is drawn selected while the modes wait"
            );
        }
        // In the half tile the preview lies wholly below the body's
        // view, so the chosen row says the read.
        let body = cx.debug_bounds("rewrite-review-body").expect("the body");
        let [files, preview] = boxes(cx);
        let hidden = text == 18;
        assert_eq!(
            preview.center().y > body.bottom(),
            hidden,
            "{at}: the preview, {preview:?}, against the body's view, {body:?}"
        );
        let row = cx.debug_bounds("series-file-reading");
        if hidden {
            let row = row.unwrap_or_else(|| panic!("{at}: the chosen row says its read"));
            assert!(
                lies_in(row, files) && lies_in(row, body),
                "{at}: the row's read at {row:?} lies in the file box, {files:?}, in view, \
                 {body:?}"
            );
            let node = written::get("series-file-0")
                .unwrap_or_else(|| panic!("{at}: the chosen row's node is written"))
                .node;
            assert_eq!(
                node.description(),
                Some(READING_PREVIEW),
                "{at}: the chosen row's accessible description says its read"
            );
        } else {
            says(
                cx,
                "series-preview-reading",
                READING_PREVIEW,
                "series-file-preview",
                &at,
            );
            assert!(
                row.is_none(),
                "{at}: the row says nothing where the preview's read is seen"
            );
        }
        assert_eq!(
            boxes(cx),
            reading,
            "{at}: nothing moves as the preview is read"
        );
        review.read_with(cx, |review, _| review.worker.wait_idle());
        draw(cx);
        assert!(
            review.read_with(cx, |review, _| matches!(
                review.content.as_deref(),
                Some(Content::Text { .. })
            )),
            "{at}: the file's patch lands"
        );
        assert!(
            cx.debug_bounds("series-preview-reading").is_none()
                && cx.debug_bounds("series-file-reading").is_none(),
            "{at}: the read goes once the preview lands"
        );
        assert_eq!(offset(cx), scrolled, "{at}: nor does its landing");
        if text == 13 {
            assert_ne!(
                fills(cx, "series-text-mode-0"),
                fills(cx, "series-text-mode-1"),
                "{at}: Patch is drawn selected once the patch lands"
            );
        }
        assert_eq!(
            boxes(cx),
            reading,
            "{at}: nothing moves as the preview lands"
        );
        cx.update(|window, cx| review.update(cx, |review, cx| review.back(window, cx)));
        draw(cx);
    }
}

/// The text modes keep their row for every preview, Diagrams among
/// them, refused with their reason where it has no text or no Mermaid
/// diagrams, so the preview's box keeps its place and size before a file
/// is chosen and as an image's, a text file's, the image's again,
/// another image's, a Mermaid file's, a document's and a notice's
/// previews are chosen and land, at 13 and 18 pt in a 461 × 490 half
/// tile and in a 1,480 × 800 window: the row left as an image landed and
/// came back with the next choice, moving the preview 34.5 px each way,
/// and Diagrams, there only for text with diagrams, wrapped the row at
/// 18 pt in the half tile. A notice's modes give its own words.
#[gpui_kit::test]
async fn the_preview_keeps_its_box_between_images_and_text(cx: &mut gpui_kit::TestAppContext) {
    use {draw, git, tagged_repository, window};
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    let png = system_preview::test_support::png;
    for (round, message) in [("first", "Add files"), ("second", "Change them")] {
        std::fs::write(repo.path().join("a.png"), png(Some(round.as_bytes()))).unwrap();
        std::fs::write(
            repo.path().join("b.png"),
            png(Some(format!("{round} b").as_bytes())),
        )
        .unwrap();
        std::fs::write(repo.path().join("notes.txt"), format!("{round}\n")).unwrap();
        std::fs::write(
            repo.path().join("diagram.mmd"),
            format!("flowchart LR\n  A[{round}] --> B\n"),
        )
        .unwrap();
        std::fs::write(
            repo.path().join("document.pdf"),
            format!("%PDF-1.4\n% {round}\n1 0 obj\n<<>>\nendobj\ntrailer\n<<>>\n%%EOF\n"),
        )
        .unwrap();
        // Past the text preview's line limit, which a notice says.
        std::fs::write(
            repo.path().join("long.txt"),
            format!("{round}\n").repeat(gitturtle_core::MAX_DIFF_LINES + 1),
        )
        .unwrap();
        git(repo.path(), &["add", "."]);
        git(repo.path(), &["commit", "--quiet", "-m", message]);
    }
    // A fresh repository keeps its branch as a loose reference.
    let head = std::fs::read_to_string(repo.path().join(".git/refs/heads/main")).unwrap();
    let files = repo.changes_with_renames(head.trim(), 0).unwrap();
    let index = |path: &str| {
        files
            .iter()
            .position(|file| file.path() == std::path::Path::new(path))
            .unwrap_or_else(|| panic!("{path} changed"))
    };
    let (image, other, text_file) = (index("a.png"), index("b.png"), index("notes.txt"));
    let (mermaid, document, long) = (
        index("diagram.mmd"),
        index("document.pdf"),
        index("long.txt"),
    );
    let (host, _root, cx) = window(cx, &repo);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let browser = cx.update(|window, cx| {
        let dyn_host: Rc<dyn RecoveryHost> = host.clone();
        let browser = cx.new(|cx| {
            SeriesBrowser::new(
                dyn_host,
                repo.clone(),
                "origin".into(),
                "main".into(),
                window,
                cx,
            )
        });
        open_series_dialog(browser.clone(), window, cx);
        browser
    });
    let frame = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
    };
    let preview = |cx: &mut VisualTestContext| {
        cx.debug_bounds("series-file-preview")
            .expect("the preview's box is drawn")
    };
    for (text, width, height) in [
        (13, 461., 490.),
        (18, 461., 490.),
        (13, 1480., 800.),
        (18, 1480., 800.),
    ] {
        let at = format!("{text} pt in {width} × {height}");
        size_to(cx, text, width, height);
        cx.update(|_, cx| {
            browser.update(cx, |browser, cx| {
                browser.inspecting = true;
                browser.inspect_label = "Rewritten".into();
                browser.files = files.clone();
                browser.clear_content();
                cx.notify();
            })
        });
        draw(cx);
        let kept = preview(cx);
        for (name, chosen, kind) in [
            ("an image", image, "images"),
            ("a text file", text_file, "text"),
            ("the image again", image, "images"),
            ("another image", other, "images"),
            ("a Mermaid file", mermaid, "diagrams"),
            ("a document", document, "document"),
            ("a notice", long, "notice"),
        ] {
            let is_text = kind == "text" || kind == "diagrams";
            cx.update(|window, cx| {
                browser.update(cx, |browser, cx| browser.file(chosen, window, cx))
            });
            frame(cx);
            assert_eq!(preview(cx), kept, "{at}: choosing {name} moves nothing");
            browser.read_with(cx, |browser, _| browser.worker.wait_idle());
            draw(cx);
            let (landed, notice) =
                browser.read_with(cx, |browser, _| match browser.content.as_deref() {
                    Some(Content::Text {
                        diagrams: Some(_), ..
                    }) => (Some("diagrams"), None),
                    Some(Content::Text { .. }) => (Some("text"), None),
                    Some(Content::Images { .. }) => (Some("images"), None),
                    Some(Content::Rich(_)) => (Some("document"), None),
                    Some(Content::Notice(notice)) => (Some("notice"), Some(notice.clone())),
                    _ => (None, None),
                });
            assert_eq!(landed, Some(kind), "{at}: {name}'s preview lands");
            assert_eq!(preview(cx), kept, "{at}: {name}'s landing moves nothing");
            let mode = |index: usize| {
                written::get(&format!("series-text-mode-{index}"))
                    .unwrap_or_else(|| panic!("{at}: mode {index} is drawn for {name}"))
                    .node
            };
            let patch = mode(0);
            assert_eq!(
                patch.is_disabled(),
                !is_text,
                "{at}: Patch waits for a preview with text, for {name}"
            );
            if !is_text {
                assert_eq!(
                    patch.description(),
                    Some(notice.as_deref().unwrap_or(NO_TEXT)),
                    "{at}: Patch says why it waits, for {name}"
                );
            }
            let diagrams = mode(3);
            assert_eq!(
                diagrams.is_disabled(),
                kind != "diagrams",
                "{at}: Diagrams waits for text with diagrams, for {name}"
            );
            if kind != "diagrams" {
                assert_eq!(
                    diagrams.description(),
                    Some(notice.as_deref().unwrap_or(NOT_DIAGRAMS)),
                    "{at}: Diagrams says why it waits, for {name}"
                );
            }
        }
    }
}

/// A chosen file whose preview cannot be read, a link whose object is
/// gone, says why
/// in the preview's box, where the preview would draw, as a designed
/// empty state, and the text modes give the read's error as their
/// reason: the box went on asking for a file to be chosen with its file
/// chosen, the error drawn below it at the body's end, and the modes said
/// the file had no patch or source.
#[gpui_kit::test]
async fn a_failed_preview_read_says_why_in_its_box(cx: &mut gpui_kit::TestAppContext) {
    use {draw, git, rendered, tagged_repository, window};
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    std::fs::write(repo.path().join("notes.txt"), "notes\n").unwrap();
    git(repo.path(), &["add", "notes.txt"]);
    git(repo.path(), &["commit", "--quiet", "-m", "Add notes"]);
    // A fresh repository keeps its branch as a loose reference.
    let head = std::fs::read_to_string(repo.path().join(".git/refs/heads/main")).unwrap();
    let mut files = repo.changes_with_renames(head.trim(), 0).unwrap();
    // A stored link, which the preview never renders, whose object is
    // gone: its read fails, where a missing regular file's side says so
    // in a preview of its own.
    files[0].new_mode = "120000".into();
    files[0].new_oid = Some("0123456789abcdef0123456789abcdef01234567".into());
    let (host, _root, cx) = window(cx, &repo);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let browser = cx.update(|window, cx| {
        let dyn_host: Rc<dyn RecoveryHost> = host.clone();
        let browser = cx.new(|cx| {
            SeriesBrowser::new(
                dyn_host,
                repo.clone(),
                "origin".into(),
                "main".into(),
                window,
                cx,
            )
        });
        open_series_dialog(browser.clone(), window, cx);
        browser
    });
    lands(&browser, cx);
    cx.update(|window, cx| {
        browser.update(cx, |browser, cx| {
            browser.inspecting = true;
            browser.inspect_label = "Rewritten".into();
            browser.files = files.clone();
            browser.file(0, window, cx);
        })
    });
    browser.read_with(cx, |browser, _| browser.worker.wait_idle());
    draw(cx);
    let error = browser
        .read_with(cx, |browser, _| browser.preview_error.clone())
        .expect("the preview's read fails");
    assert_eq!(
        empty_state::shown("series-preview-failed").as_deref(),
        Some(error.as_str()),
        "the preview's box says why its read failed"
    );
    let (said, kept) = (
        rendered(cx, "series-preview-failed"),
        rendered(cx, "series-file-preview"),
    );
    assert!(
        lies_in(said, kept),
        "the failure {said:?} is said in the preview's box {kept:?}"
    );
    // Under its title, as every failure keeps its title above its
    // explanation (DESIGN.md, "Empty and edge states"): it had none.
    let (title, line) = (
        cx.debug_bounds("series-preview-failed-title")
            .expect("the failure's title is drawn"),
        rendered(cx, "series-preview-failed-line"),
    );
    assert!(
        lies_in(title, kept) && title.bottom() <= line.top(),
        "the title {title:?} lies in the box {kept:?}, above the error {line:?}"
    );
    assert!(
        written::labels()
            .iter()
            .any(|(_, name)| name.as_deref() == Some("Preview unavailable")),
        "the title reads \"Preview unavailable\""
    );
    assert!(
        cx.debug_bounds("series-preview-empty").is_none(),
        "the box no longer asks for a file to be chosen"
    );
    assert!(
        cx.debug_bounds("series-review-error").is_none(),
        "the failure is not said again at the body's end"
    );
    for mode in [0, 1, 2, 3] {
        let node = written::get(&format!("series-text-mode-{mode}"))
            .unwrap_or_else(|| panic!("mode {mode} is drawn"))
            .node;
        assert!(node.is_disabled(), "mode {mode} waits for a preview");
        assert_eq!(
            node.description(),
            Some(error.as_str()),
            "mode {mode} gives the read's error as its reason"
        );
    }
    // A failure that fits draws no scrollbar and keeps no gutter at
    // either scale: laid out as tall as its scroller, and an overflow
    // being strictly past zero, a float's remainder would draw one, and
    // make it a Tab stop with nothing to scroll.
    for (scale, width, height) in [(1., 1480., 800.), (1.5, 1480., 800.), (1.5, 1481., 803.)] {
        let at = format!("at 13 pt in {width} × {height} at {scale}×");
        size_to(cx, 13, width, height);
        // A resize takes the test display's 2×, so the scale follows it.
        cx.update(|window, _| window.set_scale_factor(scale));
        draw(cx);
        assert!(
            cx.debug_bounds("series-preview-failure-scrollbar")
                .is_none(),
            "{at}: a failure that fits draws no scrollbar"
        );
        assert_eq!(
            browser.read_with(cx, |browser, _| browser.failure_scroll.max_offset().y),
            px(0.),
            "{at}: a failure that fits has nothing to scroll, so keeps no gutter"
        );
    }
}

/// Diagrams, chosen on a Mermaid file, gives way while it cannot apply:
/// on `notes.txt` the modes draw Patch, the file's default text mode as
/// Compare's Unified is, selected, and the box its patch, while the
/// person's choice is kept, so the Mermaid file chosen again draws
/// Diagrams selected and its diagrams. Left as the drawn mode, it drew
/// no mode selected, while the row refused Diagrams, and the box the
/// bare "No Mermaid diagrams on this file; use Source.".
#[gpui_kit::test]
async fn diagrams_gives_way_to_the_patch_on_a_file_without_them(cx: &mut gpui_kit::TestAppContext) {
    use {draw, git, tagged_repository, window};
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    std::fs::write(repo.path().join("notes.txt"), "notes\n").unwrap();
    std::fs::write(repo.path().join("diagram.mmd"), "flowchart LR\n  A --> B\n").unwrap();
    git(repo.path(), &["add", "."]);
    git(
        repo.path(),
        &["commit", "--quiet", "-m", "Add notes and a diagram"],
    );
    let files = last_commit_files(&repo);
    let (mermaid, notes) = (
        file_index(&files, "diagram.mmd"),
        file_index(&files, "notes.txt"),
    );
    let (host, _root, cx) = window(cx, &repo);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    size_to(cx, 13, 1480., 800.);
    let browser = inspecting(&host, &repo, cx, &files);
    choose(&browser, cx, mermaid);
    let diagrams = cx.debug_bounds(TEXT_MODES[3].1).expect("Diagrams is drawn");
    cx.simulate_click(diagrams.center(), Modifiers::none());
    cx.simulate_mouse_move(point(px(-1.), px(-1.)), None, Modifiers::default());
    draw(cx);
    assert_eq!(
        selected_modes(cx),
        [3],
        "Diagrams is chosen and drawn selected"
    );
    choose(&browser, cx, notes);
    assert_eq!(
        browser.read_with(cx, |browser, _| browser.text_mode),
        3,
        "the person's choice of Diagrams is kept"
    );
    assert_eq!(
        selected_modes(cx),
        [0],
        "notes.txt, with no diagrams, draws Patch selected"
    );
    let (patch, text) = cx.update(|_, cx| {
        let browser = browser.read(cx);
        (
            browser.patch.is_some(),
            browser
                .editor
                .as_ref()
                .map(|editor| editor.read(cx).value().to_string()),
        )
    });
    assert!(patch, "the box draws notes.txt's patch");
    assert!(
        text.is_some_and(|text| text.contains("+notes")),
        "the patch is notes.txt's"
    );
    choose(&browser, cx, mermaid);
    assert_eq!(
        selected_modes(cx),
        [3],
        "the Mermaid file chosen again draws Diagrams selected"
    );
    assert!(
        browser.read_with(cx, |browser, _| browser.patch.is_none()),
        "and its diagrams, not a patch"
    );
}

/// A preview failure taller than the preview's box, a five-line error
/// at 18 pt in a 461 × 490 half tile, scrolls inside the box with the
/// shared scroll cue rather than being cut: at its top the state starts
/// whole in the box, and scrolled by the wheel to its end, the error's
/// last line ends in it. Centred in a box that clips, it lost its first
/// and last lines' edges.
#[gpui_kit::test]
async fn a_long_preview_failure_scrolls_in_its_box(cx: &mut gpui_kit::TestAppContext) {
    use {draw, git, rendered, tagged_repository, window};
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    std::fs::write(repo.path().join("notes.txt"), "notes\n").unwrap();
    git(repo.path(), &["add", "notes.txt"]);
    git(repo.path(), &["commit", "--quiet", "-m", "Add notes"]);
    let files = last_commit_files(&repo);
    let (host, _root, cx) = window(cx, &repo);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    size_to(cx, 18, 461., 490.);
    let browser = inspecting(&host, &repo, cx, &files);
    let error = (1..=5)
        .map(|line| format!("Line {line} of the read's error"))
        .collect::<Vec<_>>()
        .join("\n");
    cx.update(|_, cx| {
        browser.update(cx, |browser, cx| {
            browser.selected_file = Some(0);
            browser.preview_error = Some(error.clone());
            cx.notify();
        })
    });
    draw(cx);
    let slack = px(0.25);
    let kept = rendered(cx, "series-file-preview");
    let line = rendered(cx, "series-preview-failed-line");
    assert!(
        line.size.height > kept.size.height / 2.,
        "the error's five lines, {line:?}, fill most of the box, {kept:?}"
    );
    let top = cx
        .debug_bounds("series-preview-failed-title")
        .unwrap_or(line)
        .top();
    assert!(
        top >= kept.top() - slack,
        "at its top, the failure starts at {top:?} inside the box, {kept:?}"
    );
    assert!(
        cx.debug_bounds("series-preview-failure-scrollbar")
            .is_some(),
        "the box's scrollbar cues the failure's rest"
    );
    // The box lies wholly below the body's fold here, so the wheel
    // first brings it into the body's view, as a person's does: over
    // the box's place while the body hides it, it reaches no scroller.
    let wheel = |at: gpui::Point<Pixels>, cx: &mut VisualTestContext| {
        cx.simulate_event(gpui::ScrollEvent {
            position: at,
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-300.))),
            modifiers: Modifiers::default(),
            touch_phase: gpui::TouchPhase::Moved,
            source: Default::default(),
        });
        draw(cx);
    };
    let body = rendered(cx, "rewrite-review-body");
    wheel(body.center(), cx);
    let (kept, body) = (
        rendered(cx, "series-file-preview"),
        rendered(cx, "rewrite-review-body"),
    );
    assert!(
        body.contains(&kept.center()),
        "the wheel brought the box, {kept:?}, into the body's view, {body:?}"
    );
    for _ in 0..3 {
        wheel(kept.center(), cx);
    }
    let (kept, line) = (
        rendered(cx, "series-file-preview"),
        rendered(cx, "series-preview-failed-line"),
    );
    assert!(
        line.bottom() <= kept.bottom() + slack,
        "scrolled to its end, the error's last line ends at {:?} inside the box, {kept:?}",
        line.bottom()
    );
}

/// `app`'s review inspecting the last commit of `repo`, its first file
/// chosen and its read failed with `error`.
fn failed_read(
    host: &Rc<TestRecoveryHost>,
    cx: &mut VisualTestContext,
    repo: &GitRepository,
    error: &str,
) -> Entity<SeriesBrowser> {
    let browser = inspecting(host, repo, cx, &last_commit_files(repo));
    cx.update(|_, cx| {
        browser.update(cx, |browser, cx| {
            browser.selected_file = Some(0);
            browser.preview_error = Some(error.into());
            cx.notify();
        })
    });
    draw(cx);
    browser
}

/// A repository in `path` whose last commit adds `notes.txt`.
fn committed_notes(path: &std::path::Path) -> GitRepository {
    use {git, tagged_repository};
    let repo = tagged_repository(path);
    std::fs::write(repo.path().join("notes.txt"), "notes\n").unwrap();
    git(repo.path(), &["add", "notes.txt"]);
    git(repo.path(), &["commit", "--quiet", "-m", "Add notes"]);
    repo
}

/// A failure taller than the preview's box, a five-line error at 18 pt
/// in a 461 × 490 half tile, is a Tab stop while it overflows, by Tab
/// and by Shift+Tab: focus on it rings the box's own 1 px edge whole and
/// brings the box, which lies below the body's fold, into view; Up and
/// Down scroll it a line at a time, to its ends and no further, and move
/// nothing else. Made to fit by a resize while it holds focus, it keeps
/// focus and its ring until the next Tab, which leaves it for good. It
/// scrolled only by the pointer: the keyboard could not reach its last
/// lines.
#[gpui_kit::test]
async fn a_long_preview_failure_is_a_tab_stop_that_up_and_down_scroll(
    cx: &mut gpui_kit::TestAppContext,
) {
    use {draw, rendered, window};
    let fixture = tempfile::tempdir().unwrap();
    let repo = committed_notes(fixture.path());
    let (host, root, cx) = window(cx, &repo);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    size_to(cx, 18, 461., 490.);
    let error = (1..=5)
        .map(|line| format!("Line {line} of the read's error"))
        .collect::<Vec<_>>()
        .join("\n");
    let browser = failed_read(&host, cx, &repo, &error);
    let mut failures = Vec::new();
    for key in ["tab", "shift-tab"] {
        let mut reached = false;
        let mut walked = Vec::new();
        sweep_walk_each(
            &root,
            cx,
            key,
            &format!("the long failure by {key}"),
            18,
            &mut walked,
            &mut |cx, stop, rings| {
                if !failure_focused(&browser, cx) {
                    return;
                }
                reached = true;
                let (kept, body) = (
                    rendered(cx, "series-file-preview"),
                    rendered(cx, "rewrite-review-body"),
                );
                let drawn: Vec<_> = rings.iter().map(|ring| ring.bounds).collect();
                if !sweep::rings_edge(&drawn, kept) {
                    failures.push(format!(
                        "{stop}: the failure draws no ring on the box's edge, {kept:?}, only \
                         {drawn:?}"
                    ));
                }
                if !lies_in(kept, body) {
                    failures.push(format!(
                        "{stop}: the box, {kept:?}, is not revealed in the body, {body:?}"
                    ));
                }
            },
        );
        failures.extend(walked);
        if !reached {
            failures.push(format!("{key} never focused the long failure"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    for _ in 0..40 {
        if failure_focused(&browser, cx) {
            break;
        }
        cx.simulate_keystrokes("tab");
        draw(cx);
    }
    assert!(failure_focused(&browser, cx), "Tab reaches the failure");
    let scrolled = |cx: &mut VisualTestContext| {
        browser.read_with(cx, |browser, _| {
            (
                -browser.failure_scroll.offset().y,
                browser.failure_scroll.max_offset().y,
            )
        })
    };
    let body_at = |cx: &mut VisualTestContext| {
        browser.read_with(cx, |browser, _| browser.body.scroll().offset())
    };
    let press = |key: &str, cx: &mut VisualTestContext| {
        cx.simulate_keystrokes(key);
        draw(cx);
    };
    let (at, end) = scrolled(cx);
    assert_eq!(at, px(0.), "the failure shows from its top");
    assert!(end > px(0.), "the failure overflows the box");
    // While it overflows it is a group named for what it holds: the Tab
    // stop's name and role, which assistive technology reads on reaching
    // it. The title below draws the same words, so a search for the name
    // alone finds that.
    written::forget();
    draw(cx);
    let group = written::get("series-preview-failure")
        .expect("the failure writes a node while it overflows")
        .node;
    assert_eq!(group.role(), Role::Group, "the failure is a group");
    assert_eq!(
        group.label(),
        Some(PREVIEW_UNAVAILABLE),
        "the group is named for the failure"
    );
    let line = cx.update(|window, _| empty_state::block_height(1, false, window));
    let body = body_at(cx);
    press("down", cx);
    assert_eq!(scrolled(cx).0, line.min(end), "Down scrolls it a line");
    for _ in 0..40 {
        press("down", cx);
    }
    assert_eq!(scrolled(cx).0, end, "Down stops at its end");
    let (kept, last) = (
        rendered(cx, "series-file-preview"),
        rendered(cx, "series-preview-failed-line"),
    );
    assert!(
        last.bottom() <= kept.bottom() + px(0.25),
        "at its end, the error's last line ends at {:?} inside the box, {kept:?}",
        last.bottom()
    );
    press("up", cx);
    assert_eq!(
        scrolled(cx).0,
        (end - line).max(px(0.)),
        "Up scrolls it back a line"
    );
    assert_eq!(body_at(cx), body, "Up and Down move only the failure");
    assert!(failure_focused(&browser, cx), "Up and Down keep focus");
    // A resize that makes it fit leaves focus and the ring where they
    // are, until the next Tab.
    size_to(cx, 13, 1480., 800.);
    assert_eq!(scrolled(cx).1, px(0.), "the failure fits the larger box");
    assert!(
        failure_focused(&browser, cx),
        "made to fit, it keeps focus until the next Tab"
    );
    assert!(
        cx.update(|window, _| window
            .context_stack()
            .iter()
            .any(|context| context.contains("Dialog"))),
        "made to fit, it is still drawn as what holds focus, so keys still reach the dialog"
    );
    let kept = rendered(cx, "series-file-preview");
    assert!(
        sweep::rings_edge(&outlines_in(cx, |p| p.accent), kept),
        "made to fit, it keeps its ring on the box's edge, {kept:?}"
    );
    press("tab", cx);
    assert!(
        !failure_focused(&browser, cx),
        "the next Tab leaves the failure that fits"
    );
    let mut walked = Vec::new();
    sweep_walk_each(
        &root,
        cx,
        "tab",
        "the failure once it fits",
        13,
        &mut walked,
        &mut |cx, stop, _| {
            assert!(
                !failure_focused(&browser, cx),
                "{stop}: a failure that fits is no Tab stop"
            );
        },
    );
    assert!(walked.is_empty(), "{}", walked.join("\n"));
}

/// A failure that fits the preview's box is no Tab stop, by Tab or by
/// Shift+Tab, and a press on it takes focus from nothing: there is
/// nothing in it for a key to reach.
#[gpui_kit::test]
async fn a_short_preview_failure_is_no_tab_stop(cx: &mut gpui_kit::TestAppContext) {
    use {draw, rendered, window};
    let fixture = tempfile::tempdir().unwrap();
    let repo = committed_notes(fixture.path());
    let (host, root, cx) = window(cx, &repo);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    size_to(cx, 13, 1480., 800.);
    let browser = failed_read(&host, cx, &repo, "The read's error");
    for key in ["tab", "shift-tab"] {
        let mut walked = Vec::new();
        sweep_walk_each(
            &root,
            cx,
            key,
            &format!("the short failure by {key}"),
            13,
            &mut walked,
            &mut |cx, stop, _| {
                assert!(
                    !failure_focused(&browser, cx),
                    "{stop}: a failure that fits is no Tab stop"
                );
            },
        );
        assert!(walked.is_empty(), "{}", walked.join("\n"));
    }
    let held = cx.update(|window, cx| window.focused(cx));
    let line = rendered(cx, "series-preview-failed-line");
    cx.simulate_click(line.center(), Modifiers::none());
    draw(cx);
    assert!(
        !failure_focused(&browser, cx),
        "a press on a failure that fits does not focus it"
    );
    assert_eq!(
        cx.update(|window, cx| window.focused(cx)),
        held,
        "a press on a failure that fits leaves focus where it was"
    );
}

/// The series' preview reads the same text as Compare, so a side whose
/// Git LFS object could not be used says so here too: the read no longer
/// fails for it, and only the pointer's text was left to say anything.
#[gpui_kit::test]
async fn a_failing_lfs_side_says_why_in_the_series_preview(cx: &mut gpui_kit::TestAppContext) {
    use written;
    use {git, tagged_repository, window};
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    let over_limit = format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize {}\n",
        "e".repeat(64),
        33 * 1024 * 1024
    );
    std::fs::write(repo.path().join("notes.txt"), &over_limit).unwrap();
    git(repo.path(), &["add", "."]);
    git(repo.path(), &["commit", "--quiet", "-m", "Before"]);
    std::fs::write(repo.path().join("notes.txt"), "plain after\n").unwrap();
    git(repo.path(), &["add", "."]);
    git(repo.path(), &["commit", "--quiet", "-m", "After"]);
    let files = last_commit_files(&repo);
    let (host, _root, cx) = window(cx, &repo);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let browser = inspecting(&host, &repo, cx, &files);
    written::forget();
    choose(&browser, cx, file_index(&files, "notes.txt"));
    assert_eq!(
        written::get("series-lfs-failure").map(|line| line.node.value().map(str::to_owned)),
        Some(Some(
            "Before: this Git LFS object is over the 32 MiB preview limit, so its pointer is \
             shown."
                .to_owned()
        )),
    );
    assert!(
        cx.debug_bounds("series-lfs-failure")
            .is_some_and(|line| line.size.height > px(0.)),
        "the line is drawn"
    );
}

/// Each Git LFS side stands alone: the side whose object is in the local
/// store shows it and draws its diagrams, and only the side whose object
/// is missing stays its pointer, says so and offers a download. With only
/// the old object missing, Diagrams said the file's new object was not in
/// the local store, which was false.
#[gpui_kit::test]
async fn diagrams_reads_each_lfs_side_on_its_own(cx: &mut gpui_kit::TestAppContext) {
    use {git, tagged_repository, window};
    const POINTER_SIDE: &str = "This side's Git LFS object is not in the local store, and no \
                                download was attempted; its stored text is below.";
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    // `text`'s pointer, with its object in the local store if `local`.
    let pointer = |text: &str, local: bool| {
        let oid = sha256_hex(text.as_bytes());
        if local {
            let directory = repo
                .path()
                .join(".git/lfs/objects")
                .join(&oid[..2])
                .join(&oid[2..4]);
            std::fs::create_dir_all(&directory).unwrap();
            std::fs::write(directory.join(&oid), text).unwrap();
        }
        format!(
            "version https://git-lfs.github.com/spec/v1\noid sha256:{oid}\nsize {}\n",
            text.len()
        )
    };
    let diagram = "flowchart LR\n  A --> B\n";
    let blank = " \n";
    let gone = |name: &str| pointer(&format!("flowchart LR\n  {name} --> Gone\n"), false);
    let binary = "\0binary\n";
    // Local, and failing verification: the right size, the wrong bytes.
    let damaged = "flowchart LR\n  Damaged --> Object\n";
    let corrupt = pointer(damaged, true);
    let oid = sha256_hex(damaged.as_bytes());
    std::fs::write(
        repo.path()
            .join(".git/lfs/objects")
            .join(&oid[..2])
            .join(&oid[2..4])
            .join(&oid),
        "x".repeat(damaged.len()),
    )
    .unwrap();
    // Past the limit a download or preview takes, so never read.
    let over_limit = format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize {}\n",
        "e".repeat(64),
        33 * 1024 * 1024
    );
    let sides = [
        ("old-gone.mmd", gone("One"), pointer(diagram, true)),
        ("old-gone-blank.mmd", gone("Two"), pointer(blank, true)),
        ("new-gone.mmd", pointer(diagram, true), gone("Three")),
        ("new-gone-blank.mmd", pointer(blank, true), gone("Four")),
        ("new-binary.mmd", gone("Five"), pointer(binary, true)),
        (
            "new-oversize.mmd",
            gone("Six"),
            pointer(&"x\n".repeat(1_100_000), true),
        ),
        ("new-corrupt.mmd", gone("Seven"), corrupt),
        ("new-over-limit.mmd", gone("Eight"), over_limit),
        ("old-binary.mmd", pointer(binary, true), gone("Nine")),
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
    let browser = inspecting(&host, &repo, cx, &files);
    for (name, path, kept) in [
        ("only the old object missing", "old-gone.mmd", 0),
        ("only the new object missing", "new-gone.mmd", 1),
    ] {
        let index = file_index(&files, path);
        choose(&browser, cx, index);
        let (literal, resolved, targets) = browser.read_with(cx, |browser, _| {
            let content = browser.content.as_deref().expect("the preview landed");
            let Content::Text {
                diagrams: Some(diagrams),
                ..
            } = content
            else {
                panic!("{name}: the side with its object draws");
            };
            let (literal, resolved) = if kept == 0 {
                (diagrams.old.clone(), diagrams.new.clone())
            } else {
                (diagrams.new.clone(), diagrams.old.clone())
            };
            let targets = preview_targets(content, &files[index])
                .into_iter()
                .map(|(side, _)| side)
                .collect::<Vec<_>>();
            (literal, resolved, targets)
        });
        assert!(
            resolved.pages.len() == 1 && resolved.pages[0].render.is_some(),
            "{name}: the side with its object draws its diagram"
        );
        assert_eq!(
            literal.metadata.format, "Git LFS pointer",
            "{name}: the other side is its pointer"
        );
        assert_eq!(
            literal.metadata.details,
            [POINTER_SIDE],
            "{name}: the words name that side alone"
        );
        assert_eq!(targets, [kept], "{name}: only that side offers a download");
    }
    // A local object is never called missing or offered for download,
    // whichever side the reason judges.
    for (name, path, reason, missing) in [
        (
            "the old object missing beside a blank new file",
            "old-gone-blank.mmd",
            NO_DIAGRAMS,
            0,
        ),
        (
            "the new object missing beside a blank old file",
            "new-gone-blank.mmd",
            NO_LFS_OBJECT,
            1,
        ),
        (
            "the old object missing beside a binary new object",
            "new-binary.mmd",
            NO_LFS_TEXT,
            0,
        ),
        (
            "the old object missing beside an oversize new object",
            "new-oversize.mmd",
            NO_LFS_TEXT,
            0,
        ),
        (
            "the old object missing beside a corrupt new object",
            "new-corrupt.mmd",
            NO_LFS_TEXT,
            0,
        ),
        (
            "the old object missing beside a new object past the limit",
            "new-over-limit.mmd",
            NO_LFS_TEXT,
            0,
        ),
        (
            "the new object missing beside a binary old object",
            "old-binary.mmd",
            NO_LFS_OBJECT,
            1,
        ),
    ] {
        let index = file_index(&files, path);
        choose(&browser, cx, index);
        let targets = browser.read_with(cx, |browser, _| {
            let content = browser.content.as_deref().expect("the preview landed");
            assert!(
                matches!(content, Content::Text { diagrams: None, .. }),
                "{name}: no side draws"
            );
            preview_targets(content, &files[index])
                .into_iter()
                .map(|(side, _)| side)
                .collect::<Vec<_>>()
        });
        let node = written::get(TEXT_MODES[3].1)
            .unwrap_or_else(|| panic!("Diagrams is drawn for {name}"))
            .node;
        assert_eq!(
            node.description(),
            Some(reason),
            "Diagrams says why, {name}"
        );
        assert_eq!(
            targets,
            [missing],
            "{name}: only the missing side offers a download"
        );
    }
}

/// Diagrams says why a file shows none: a Mermaid file stored as a
/// link, that Diagrams never follows a link; one whose Git LFS object is
/// not in the local store, that; and a file that is not Mermaid or
/// Markdown, what Diagrams shows. "This file has no Mermaid diagrams."
/// stood for all three, though the link's target or the object could
/// hold diagrams. The reason judges the side Diagrams would draw, the
/// one after the change or, for a file it removed, the one before: a
/// Mermaid file changed from a link to a blank regular file once read as
/// stored as a link.
///
/// Only the literal side stays literal. Where one side of the change is
/// a link or a Git LFS pointer and the other holds Mermaid text, the
/// other draws its diagram, Diagrams opens and the literal side says
/// what it is: an `.mmd` going from a link or a pointer to real Mermaid
/// text read "This file has no Mermaid diagrams.", which was untrue.
#[gpui_kit::test]
async fn diagrams_says_why_a_file_shows_none(cx: &mut gpui_kit::TestAppContext) {
    use std::os::unix::fs::symlink;
    use {draw, git, rendered, tagged_repository, window};
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    let diagram = "flowchart LR\n  A --> B\n";
    // A Git LFS pointer whose object the local store does not hold.
    let pointer = format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize 42\n",
        "a".repeat(64)
    );
    symlink("notes.txt", repo.path().join("was-link.mmd")).unwrap();
    symlink("notes.txt", repo.path().join("gone-link.mmd")).unwrap();
    symlink("notes.txt", repo.path().join("link-to-blank.mmd")).unwrap();
    std::fs::write(repo.path().join("now-link.mmd"), diagram).unwrap();
    std::fs::write(repo.path().join("was-pointer.mmd"), &pointer).unwrap();
    std::fs::write(repo.path().join("pointer-to-blank.mmd"), &pointer).unwrap();
    std::fs::write(repo.path().join("now-pointer.mmd"), diagram).unwrap();
    std::fs::write(repo.path().join("blank-to-link.mmd"), " \n").unwrap();
    std::fs::write(repo.path().join("blank-to-pointer.mmd"), " \n").unwrap();
    git(repo.path(), &["add", "."]);
    git(repo.path(), &["commit", "--quiet", "-m", "Add the sides"]);
    std::fs::remove_file(repo.path().join("blank-to-link.mmd")).unwrap();
    symlink("notes.txt", repo.path().join("blank-to-link.mmd")).unwrap();
    std::fs::write(repo.path().join("blank-to-pointer.mmd"), &pointer).unwrap();
    std::fs::remove_file(repo.path().join("was-link.mmd")).unwrap();
    std::fs::write(repo.path().join("was-link.mmd"), diagram).unwrap();
    std::fs::remove_file(repo.path().join("gone-link.mmd")).unwrap();
    std::fs::remove_file(repo.path().join("link-to-blank.mmd")).unwrap();
    std::fs::write(repo.path().join("link-to-blank.mmd"), " \n").unwrap();
    std::fs::remove_file(repo.path().join("now-link.mmd")).unwrap();
    symlink("notes.txt", repo.path().join("now-link.mmd")).unwrap();
    std::fs::write(repo.path().join("was-pointer.mmd"), diagram).unwrap();
    std::fs::write(repo.path().join("pointer-to-blank.mmd"), " \n").unwrap();
    std::fs::write(repo.path().join("now-pointer.mmd"), &pointer).unwrap();
    std::fs::write(repo.path().join("notes.txt"), "notes\n").unwrap();
    std::fs::write(repo.path().join("blank.mmd"), " \n\n").unwrap();
    std::fs::write(repo.path().join("link.mmd"), "flowchart LR\n  A --> B\n").unwrap();
    std::fs::write(repo.path().join("missing.mmd"), &pointer).unwrap();
    git(repo.path(), &["add", "."]);
    git(repo.path(), &["commit", "--quiet", "-m", "Add files"]);
    let mut files = last_commit_files(&repo);
    let (link, missing, notes) = (
        file_index(&files, "link.mmd"),
        file_index(&files, "missing.mmd"),
        file_index(&files, "notes.txt"),
    );
    let blank = file_index(&files, "blank.mmd");
    let (was_link, now_link, gone_link) = (
        file_index(&files, "was-link.mmd"),
        file_index(&files, "now-link.mmd"),
        file_index(&files, "gone-link.mmd"),
    );
    let (was_pointer, now_pointer) = (
        file_index(&files, "was-pointer.mmd"),
        file_index(&files, "now-pointer.mmd"),
    );
    let (link_to_blank, pointer_to_blank) = (
        file_index(&files, "link-to-blank.mmd"),
        file_index(&files, "pointer-to-blank.mmd"),
    );
    let (blank_to_link, blank_to_pointer) = (
        file_index(&files, "blank-to-link.mmd"),
        file_index(&files, "blank-to-pointer.mmd"),
    );
    // Stored as a link, whose text names its target.
    files[link].new_mode = "120000".into();
    let (host, _root, cx) = window(cx, &repo);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let browser = inspecting(&host, &repo, cx, &files);
    for (name, index, reason) in [
        ("a Mermaid file stored as a link", link, LINKED),
        (
            "a Mermaid file whose LFS object is missing",
            missing,
            NO_LFS_OBJECT,
        ),
        ("a text file", notes, NOT_DIAGRAMS),
        ("a blank Mermaid file", blank, NO_DIAGRAMS),
        ("a link changed to a blank file", link_to_blank, NO_DIAGRAMS),
        (
            "a pointer changed to a blank file",
            pointer_to_blank,
            NO_DIAGRAMS,
        ),
        ("a link the commit removed", gone_link, LINKED),
        ("a blank file changed to a link", blank_to_link, LINKED),
        (
            "a blank file changed to a pointer",
            blank_to_pointer,
            NO_LFS_OBJECT,
        ),
    ] {
        choose(&browser, cx, index);
        assert!(
            browser.read_with(cx, |browser, _| matches!(
                browser.content.as_deref(),
                Some(Content::Text { diagrams: None, .. })
            )),
            "{name}'s text lands, with no diagrams"
        );
        let node = written::get(TEXT_MODES[3].1)
            .unwrap_or_else(|| panic!("Diagrams is drawn for {name}"))
            .node;
        assert!(node.is_disabled(), "Diagrams waits, for {name}");
        assert_eq!(
            node.description(),
            Some(reason),
            "Diagrams says why, for {name}"
        );
    }
    const LINK_SIDE: &str = "This side is stored as a link, which Diagrams never follows; \
                             its stored text is below.";
    const POINTER_SIDE: &str = "This side's Git LFS object is not in the local store, and no \
                                download was attempted; its stored text is below.";
    for (name, index, literal, format, says) in [
        (
            "a link changed to a regular file",
            was_link,
            0,
            "Symbolic link",
            LINK_SIDE,
        ),
        (
            "a pointer changed to a regular file",
            was_pointer,
            0,
            "Git LFS pointer",
            POINTER_SIDE,
        ),
        (
            "a regular file changed to a link",
            now_link,
            1,
            "Symbolic link",
            LINK_SIDE,
        ),
        (
            "a regular file changed to a pointer",
            now_pointer,
            1,
            "Git LFS pointer",
            POINTER_SIDE,
        ),
    ] {
        choose(&browser, cx, index);
        let (kept, drawn) = browser.read_with(cx, |browser, _| {
            let Some(Content::Text {
                diagrams: Some(diagrams),
                ..
            }) = browser.content.as_deref()
            else {
                panic!("{name}: the regular side draws its diagram");
            };
            if literal == 0 {
                (diagrams.old.clone(), diagrams.new.clone())
            } else {
                (diagrams.new.clone(), diagrams.old.clone())
            }
        });
        assert!(
            drawn.pages.len() == 1
                && drawn.pages[0].render.is_some()
                && drawn.pages[0].error.is_none(),
            "{name}: the regular side draws one diagram"
        );
        assert!(
            kept.pages.is_empty() && kept.page_count == 0,
            "{name}: the literal side is never decoded"
        );
        assert!(
            kept.captured.is_none() && kept.system_preview.is_none(),
            "{name}: the literal side offers nothing to open"
        );
        assert_eq!(
            kept.metadata.details,
            [says],
            "{name}: the literal side says what it is"
        );
        cx.update(|_, cx| {
            browser.update(cx, |browser, cx| {
                browser.text_mode = 3;
                cx.notify();
            })
        });
        draw(cx);
        let node = written::get(TEXT_MODES[3].1)
            .unwrap_or_else(|| panic!("Diagrams is drawn for {name}"))
            .node;
        assert!(!node.is_disabled(), "Diagrams opens, for {name}");
        rendered(cx, format!("rich-side-format-{literal}/{format}").leak());
        let reason = written::get(&format!("rich-side-detail-{literal}-0"))
            .unwrap_or_else(|| panic!("{name}: the literal side's reason is written"))
            .node;
        assert_eq!(
            reason.role(),
            Role::Label,
            "{name}: the reason is static text"
        );
        assert_eq!(
            reason.value(),
            Some(says),
            "{name}: assistive technology reads the reason"
        );
        let copy = if format == "Git LFS pointer" {
            "Copy pointer"
        } else {
            "Copy source"
        };
        let side = if literal == 0 { "Before" } else { "After" };
        let control = written::get(&format!("copy-decoded-source-{literal}"))
            .unwrap_or_else(|| panic!("{name}: the literal side's copy control is drawn"))
            .node;
        assert_eq!(
            control.label(),
            Some(format!("{side}: {copy}").as_str()),
            "{name}: the copy control names what it copies"
        );
    }
}
