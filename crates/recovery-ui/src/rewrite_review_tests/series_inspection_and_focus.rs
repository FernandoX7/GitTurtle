use super::*;
use ::core::prelude::v1::test;

/// The series review's unified patch keeps its decorations for the editor's life, and its
/// preview figure counts them along with the presentation they were built from.
#[gpui_kit::test]
async fn series_patch_preview_counts_its_decorations_and_presentation(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.executor().allow_parking();
    let fixture = tempfile::tempdir().unwrap();
    let repository = GitRepository::init(fixture.path().join("repository"), "main").unwrap();
    cx.update(gpui_kit::init);
    let captured: std::rc::Rc<std::cell::RefCell<Option<Entity<SeriesBrowser>>>> =
        Default::default();
    let output = captured.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let browser = cx.new(|cx| {
            SeriesBrowser::new(
                TestRecoveryHost::rc(Some(repository.clone())),
                repository,
                "origin".into(),
                "main".into(),
                window,
                cx,
            )
        });
        *output.borrow_mut() = Some(browser.clone());
        gpui_kit::component::Root::new(browser, window, cx)
    });
    cx.run_until_parked();
    let browser = captured.borrow().as_ref().unwrap().clone();
    cx.update(|window, cx| {
        browser.update(cx, |browser, cx| {
            browser.content = Some(Arc::new(decorated_patch_content()));
            browser.text_mode = 0;
            browser.prepare_editor(window, cx);
            let Some(Content::Text { presentation, .. }) = browser.content.as_deref() else {
                unreachable!()
            };
            let presentation = presentation.retained_bytes();
            let decoration = browser.decoration.clone().expect("kept with the editor");
            let decorated = decoration.retained_bytes();
            assert!(decorated > 0, "a patch with changes has decorations");

            let with = browser.preview_retained_bytes();
            browser.decoration = None;
            let without = browser.preview_retained_bytes();
            assert_eq!(with - without, decorated);
            browser.content = None;
            assert!(without - browser.preview_retained_bytes() >= presentation);

            // A source mode replaces the patch editor and releases its decorations.
            browser.content = Some(Arc::new(decorated_patch_content()));
            browser.decoration = Some(decoration);
            browser.text_mode = 1;
            browser.prepare_editor(window, cx);
            assert!(browser.decoration.is_none());
            browser.clear_content();
            assert_eq!(browser.preview_retained_bytes(), 0);
        })
    });
}

/// An inspected commit's description, beside Back to series in a row
/// pulled before the dialog's text edge, takes the rest of that row and
/// wraps there, at 13 and 18 pt in a 461 × 490 window: a subject longer
/// than the room beside the Button wrapped onto a line of its own, which
/// started at the row's pulled left, 10 px before the text edge at 13 pt
/// and 14 px at 18 pt.
#[gpui_kit::test]
async fn an_inspected_commits_description_wraps_beside_back_to_series(
    cx: &mut gpui_kit::TestAppContext,
) {
    use {draw, set_interface_text_size, tagged_repository, window};
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    let (host, root, cx) = window(cx, &repo);
    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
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
    cx.update(|_, cx| {
        browser.update(cx, |browser, cx| {
            browser.inspecting = true;
            browser.inspect_label = format!(
                "Rewritten 0123456789 · {}",
                "Keep the subject of a rewritten commit whole ".repeat(3)
            );
            cx.notify();
        })
    });
    for interface in [13, 18] {
        set_interface_text_size(cx, &root, interface);
        let back = cx
            .debug_bounds("back-rewrite-series")
            .expect("Back to series");
        let label = cx
            .debug_bounds("rewrite-inspect-label")
            .expect("the inspected commit's description");
        assert!(
            label.left() >= back.right(),
            "at {interface} pt the description at {label:?} starts left of Back to series' \
             right side, {:?}",
            back.right()
        );
        assert!(
            label.size.height > back.size.height,
            "at {interface} pt the description wraps beside the Button: {label:?}"
        );
    }
}

/// The series review over a window of the tagged fixture at 18 pt in a
/// 461 × 490 window, inspecting its last commit, whose one changed file's
/// preview has landed in Patch: the fixture's directory, the window's
/// app, the review and the window.
fn inspected_commit(
    cx: &mut gpui_kit::TestAppContext,
) -> (
    tempfile::TempDir,
    Rc<TestRecoveryHost>,
    Entity<TestWindowRoot>,
    Entity<SeriesBrowser>,
    &mut gpui_kit::VisualTestContext,
) {
    use {draw, git, set_interface_text_size, tagged_repository, window};
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    let notes = repo.path().join("notes.txt");
    for (text, message) in [
        ("first\n", "Add notes"),
        ("second\nthird\n", "Rewrite notes"),
    ] {
        std::fs::write(&notes, text).unwrap();
        git(repo.path(), &["add", "notes.txt"]);
        git(repo.path(), &["commit", "--quiet", "-m", message]);
    }
    // A fresh repository keeps its branch as a loose reference.
    let head = std::fs::read_to_string(repo.path().join(".git/refs/heads/main")).unwrap();
    let files = repo.changes_with_renames(head.trim(), 0).unwrap();
    let (host, root, cx) = window(cx, &repo);
    cx.update(|window, cx| ThemeChoice::Midnight.apply(Some(window), cx));
    cx.simulate_resize(size(px(461.), px(490.)));
    set_interface_text_size(cx, &root, 18);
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
    cx.update(|window, cx| {
        browser.update(cx, |browser, cx| {
            browser.inspecting = true;
            browser.inspect_label = "Rewritten".into();
            browser.files = files;
            browser.file(0, window, cx);
        })
    });
    for _ in 0..400 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(50));
        draw(cx);
        if browser.read_with(cx, |browser, _| browser.content.is_some()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(
        browser.read_with(cx, |browser, _| browser.content.is_some()),
        "the inspected file's preview lands"
    );
    draw(cx);
    (fixture, host, root, browser, cx)
}

/// What holds focus in the inspected commit, for a failure to name.
fn focus_name(browser: &Entity<SeriesBrowser>, cx: &mut gpui_kit::VisualTestContext) -> String {
    cx.update(|window, cx| {
        let browser = browser.read(cx);
        let Some(focused) = window.focused(cx) else {
            return "nothing".into();
        };
        if focused == browser.back {
            return "Back to series".into();
        }
        if browser.text_focus(cx).contains(&focused) {
            return "the preview's editor".into();
        }
        for (id, name) in [
            ("series-files", "the file list's own handle"),
            ("series-file-preview", "the preview's own handle"),
        ] {
            if focused == browser.body.focus(id, cx) {
                return name.into();
            }
        }
        format!("{focused:?}")
    })
}

/// While a commit is inspected at 18 pt in a 461 × 490 window, its file
/// list and its preview lie past the body's fold: Tab and Shift+Tab onto
/// a file's row and into the preview reveal each, in Patch and in After
/// source, and every stop draws a whole ring inside the body, the editor,
/// which draws none of its own, on the preview's 1 px edge. Neither was
/// revealed, so Tab past the text modes landed below the fold with no
/// ring; the list cut its rows' rings on every side, After source ran
/// past the body's right edge, and the editor, focused by Tab, drew no
/// ring at all. A click in the editor focuses it unmarked, the preview's
/// edge in the border's colour, as a click leaves every list.
#[gpui_kit::test]
async fn an_inspected_commits_files_and_preview_scroll_into_view(
    cx: &mut gpui_kit::TestAppContext,
) {
    use draw;
    let (_fixture, _host, root, browser, cx) = inspected_commit(cx);
    let mut failures = Vec::new();
    for (mode, name) in [(0, "Patch"), (2, "After source")] {
        cx.update(|window, cx| {
            browser.update(cx, |browser, cx| {
                browser.text_mode = mode;
                browser.prepare_editor(window, cx);
                cx.notify();
            })
        });
        draw(cx);
        for key in ["tab", "shift-tab"] {
            let mut reached = Vec::new();
            let mut edged = false;
            let mut walked = Vec::new();
            sweep_walk_each(
                &root,
                cx,
                key,
                &format!("the inspected commit's {name} by {key}"),
                18,
                &mut walked,
                &mut |cx, stop, rings| {
                    let (inside, text) = cx.update(|window, cx| {
                        let browser = browser.read(cx);
                        let inside = ["series-files", "series-file-preview"]
                            .into_iter()
                            .filter(|id| browser.body.focus(*id, cx).contains_focused(window, cx))
                            .collect::<Vec<_>>();
                        let text = browser
                            .text_focus(cx)
                            .iter()
                            .any(|focus| focus.is_focused(window));
                        (inside, text)
                    });
                    reached.extend(inside.iter().copied());
                    // The editor, which draws no ring of its own, rings
                    // the preview's 1 px edge, which the walk finds whole.
                    if text {
                        edged = true;
                        let preview = cx.debug_bounds("series-file-preview").expect("the preview");
                        let drawn: Vec<_> = rings.iter().map(|ring| ring.bounds).collect();
                        if !sweep::rings_edge(&drawn, preview) {
                            failures.push(format!(
                                "{stop}: the editor draws no ring on the preview's edge, \
                                 {preview:?}, only {drawn:?}"
                            ));
                        }
                    }
                },
            );
            failures.extend(walked);
            for id in ["series-files", "series-file-preview"] {
                if !reached.contains(&id) {
                    failures.push(format!(
                        "{name} by {key} never focused a control inside {id}"
                    ));
                }
            }
            if !edged {
                failures.push(format!(
                    "{name} by {key} never focused the preview's editor"
                ));
            }
        }
    }
    // Tab onto the source's editor reveals the preview; with the window
    // blurred, a click in the part of it the body shows focuses the
    // editor again, unmarked until a key.
    let editor_focused = |cx: &mut gpui_kit::VisualTestContext| {
        cx.update(|window, cx| {
            browser
                .read(cx)
                .text_focus(cx)
                .iter()
                .any(|focus| focus.is_focused(window))
        })
    };
    for _ in 0..40 {
        if editor_focused(cx) {
            break;
        }
        cx.simulate_keystrokes("tab");
        draw(cx);
    }
    cx.update(|window, cx| window.blur(cx));
    draw(cx);
    let preview = cx.debug_bounds("series-file-preview").expect("the preview");
    let body = cx.debug_bounds("rewrite-review-body").expect("the body");
    let shown = preview.intersect(&body);
    let clicked = shown.size.height > px(20.);
    if clicked {
        cx.simulate_click(shown.center(), Modifiers::none());
        draw(cx);
    }
    let focused = clicked && editor_focused(cx);
    let preview = cx.debug_bounds("series-file-preview").expect("the preview");
    if !clicked {
        failures.push(format!(
            "Tab onto the source's editor leaves the preview, {preview:?}, outside the body, \
             {body:?}, for a click"
        ));
    } else if !focused {
        failures.push(format!(
            "a click in the source leaves focus on {}, not its editor",
            focus_name(&browser, cx)
        ));
    } else if sweep::rings_edge(&outlines_in(cx, |p| p.accent), preview) {
        failures.push(format!(
            "a click in the source rings the preview's edge, {preview:?}, in the accent"
        ));
    } else if !sweep::rings_edge(&outlines_in(cx, |p| p.border), preview) {
        failures.push(format!(
            "after a click in the source the preview's edge, {preview:?}, is not the border's \
             colour"
        ));
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Review messages with both commits shows two editors side by side, at
/// 18 pt in a 461 × 490 window: Tab and Shift+Tab onto either ring that
/// message's text below its heading, never the other's or the whole
/// preview, as Split rings its focused side; one ring around the whole
/// preview for either told nothing as Tab moved between them. A click in
/// a message's text focuses its editor unmarked.
#[gpui_kit::test]
async fn review_messages_ring_the_focused_messages_text(cx: &mut gpui_kit::TestAppContext) {
    use draw;
    const TEXTS: [&str; 2] = ["series-message-0", "series-message-1"];
    let (_fixture, _host, root, browser, cx) = inspected_commit(cx);
    // As Review messages opens them (`inspect_messages`).
    cx.update(|window, cx| {
        browser.update(cx, |browser, cx| {
            browser.clear_content();
            browser.back.focus(window, cx);
            browser.inspect_label = "Original and rewritten commit messages".into();
            browser.messages = Some(
                [
                    "Add notes\n\nThe first notes.",
                    "Rewrite notes\n\nThe second notes.",
                ]
                .map(|message| Some(text::editor(message, "text", None, window, cx))),
            );
            cx.notify();
        })
    });
    draw(cx);
    let editors = |cx: &mut gpui_kit::VisualTestContext| {
        cx.update(|window, cx| {
            let browser = browser.read(cx);
            let messages = browser.messages.as_ref().expect("both messages");
            [0, 1].map(|side| {
                messages[side]
                    .as_ref()
                    .is_some_and(|editor| editor.read(cx).focus_handle(cx).is_focused(window))
            })
        })
    };
    let mut failures = Vec::new();
    for key in ["tab", "shift-tab"] {
        let mut reached = [false; 2];
        let mut walked = Vec::new();
        sweep_walk_each(
            &root,
            cx,
            key,
            &format!("the commit messages by {key}"),
            18,
            &mut walked,
            &mut |cx, stop, rings| {
                let focused = editors(cx);
                let drawn: Vec<_> = rings.iter().map(|ring| ring.bounds).collect();
                for side in 0..2 {
                    let text = cx.debug_bounds(TEXTS[side]).expect("the message's text");
                    let ringed = sweep::rings_edge(&drawn, text);
                    if focused[side] {
                        reached[side] = true;
                        if !ringed {
                            failures.push(format!(
                                "{stop}: message {side}'s editor draws no ring on its text's \
                                 edge, {text:?}, only {drawn:?}"
                            ));
                        }
                    } else if ringed {
                        failures.push(format!(
                            "{stop}: message {side}'s text rings without its editor's focus"
                        ));
                    }
                }
                let preview = cx.debug_bounds("series-file-preview").expect("the preview");
                if sweep::rings_edge(&drawn, preview) {
                    failures.push(format!("{stop}: the whole preview rings, {preview:?}"));
                }
            },
        );
        failures.extend(walked);
        for (side, reached) in reached.into_iter().enumerate() {
            if !reached {
                failures.push(format!("{key} never focused message {side}'s editor"));
            }
        }
    }
    let text = cx
        .debug_bounds(TEXTS[1])
        .expect("the rewritten message's text");
    cx.simulate_click(text.center(), Modifiers::none());
    draw(cx);
    let text = cx
        .debug_bounds(TEXTS[1])
        .expect("the rewritten message's text");
    if !editors(cx)[1] {
        failures.push("a click in the rewritten message leaves its editor unfocused".into());
    } else if sweep::rings_edge(&outlines_in(cx, |p| p.accent), text) {
        failures.push(format!(
            "a click in the rewritten message rings its text, {text:?}, in the accent"
        ));
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// A press on the inspected commit's file list or preview beside their
/// controls, as on the list's room below its rows or on the preview's
/// "Select a file…" line, at 13 pt in a 1280 × 800 window, leaves focus
/// where it was, and the next key shows its ring there: both track a
/// handle no Tab stops on, which such a press focused, so the next key
/// showed no ring anywhere.
#[gpui_kit::test]
async fn a_press_beside_the_inspected_commits_controls_keeps_focus(
    cx: &mut gpui_kit::TestAppContext,
) {
    use {draw, set_interface_text_size};
    let (_fixture, host, root, browser, cx) = inspected_commit(cx);
    cx.simulate_resize(size(px(1280.), px(800.)));
    set_interface_text_size(cx, &root, 13);
    cx.update(|_, cx| browser.update(cx, |browser, _| browser.clear_content()));
    let back = cx.update(|window, cx| {
        let back = browser.read(cx).back.clone();
        back.focus(window, cx);
        host.state
            .borrow()
            .focus_ring
            .as_ref()
            .unwrap()
            .mark(window);
        back
    });
    draw(cx);
    let list = cx.debug_bounds("series-files").expect("the file list");
    let preview = cx.debug_bounds("series-file-preview").expect("the preview");
    let mut failures = Vec::new();
    for (place, at) in [
        (
            "the file list's room below its rows",
            point(list.center().x, list.bottom() - px(6.)),
        ),
        (
            "the preview's line",
            point(preview.left() + px(30.), preview.top() + px(20.)),
        ),
    ] {
        cx.simulate_click(at, Modifiers::none());
        draw(cx);
        cx.simulate_keystrokes("down");
        draw(cx);
        let (kept, ringed) = cx.update(|window, _cx| {
            (
                back.is_focused(window),
                host.state
                    .borrow()
                    .focus_ring
                    .as_ref()
                    .unwrap()
                    .shows(&back),
            )
        });
        if !kept || !ringed {
            failures.push(format!(
                "a press on {place} at {at:?} and a key leave focus on {}, its ring shown: \
                 {ringed}",
                focus_name(&browser, cx)
            ));
            // The next press starts from Back to series again.
            cx.update(|window, cx| back.focus(window, cx));
            draw(cx);
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// An inspected commit's document, in the series review's file box, which
/// keeps 100 px, says why a click on Open in default app opened nothing on
/// one whole line beneath its header's controls, inside the box and the
/// body's view, its whole answer in the line's tooltip, and the page
/// beneath gives way below its minimum for it, at 13 and 18 pt in a
/// 461 × 490 window: the room beneath the header held no line above that
/// minimum, so the line drew none and the click changed nothing on
/// screen. With the text modes' row kept above every preview, the line
/// lay 25.5 px below the view at 13 pt while the body stopped at the
/// window less 250 px, short of the room the dialog's cap leaves it.
#[cfg(target_os = "linux")]
#[gpui_kit::test]
async fn an_inspected_document_says_why_on_one_whole_line(cx: &mut gpui_kit::TestAppContext) {
    use {draw, git, tagged_repository, window};
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    let pdf =
        |text: &str| format!("%PDF-1.4\n% {text}\n1 0 obj\n<<>>\nendobj\ntrailer\n<<>>\n%%EOF\n");
    let document = repo.path().join("document.pdf");
    for (text, message) in [("first", "Add a document"), ("second", "Rewrite it")] {
        std::fs::write(&document, pdf(text)).unwrap();
        git(repo.path(), &["add", "document.pdf"]);
        git(repo.path(), &["commit", "--quiet", "-m", message]);
    }
    // A fresh repository keeps its branch as a loose reference.
    let head = std::fs::read_to_string(repo.path().join(".git/refs/heads/main")).unwrap();
    let files = repo.changes_with_renames(head.trim(), 0).unwrap();
    let (host, _root, cx) = window(cx, &repo);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    for text in [13, 18] {
        let at = format!("the series review at {text} pt in 461 × 490");
        size_to(cx, text, 461., 490.);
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
        // The rewritten commit's files, as Inspect rewritten files lists
        // them, and its document chosen.
        cx.update(|window, cx| {
            browser.update(cx, |browser, cx| {
                browser.inspecting = true;
                browser.inspect_label = "Rewritten".into();
                browser.files = files.clone();
                browser.file(0, window, cx);
            })
        });
        for _ in 0..400 {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(50));
            draw(cx);
            if cx.debug_bounds("system-preview-1").is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        // Where the document's controls lie below the body's view, a
        // person scrolls the body to them before pressing one.
        let body = cx.debug_bounds("rewrite-review-body").expect("the body");
        let control = rendered(cx, "system-preview-1");
        if !lies_in(control, body) {
            scroll_down(
                cx,
                body.origin + point(px(4.), px(4.)),
                ScrollDelta::Pixels(point(px(0.), -body.size.height)),
            );
        }
        system_preview::test_support::a_failed_open_answers_on_one_line(
            cx,
            &at,
            [
                "system-preview-1",
                "system-preview-1/note",
                "rich-sides/body",
            ],
            &["series-file-preview", "rewrite-review-body"],
        );
        cx.update(|window, cx| window.close_dialog(cx));
        draw(cx);
    }
}

/// A click on an inspected document's Open in default app whose control
/// a person scrolled to the body's foot, so only the controls' row of
/// the preview shows, answers where it is seen: the line saying why
/// nothing opened, which lands below the view, is revealed whole by the
/// body's least scroll, with its ring's room, and focus stays on the
/// control, at 18 pt in a 461 × 490 window, where the preview lies below
/// the view as the inspector opens. The line's bounds reached only
/// tests, and it answered out of sight.
#[cfg(target_os = "linux")]
#[gpui_kit::test]
async fn a_failed_open_at_the_bodys_foot_is_revealed(cx: &mut gpui_kit::TestAppContext) {
    use system_preview::test_support::{queue, seen_as_svg};
    use {draw, git, rendered, tagged_repository, window};
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    let pdf =
        |text: &str| format!("%PDF-1.4\n% {text}\n1 0 obj\n<<>>\nendobj\ntrailer\n<<>>\n%%EOF\n");
    let document = repo.path().join("document.pdf");
    for (text, message) in [("first", "Add a document"), ("second", "Rewrite it")] {
        std::fs::write(&document, pdf(text)).unwrap();
        git(repo.path(), &["add", "document.pdf"]);
        git(repo.path(), &["commit", "--quiet", "-m", message]);
    }
    // A fresh repository keeps its branch as a loose reference.
    let head = std::fs::read_to_string(repo.path().join(".git/refs/heads/main")).unwrap();
    let files = repo.changes_with_renames(head.trim(), 0).unwrap();
    let (host, _root, cx) = window(cx, &repo);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    {
        let text = 18;
        let at = format!("the series review at {text} pt in 461 × 490");
        size_to(cx, text, 461., 490.);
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
        cx.update(|window, cx| {
            browser.update(cx, |browser, cx| {
                browser.inspecting = true;
                browser.inspect_label = "Rewritten".into();
                browser.files = files.clone();
                browser.file(0, window, cx);
            })
        });
        for _ in 0..400 {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(50));
            draw(cx);
            if cx.debug_bounds("system-preview-1").is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        // The body scrolled until the controls' row, with its ring's
        // room, ends at the view's foot.
        let room = cx.update(|_, cx| appearance::button_ring_room(cx));
        let scroll = browser.read_with(cx, |browser, _| browser.body.scroll().clone());
        let control = rendered(cx, "system-preview-1");
        let body = rendered(cx, "rewrite-review-body");
        let offset = scroll.offset().y - (control.bottom() + room - body.bottom());
        assert!(
            offset <= px(0.) && -offset <= scroll.max_offset().y,
            "{at}: the body can scroll the control {control:?} to its foot {body:?}"
        );
        scroll.set_offset(point(px(0.), offset));
        draw(cx);
        let (control, body) = (
            rendered(cx, "system-preview-1"),
            rendered(cx, "rewrite-review-body"),
        );
        assert!(
            (control.bottom() + room - body.bottom()).abs() < px(0.5),
            "{at}: the control {control:?} ends the body's view {body:?}"
        );
        queue(Err(seen_as_svg("a PDF document")));
        cx.simulate_click(control.center(), Modifiers::none());
        let pressed = cx.update(|window, cx| window.focused(cx));
        cx.run_until_parked();
        draw(cx);
        let line = rendered(cx, "system-preview-1/note");
        let body = rendered(cx, "rewrite-review-body");
        assert!(
            line.top() >= body.top() + room - px(0.5)
                && line.bottom() + room <= body.bottom() + px(0.5),
            "{at}: the line {line:?} lies whole in the body's view {body:?}, with its \
             ring's room"
        );
        let control = rendered(cx, "system-preview-1");
        assert!(
            lies_in(control, body),
            "{at}: the control {control:?} stays in the body's view {body:?}"
        );
        assert_eq!(
            cx.update(|window, cx| window.focused(cx)),
            pressed,
            "{at}: focus stays where the press put it"
        );
        cx.update(|window, cx| window.close_dialog(cx));
        draw(cx);
    }
}

/// A model the series review shows, an inspected commit's 3D file,
/// focused from the keyboard keeps its canvas's accent ring while the
/// pointer moves over it and away, at 13 pt in a 1,480 × 980 window, as
/// Compare's does: the review's opener carries the window's focus ring
/// (`Opener::ringed_by`), which the canvas asks.
#[cfg(target_os = "linux")]
#[gpui_kit::test]
async fn an_inspected_models_canvas_keeps_its_ring_while_the_pointer_moves(
    cx: &mut gpui_kit::TestAppContext,
) {
    use {draw, git, tagged_repository, window};
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    let model = |scale: &str| format!("v 0 0 0\nv {scale} 0 0\nv 0 {scale} 0\nf 1 2 3\n");
    let shape = repo.path().join("shape.obj");
    for (scale, message) in [("1", "Add a model"), ("2", "Grow it")] {
        std::fs::write(&shape, model(scale)).unwrap();
        git(repo.path(), &["add", "shape.obj"]);
        git(repo.path(), &["commit", "--quiet", "-m", message]);
    }
    let head = std::fs::read_to_string(repo.path().join(".git/refs/heads/main")).unwrap();
    let files = repo.changes_with_renames(head.trim(), 0).unwrap();
    let (host, _root, cx) = window(cx, &repo);
    cx.simulate_resize(size(px(1480.), px(980.)));
    draw(cx);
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
    cx.update(|window, cx| {
        browser.update(cx, |browser, cx| {
            browser.inspecting = true;
            browser.inspect_label = "Rewritten".into();
            browser.files = files;
            browser.file(0, window, cx);
        })
    });
    for _ in 0..400 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(50));
        draw(cx);
        if cx.debug_bounds("model-canvas-1").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    cx.update(|window, cx| ThemeChoice::Midnight.apply(Some(window), cx));
    assert_the_canvas_keeps_its_ring(cx, "model-canvas-1", "the series review");
}

/// An inspected document's comparison takes its open controls' form
/// from its box's width in the frame it is drawn ([`crate::in_frame`]):
/// every frame drawn as the window narrows and widens between 461 and
/// 1,481 px at 13 and 18 pt lays the comparison out as the frame it
/// settles in, and the walk meets After's control labelled and as its
/// icon. Built from the box's width a frame before, the first frame after
/// a resize drew the form of the width before.
#[cfg(target_os = "linux")]
#[gpui_kit::test]
async fn an_inspected_comparison_takes_its_form_in_the_frame_it_is_drawn(
    cx: &mut gpui_kit::TestAppContext,
) {
    use {draw, git, tagged_repository, window};
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    let pdf =
        |text: &str| format!("%PDF-1.4\n% {text}\n1 0 obj\n<<>>\nendobj\ntrailer\n<<>>\n%%EOF\n");
    let document = repo.path().join("document.pdf");
    for (text, message) in [("first", "Add a document"), ("second", "Rewrite it")] {
        std::fs::write(&document, pdf(text)).unwrap();
        git(repo.path(), &["add", "document.pdf"]);
        git(repo.path(), &["commit", "--quiet", "-m", message]);
    }
    let head = std::fs::read_to_string(repo.path().join(".git/refs/heads/main")).unwrap();
    let files = repo.changes_with_renames(head.trim(), 0).unwrap();
    let (host, _root, cx) = window(cx, &repo);
    cx.simulate_resize(size(px(1481.), px(980.)));
    draw(cx);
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
    cx.update(|window, cx| {
        browser.update(cx, |browser, cx| {
            browser.inspecting = true;
            browser.inspect_label = "Rewritten".into();
            browser.files = files;
            browser.file(0, window, cx);
        })
    });
    for _ in 0..400 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(50));
        draw(cx);
        if cx.debug_bounds("system-preview-1").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let met = system_preview::test_support::open_controls_take_their_form_in_the_frame(
        cx,
        "the series review",
        "rewrite-comparison",
    );
    assert_eq!(
        met.into_iter().collect::<Vec<_>>(),
        ["icon", "labelled"],
        "the walk meets both forms"
    );
}

/// A rewritten commit's 3D model and PDF, in the series review's file
/// box, which keeps 100 px at the interface size, keep each side's own
/// header at its floor, one control whole with the larger of its ring's
/// room and the header's padding above and below, beneath which the
/// model or page gives way, and Tab reveals each of the header's
/// controls whole with its ring there, in a 461 × 490 window, at 13 and
/// 18 pt. The floor once counted the ring's room and the padding
/// together, about 6 px more than either needed. The box once kept an
/// unscaled 100 px, as the error box beneath it did, which at 18 pt left
/// the model's side 44 px, less than its header's floor and rule, so the
/// header took the side and the box's clip cut its controls' rings.
#[cfg(target_os = "linux")]
#[gpui_kit::test]
async fn an_inspected_side_header_keeps_its_floor_in_the_file_box(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gitturtle_ui::focus_reveal::tests::control;
    use system_preview::test_support::{Shown, assert_a_header_keeps_its_floor};
    use {draw, git, tagged_repository, window};
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    let pdf =
        |text: &str| format!("%PDF-1.4\n% {text}\n1 0 obj\n<<>>\nendobj\ntrailer\n<<>>\n%%EOF\n");
    let document = repo.path().join("document.pdf");
    let model = repo.path().join("shape.obj");
    for (text, scale, message) in [("first", "2", "Add them"), ("second", "1", "Rewrite them")] {
        std::fs::write(&document, pdf(text)).unwrap();
        std::fs::write(
            &model,
            format!("v 0 0 0\nv {scale} 0 0\nv 0 {scale} 0\nf 1 2 3\n"),
        )
        .unwrap();
        git(repo.path(), &["add", "document.pdf", "shape.obj"]);
        git(repo.path(), &["commit", "--quiet", "-m", message]);
    }
    // A fresh repository keeps its branch as a loose reference.
    let head = std::fs::read_to_string(repo.path().join(".git/refs/heads/main")).unwrap();
    let files = repo.changes_with_renames(head.trim(), 0).unwrap();
    let index = |path: &str| {
        files
            .iter()
            .position(|file| file.path() == std::path::Path::new(path))
            .expect("the commit changes it")
    };
    let (document, model) = (index("document.pdf"), index("shape.obj"));
    let (host, _root, cx) = window(cx, &repo);
    cx.update(|_, cx| appearance::ThemeChoice::Midnight.apply(None, cx));
    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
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
    cx.update(|_, cx| {
        browser.update(cx, |browser, _| {
            browser.inspecting = true;
            browser.inspect_label = "Rewritten".into();
            browser.files = files;
        })
    });
    let open = |cx: &mut gpui_kit::VisualTestContext, index: usize, selector: &'static str| {
        cx.update(|window, cx| browser.update(cx, |browser, cx| browser.file(index, window, cx)));
        for _ in 0..400 {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(50));
            draw(cx);
            if cx.debug_bounds(selector).is_some() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("{selector} never drawn");
    };
    let view = browser.entity_id();
    let mut cameras = vec![control("model-external", 1)];
    cameras.extend((5..10).map(|index| control("model-camera", index)));
    cameras.extend([control("model-views", 1), control("model-link", 1)]);
    open(cx, model, "model-side-1/header");
    for (text, floor) in [(13, 34.), (18, 48.)] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        draw(cx);
        assert_a_header_keeps_its_floor(
            cx,
            &format!("the model's After at {text} pt"),
            (view, "model-side-1"),
            (px(floor), Shown::Floor),
            &control("model-source", 1),
            &cameras,
        );
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    draw(cx);
    open(cx, document, "system-preview-1");
    browser.update(cx, |browser, cx| {
        let Some(Content::Rich(preview)) = browser.content.as_deref() else {
            panic!("a changed PDF is a document comparison");
        };
        browser.content = Some(Arc::new(Content::Rich(
            pdf_view::test_support::paged_comparison(preview),
        )));
        cx.notify();
    });
    draw(cx);
    pdf_view::test_support::drain_pages();
    draw(cx);
    // At 13 pt the narrowest form's run takes a line beneath its
    // heading; at 18 pt it wraps to a second, the "more" menu on its own.
    for (text, floor, shown) in [(13, 41., Shown::FloorOneLine), (18, 57., Shown::Floor)] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        draw(cx);
        for side in [0, 1] {
            // The narrowest header a narrow box's side takes, its run on
            // a line beneath its heading, which scrolls at its floor,
            // from the page number (Previous is unavailable on the first
            // page).
            let controls = ["pdf-forward", "pdf-more"]
                .map(|name| control(name, side))
                .to_vec();
            let name = if side == 0 {
                "pdf-side-0"
            } else {
                "pdf-side-1"
            };
            assert_eq!(
                pdf_view::DRAWN_FORMS.with_borrow(|drawn| drawn.get(&side).copied()),
                Some(pdf_view::HeaderForm::Narrowest),
                "{name} at {text} pt"
            );
            assert_a_header_keeps_its_floor(
                cx,
                &format!("{name} at {text} pt"),
                (view, name),
                (px(floor), shown),
                &control("pdf-page-number", side),
                &controls,
            );
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Return on a commit row of a rewritten series inspects that commit's
/// files, as Return on a History commit loads its files, and the review
/// stays open: the review dialog took the key for its default action,
/// which closed the review before the series list's own Return was
/// reached. Back to series takes the keys from the list the inspector
/// replaces, so Escape goes back to the series, keeping the row, and
/// closes the review from there: left on the list, which is no longer
/// drawn, focus sent Escape to the window's root, where the review never
/// saw it. Driven by the route a person takes: a
/// series captured before its rewrite, the review opened on it, the row
/// chosen with Down and Return and Escape dispatched as keys.
#[gpui_kit::test]
async fn return_on_a_series_row_inspects_its_files_and_escape_closes_the_review(
    cx: &mut gpui_kit::TestAppContext,
) {
    use draw;
    // The newest commit reworded.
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
    let rows = review.read_with(cx, |review, _| {
        review.review.as_ref().map_or(0, |review| review.rows.len())
    });
    assert_eq!(rows, 2, "the rewritten series' two commits");
    assert!(
        cx.update(|window, cx| review.read(cx).focus.is_focused(window)),
        "the loaded series takes the keys"
    );

    cx.simulate_keystrokes("down");
    draw(cx);
    assert_eq!(review.read_with(cx, |review, _| review.selected), 1);
    cx.simulate_keystrokes("enter");
    review.read_with(cx, |review, _| review.worker.wait_idle());
    draw(cx);
    assert!(
        cx.update(|window, cx| window.has_active_dialog(cx)),
        "Return leaves the review open"
    );
    let (inspecting, label, files) = review.read_with(cx, |review, _| {
        (
            review.inspecting,
            review.inspect_label.clone(),
            review
                .files
                .iter()
                .map(|file| file.path().to_string_lossy().into_owned())
                .collect::<Vec<_>>(),
        )
    });
    assert!(inspecting, "Return inspects the selected commit");
    assert!(
        cx.update(|window, cx| review.read(cx).back.is_focused(window)),
        "Back to series takes the keys from the series list it replaces"
    );
    assert!(
        label.starts_with("Rewritten ") && label.ends_with("· fixture notes 2, reworded"),
        "the selected row's rewritten commit: {label:?}"
    );
    assert_eq!(files, ["notes.txt"], "its changed files are listed");
    assert!(
        cx.debug_bounds("series-files").is_some(),
        "the inspector draws its file list"
    );

    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(
        cx.update(|window, cx| window.has_active_dialog(cx)),
        "Escape in the inspector goes back to the series"
    );
    assert_eq!(
        review.read_with(cx, |review, _| (review.inspecting, review.selected)),
        (false, 1),
        "the series keeps its row"
    );
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(
        !cx.update(|window, cx| window.has_active_dialog(cx)),
        "Escape on the series closes the review"
    );
}

/// A held Return on a series row inspects once. Under X11 a held key's
/// repeats arrive as fresh presses, not marked held: the first inspected
/// and moved focus to Back to series, the next pressed it, which focused
/// the list again, the next inspected again, so the review toggled and
/// started and cancelled a changed-files read with every repeat. Back to
/// series acts on a press of its own, once the held one comes up.
#[gpui_kit::test]
async fn a_held_return_on_a_series_row_inspects_once(cx: &mut gpui_kit::TestAppContext) {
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
    enter(cx, true);
    let generation = review.read_with(cx, |review, _| review.generation);
    assert!(
        review.read_with(cx, |review, _| review.inspecting),
        "the press inspects"
    );
    for repeat in 1..=4 {
        enter(cx, true);
        assert_eq!(
            review.read_with(cx, |review, _| (review.inspecting, review.generation)),
            (true, generation),
            "repeat {repeat} of the held Return leaves the inspection as it is"
        );
    }
    enter(cx, false);
    review.read_with(cx, |review, _| review.worker.wait_idle());
    draw(cx);
    assert_eq!(
        review.read_with(cx, |review, _| review.files.len()),
        1,
        "the one read lands"
    );
    enter(cx, true);
    assert!(
        !review.read_with(cx, |review, _| review.inspecting),
        "a press of its own on Back to series goes back to the series"
    );
    enter(cx, true);
    assert!(
        !review.read_with(cx, |review, _| review.inspecting),
        "and its repeats on the series list inspect nothing"
    );
}

/// Return on a row whose commit the rewrite dropped, which has only its
/// original side, inspects that original commit's files: it inspected
/// only a rewritten side, so Return there did nothing.
#[gpui_kit::test]
async fn return_on_a_dropped_commits_row_inspects_its_original(cx: &mut gpui_kit::TestAppContext) {
    use draw;
    // The newest commit dropped.
    let (_fixture, _host, review, cx) =
        rewritten_review(cx, &[&["reset", "--quiet", "--hard", "main~1"]]).await;
    let dropped = review.read_with(cx, |review, _| {
        review.review.as_ref().and_then(|review| {
            review
                .rows
                .iter()
                .position(|row| row.rewritten.is_none() && row.original.is_some())
        })
    });
    let dropped = dropped.expect("a row with only its original side");
    for _ in 0..dropped {
        cx.simulate_keystrokes("down");
    }
    draw(cx);
    assert_eq!(review.read_with(cx, |review, _| review.selected), dropped);
    cx.simulate_keystrokes("enter");
    review.read_with(cx, |review, _| review.worker.wait_idle());
    draw(cx);
    let (inspecting, label, files) = review.read_with(cx, |review, _| {
        (
            review.inspecting,
            review.inspect_label.clone(),
            review
                .files
                .iter()
                .map(|file| file.path().to_string_lossy().into_owned())
                .collect::<Vec<_>>(),
        )
    });
    assert!(inspecting, "Return inspects the dropped commit");
    assert!(
        label.starts_with("Original ") && label.ends_with("· fixture notes 2"),
        "its original side: {label:?}"
    );
    assert_eq!(files, ["notes.txt"], "its changed files are listed");
}

/// The review's body takes the room the dialog's height cap leaves it,
/// measured as the dialog lays out its title, footer and padding: an
/// inspector fills it, the dialog's foot on its cap's, and the series
/// running past it at 18 pt in a 461 × 490 window takes all of it too,
/// at 13 and 18 pt in that window and in a 1,480 × 800 one; the content
/// takes [`content_room`], which the series list keeps its rest from. A
/// window less 250 px once stood for that room, which the body stopped
/// at: at 13 pt in the 461 × 490 window it ended the dialog 53.5 px short
/// of its cap's foot.
#[gpui_kit::test]
async fn the_body_takes_the_room_the_dialog_cap_leaves(cx: &mut gpui_kit::TestAppContext) {
    use {draw, tagged_repository, window};
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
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
    let slack = px(0.5);
    for (text, width, height) in [
        (13, 461., 490.),
        (18, 461., 490.),
        (13, 1480., 800.),
        (18, 1480., 800.),
    ] {
        let at = format!("{text} pt in {width} × {height}");
        size_to(cx, text, width, height);
        let (foot, room) = cx.update(|window, cx| {
            (
                status_bar_top(window) - appearance::DIALOG_MARGIN,
                content_room(window, cx),
            )
        });
        for inspecting in [false, true] {
            let state = if inspecting {
                "inspecting"
            } else {
                "the series"
            };
            cx.update(|_, cx| {
                browser.update(cx, |browser, cx| {
                    browser.inspecting = inspecting;
                    cx.notify();
                })
            });
            // The inspector lays out its final room in the first frame
            // that draws it, and keeps it once everything has settled.
            let frames: &[&str] = if inspecting {
                &["in its first frame", "settled"]
            } else {
                &["settled"]
            };
            for &drawn in frames {
                if drawn == "settled" {
                    draw(cx);
                    draw(cx);
                } else {
                    cx.update(|window, cx| {
                        window.refresh();
                        window.draw(cx).clear(cx);
                    });
                }
                let state = format!("{state}, {drawn}");
                let frame = dialog_frame(cx);
                let content = cx
                    .debug_bounds("rewrite-review-content")
                    .expect("the review's content");
                let body = cx.debug_bounds("rewrite-review-body").expect("the body");
                let scrolls = browser.read_with(cx, |browser, _| {
                    browser.body.scroll().max_offset().y > px(0.)
                });
                if !inspecting && !scrolls {
                    assert!(
                        frame.bottom() <= foot + slack,
                        "{at}: {state} fits its dialog {frame:?} inside its cap's foot {foot:?}"
                    );
                    continue;
                }
                assert!(
                    (frame.bottom() - foot).abs() <= slack,
                    "{at}: {state}'s dialog {frame:?} ends at its cap's foot {foot:?}"
                );
                assert!(
                    (content.size.height - room).abs() <= slack,
                    "{at}: {state}'s content {content:?} takes the room the cap leaves, {room:?}"
                );
                assert!(
                    (body.bottom() - content.bottom()).abs() <= slack,
                    "{at}: {state}'s body {body:?} reaches the content's foot {content:?}"
                );
            }
        }
    }
}

/// A review of `rows` commit pairs that name no commit, opened in
/// `app`'s window, its read landed, with focus on its series.
fn listed_review(
    host: &Rc<TestRecoveryHost>,
    repo: &GitRepository,
    cx: &mut VisualTestContext,
    rows: usize,
) -> Entity<SeriesBrowser> {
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
    let row = gitturtle_core::SeriesRow {
        original: None,
        rewritten: None,
        change: gitturtle_core::SeriesChange::Changed,
        reordered: false,
        ambiguous: false,
    };
    cx.update(|window, cx| {
        browser.update(cx, |browser, cx| {
            browser.review = Some(Arc::new(RewriteReview {
                root: browser.repo.path().to_owned(),
                branch: "main".into(),
                base: String::new(),
                original_head: String::new(),
                rewritten_head: String::new(),
                original: Vec::new(),
                rewritten: Vec::new(),
                rows: vec![row; rows],
            }));
            browser.selected = 0;
            browser.focus.focus(window, cx);
            cx.notify();
        })
    });
    draw(cx);
    browser
}

/// The series list is as tall as the whole rows the content's room
/// holds, inside its 1 px border, at least one, and scrolls by whole
/// rows, its scrollbar cueing the rest: with eight pairs at 13 and 18 pt
/// in a 461 × 490 window and in a 1,480 × 800 one, at the test display's
/// 2× and at 13 pt in the larger window at 1.5× and 1.75× too, every row
/// it draws lies whole inside it as Down selects each row in turn and Up
/// each one back. Cut at the rest of the body's room, at 13 pt in the
/// 461 × 490 window it showed one 70 px row and 13.5 px of the next, and
/// centred the selection between half rows; with a flat 2 px for its
/// border, which layout snaps to a device pixel on each side, it showed
/// a device pixel of the next row at 1.5× and cut one off the last at
/// 1.75×.
#[gpui_kit::test]
async fn the_series_list_shows_whole_rows(cx: &mut gpui_kit::TestAppContext) {
    use {draw, rendered, tagged_repository, window};
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    let (host, _root, cx) = window(cx, &repo);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let rows = 8;
    let browser = listed_review(&host, &repo, cx, rows);
    let slack = px(0.05);
    for (text, width, height, scale) in [
        (13, 461., 490., 2.),
        (18, 461., 490., 2.),
        (13, 1480., 800., 2.),
        (18, 1480., 800., 2.),
        (13, 1480., 800., 1.5),
        (13, 1480., 800., 1.75),
    ] {
        let at = format!("{text} pt in {width} × {height} at {scale}×");
        size_to(cx, text, width, height);
        // A resize takes the test display's 2×, so the scale follows it.
        cx.update(|window, _| window.set_scale_factor(scale));
        draw(cx);
        // The border as layout draws it, a device pixel at 1.5×.
        let border = cx.update(|window, _| window.pixel_snap(px(1.)));
        // From the top, as the review opens.
        cx.update(|window, cx| {
            browser.update(cx, |browser, cx| {
                browser.select(0, window, cx);
                browser
                    .rows_scroll
                    .0
                    .borrow()
                    .base_handle
                    .set_offset(point(px(0.), px(0.)));
            })
        });
        draw(cx);
        let row = cx.update(|window, _| series_row_height(window));
        let list = rendered(cx, "series-focus-list");
        let shown = (list.size.height - border * 2.) / row;
        assert!(
            shown >= 1. && (shown - shown.round()).abs() * f32::from(row) < 0.05,
            "{at}: the list {list:?} holds whole rows of {row:?} inside its border"
        );
        assert!(
            (shown.round() as usize) < rows,
            "{at}: the list shows {shown} of its {rows} rows, which overflow it"
        );
        assert!(
            cx.debug_bounds("rewrite-series-scrollbar").is_some(),
            "{at}: the list's scrollbar cues the rows past its foot"
        );
        let inside = Bounds::from_corners(
            list.origin + point(border, border),
            list.bottom_right() - point(border, border),
        );
        let mut walk = vec!["down"; rows - 1];
        walk.extend(vec!["up"; rows - 1]);
        for (step, key) in walk.into_iter().enumerate() {
            cx.simulate_keystrokes(key);
            draw(cx);
            let selected = browser.read_with(cx, |browser, _| browser.selected);
            let drawn: Vec<_> = (0..rows)
                .filter_map(|index| {
                    let selector: &'static str = format!("series-row-{index}").leak();
                    cx.debug_bounds(selector).map(|bounds| (index, bounds))
                })
                .filter(|(_, bounds)| bounds.intersects(&inside))
                .collect();
            assert!(
                drawn.iter().any(|(index, _)| *index == selected),
                "{at}: after {key} (step {step}) the selected row {selected} is drawn"
            );
            for (index, bounds) in drawn {
                assert!(
                    bounds.top() >= inside.top() - slack
                        && bounds.bottom() <= inside.bottom() + slack,
                    "{at}: after {key} (step {step}) row {index} {bounds:?} lies whole \
                     in the list {inside:?}"
                );
            }
        }
    }
}

/// The selected row stays whole in the series list, by the least scroll,
/// in the first frame after its rows change under it with no key: row 5
/// of eight, selected at 13 pt in a 1,480 × 800 window, where the list
/// shows five rows, row 5 at their foot, stays the row the list shows
/// as the window is tiled to a 461 × 490 half tile, where it shows one,
/// as the text grows to 18 pt there, and as the display's scale goes
/// from 2× to 1.25×, where a row's snapped height goes from 94 to
/// 94.4 px. Only a key revealed it: the half tile's list showed row 1
/// with row 5 selected, and Return inspected a row nobody saw.
#[gpui_kit::test]
async fn the_selected_row_stays_whole_as_its_rows_change(cx: &mut gpui_kit::TestAppContext) {
    use {draw, tagged_repository, window};
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    let (host, _root, cx) = window(cx, &repo);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let rows = 8;
    let browser = listed_review(&host, &repo, cx, rows);
    size_to(cx, 13, 1480., 800.);
    cx.update(|window, cx| browser.update(cx, |browser, cx| browser.select(5, window, cx)));
    draw(cx);
    let shown = cx.update(|window, cx| rows_shown(rows, window, cx));
    assert_eq!(
        rows_seen(cx, rows),
        (6 - shown..6).map(|row| (row, true)).collect::<Vec<_>>(),
        "the larger window's list shows its {shown} whole rows, row 5 at their foot"
    );
    assert!(
        shown > 1,
        "the larger window's list shows more than one row"
    );
    // One frame after each change, which no key follows.
    let frame = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
    };
    cx.simulate_resize(size(px(461.), px(490.)));
    frame(cx);
    assert!(
        shows_only(cx, 5, rows),
        "tiled to 461 × 490, the one-row list shows the selected row 5 whole"
    );
    cx.update(|window, cx| {
        appearance::apply_text_sizes(18, appearance::DEFAULT_CODE_TEXT_SIZE, window, cx);
    });
    frame(cx);
    assert!(
        shows_only(cx, 5, rows),
        "at 18 pt there, the list shows row 5 whole"
    );
    let before = cx.update(|window, _| series_row_height(window));
    cx.update(|window, _| window.set_scale_factor(1.25));
    frame(cx);
    let after = cx.update(|window, _| series_row_height(window));
    assert_ne!(before, after, "the scale changes a row's snapped height");
    assert!(
        shows_only(cx, 5, rows),
        "at 1.25×, the list shows row 5 whole, {after:?} tall"
    );
    assert_eq!(
        browser.read_with(cx, |browser, _| browser.selected),
        5,
        "nothing changed the selection"
    );
}

/// With more than one row shown, the series list keeps the row at its
/// top as a text size changes its rows' height, in the frame that
/// changes them: at row 2 of eight, which is selected, at 13 pt in a
/// 1,480 × 800 window, it is still at row 2 at 18 pt. Its offset is
/// carried over in rows; left in pixels it read as a row nearer the top
/// of the taller rows, and the list moved with no key.
#[gpui_kit::test]
async fn the_series_list_keeps_its_row_as_a_text_size_changes_its_rows(
    cx: &mut gpui_kit::TestAppContext,
) {
    use {draw, tagged_repository, window};
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    let (host, _root, cx) = window(cx, &repo);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let rows = 8;
    let browser = listed_review(&host, &repo, cx, rows);
    size_to(cx, 13, 1480., 800.);
    let before = cx.update(|window, _| series_row_height(window));
    cx.update(|window, cx| {
        browser.update(cx, |browser, cx| {
            browser.select(2, window, cx);
            browser
                .rows_scroll
                .0
                .borrow()
                .base_handle
                .set_offset(point(px(0.), -before * 2.));
        })
    });
    draw(cx);
    let from_row_2 = |shown: usize| (2..2 + shown).map(|row| (row, true)).collect::<Vec<_>>();
    let shown = cx.update(|window, cx| rows_shown(rows, window, cx));
    assert!(shown > 1, "the list shows several rows at 13 pt: {shown}");
    assert_eq!(
        rows_seen(cx, rows),
        from_row_2(shown),
        "the list is at row 2 at 13 pt"
    );
    cx.update(|window, cx| {
        appearance::apply_text_sizes(18, appearance::DEFAULT_CODE_TEXT_SIZE, window, cx);
    });
    // One frame, which no key follows.
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    let after = cx.update(|window, _| series_row_height(window));
    assert_ne!(before, after, "the text size changes a row's height");
    let shown = cx.update(|window, cx| rows_shown(rows, window, cx));
    assert!(shown > 1, "the list shows several rows at 18 pt: {shown}");
    assert_eq!(
        rows_seen(cx, rows),
        from_row_2(shown),
        "at 18 pt, the list keeps row 2 at its top"
    );
    assert_eq!(
        browser.read_with(cx, |browser, _| browser.selected),
        2,
        "nothing changed the selection"
    );
}
