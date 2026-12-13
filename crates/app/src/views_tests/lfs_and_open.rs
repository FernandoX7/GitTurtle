use super::super::*;
use super::helpers::*;
use core::prelude::v1::test;

/// On Linux, Compare offers Open in default app for what the captured
/// bytes are, never for what the file is called: a PDF named like a
/// launcher offers it in its After header, a PNG in its After caption (in
/// the image toolbar's row where the captions cannot hold it beside
/// Before's name) and a text model in its After header, and an ELF stub
/// offers nothing.
///
/// The control lies whole inside the part of its side's header or
/// caption that the preview's clip leaves visible, its focus ring
/// included, in a full window and in the narrowest one, at the default
/// size and at 18 pt: in a 461 × 490 window the image's caption once
/// wrapped the control to a third line below that clip, so it was
/// offered to assistive technology but never drawn, while the caption's
/// own bounds held it. Where its label fits beside the side's
/// name it is labelled; below that width it is its icon alone, the
/// scaled 28 px square, so the content beside it keeps its place: in a
/// 461 × 490 window the PDF header's control read "Open in d" at 13 pt,
/// cut at its column's edge, and the image's ran into the inspector at
/// 18 pt, though the test checked only the window's edge.
#[cfg(target_os = "linux")]
#[gpui::test]
async fn open_in_default_app_follows_content_in_compare(cx: &mut TestAppContext) {
    let pdf = b"%PDF-1.4\n1 0 obj\n<<>>\nendobj\ntrailer\n<<>>\n%%EOF\n";
    let elf = b"\x7fELF\x02\x01\x01\0\0\0\0\0\0\0\0\0\x02\0\x3e\0";
    let obj = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    let png = crate::system_preview::tests::png(None);
    let input = file_commits(&[(
        "media",
        &[
            ("launcher.desktop", pdf),
            ("tool", elf),
            ("picture.png", &png),
            ("shape.obj", obj),
        ],
    )]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    let open = |path: &str, cx: &mut VisualTestContext| {
        let index = app.read_with(cx, |app, _| {
            app.files
                .iter()
                .position(|file| file.path() == std::path::Path::new(path))
                .expect("the commit changes it")
        });
        cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(index, window, cx)));
    };
    // Each offer: its file, its control, the header or caption it sits
    // in, and whether a full window labels it (the model's row also
    // holds Copy source, so it may not).
    let offers = [
        (
            "launcher.desktop",
            "system-preview-1",
            "rich-side-header-1",
            true,
        ),
        (
            "picture.png",
            "image-system-preview-1",
            "image-side-caption-1",
            true,
        ),
        (
            "shape.obj",
            "model-external-1",
            "model-side-header-1",
            false,
        ),
    ];
    for (text, width, height) in [
        (13, 1480., 980.),
        (13, 461., 490.),
        (18, 1480., 980.),
        (18, 461., 490.),
    ] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        let at = format!("{text} pt in {width} × {height}");
        let (square, labelled) = cx.update(|window, _| {
            (
                appearance::ui_size(28.),
                appearance::ui_size(42.)
                    + line_widths(&[("Open in default app", appearance::ui_text(12.))], window),
            )
        });
        for (path, control, area, wide) in offers {
            open(path, cx);
            settle(&app, cx).await;
            assert!(
                cx.debug_bounds("system-preview-0").is_none()
                    && cx.debug_bounds("image-system-preview-0").is_none()
                    && cx.debug_bounds("model-external-0").is_none(),
                "{at}: {path}: Before is absent"
            );
            let bounds = cx
                .debug_bounds(control)
                .unwrap_or_else(|| panic!("{at}: {path} offers the action"));
            // Where the captions cannot hold an image's open control
            // beside Before's name, it stands in the toolbar's row, as a
            // changed image's do (`image_compare::render_tests`).
            let area = if control == "image-system-preview-1"
                && cx.debug_bounds("image-open-controls").is_some()
            {
                "image-toolbar"
            } else {
                area
            };
            let side = cx
                .debug_bounds(area)
                .unwrap_or_else(|| panic!("{at}: {path}: {area}"));
            // The part of the header or caption the preview's clip
            // leaves visible: a caption pushed below it once held its
            // control, which was offered but never drawn.
            let content = cx.debug_bounds("preview-content").unwrap();
            let visible = side.intersect(&content);
            assert!(
                holds_with_ring(visible, bounds),
                "{at}: {path}: {bounds:?} and its ring lie in the visible part {visible:?} of {area} {side:?}"
            );
            assert!(
                side.left() >= content.left() && side.right() <= content.right() + px(0.5),
                "{at}: {path}: {side:?} lies in the preview {content:?}"
            );
            let shows_label = cx
                .debug_bounds(match control {
                    "system-preview-1" => "system-preview-1/rest/text",
                    "image-system-preview-1" => "image-system-preview-1/rest/text",
                    _ => "model-external-1/rest/text",
                })
                .is_some();
            if shows_label {
                assert!(
                    (bounds.size.width - labelled).abs() <= px(1.),
                    "{at}: {path}: labelled, {bounds:?} is {labelled:?} wide"
                );
            } else {
                assert!(
                    (bounds.size.width - square).abs() <= px(0.5)
                        && (bounds.size.height - square).abs() <= px(0.5),
                    "{at}: {path}: its icon alone, {bounds:?} is the {square:?} square"
                );
            }
            let narrow = width < 1000.;
            if narrow || wide {
                assert_eq!(
                    shows_label, !narrow,
                    "{at}: {path}: labelled only where the label fits"
                );
            }
        }
        open("tool", cx);
        settle(&app, cx).await;
        let refused = app.read_with(cx, |app, _| match app.content.as_deref() {
            Some(Content::Rich(preview)) => {
                preview.new.captured.is_some() && preview.new.system_preview.is_none()
            }
            _ => false,
        });
        assert!(refused, "{at}: the ELF stub is captured and offers nothing");
        assert!(cx.debug_bounds("system-preview-1").is_none());
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// In Compare, a Git LFS side over the preview limit or corrupt says
/// which on a line of its own above the comparison and offers no
/// download, the other side still shown; a side whose object is only
/// missing still offers its download beside that line.
#[gpui::test]
async fn a_failing_lfs_side_says_why_above_the_comparison(cx: &mut TestAppContext) {
    use native_accessibility::written;
    use sha2::{Digest, Sha256};
    let oversize = format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize {}\n",
        "e".repeat(64),
        33 * 1024 * 1024
    );
    let oversize_too = format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize {}\n",
        "d".repeat(64),
        34 * 1024 * 1024
    );
    let missing = format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize 42\n",
        "b".repeat(64)
    );
    let body = b"the true text\n";
    let oid = gitturtle_core::lower_hex(Sha256::digest(body));
    let corrupt = format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{oid}\nsize {}\n",
        body.len()
    );
    let after: &[u8] = b"plain after\n";
    let input = file_commits(&[
        (
            "before",
            &[
                ("notes.txt", oversize.as_bytes()),
                ("doc.txt", corrupt.as_bytes()),
                ("two.txt", oversize.as_bytes()),
                ("same.txt", oversize.as_bytes()),
                ("page.md", corrupt.as_bytes()),
            ],
        ),
        (
            "after",
            &[
                ("notes.txt", missing.as_bytes()),
                ("doc.txt", after),
                ("two.txt", corrupt.as_bytes()),
                ("same.txt", oversize_too.as_bytes()),
                ("page.md", b"# After\n"),
            ],
        ),
    ]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    let root = app.read_with(cx, |app, _| {
        app.repository.clone().unwrap().path().to_path_buf()
    });
    let directory = root
        .join(".git/lfs/objects")
        .join(&oid[..2])
        .join(&oid[2..4]);
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join(&oid), b"the wrong one\n").unwrap();
    let index = |path: &str, app: &GitTurtle| {
        app.files
            .iter()
            .position(|file| file.path() == std::path::Path::new(path))
            .expect("the commit changes it")
    };
    let read = |id: &str| written::get(id).map(|written| written.node.value().map(str::to_owned));
    for (path, sentence, shown, offers) in [
        (
            "notes.txt",
            "Before: this Git LFS object is over the 32 MiB preview limit, so its pointer is \
             shown."
                .to_owned(),
            (oversize.as_str(), missing.as_str()),
            true,
        ),
        (
            "doc.txt",
            "Before: the local copy of this Git LFS object is damaged, so its pointer is \
             shown."
                .to_owned(),
            (corrupt.as_str(), "plain after\n"),
            false,
        ),
        // Two sides that fail are one line, however they fail.
        (
            "two.txt",
            "Before: this Git LFS object is over the 32 MiB preview limit. After: the local \
             copy of this Git LFS object is damaged."
                .to_owned(),
            (oversize.as_str(), corrupt.as_str()),
            false,
        ),
        (
            "same.txt",
            "Before and After: both Git LFS objects are over the 32 MiB preview limit, so \
             their pointers are shown."
                .to_owned(),
            (oversize.as_str(), oversize_too.as_str()),
            false,
        ),
    ] {
        let index = app.read_with(cx, |app, _| index(path, app));
        cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(index, window, cx)));
        written::forget();
        settle(&app, cx).await;
        assert_eq!(
            read("lfs-preview-failure"),
            Some(Some(sentence)),
            "{path}: the failing sides say what is wrong"
        );
        assert!(
            cx.debug_bounds("lfs-preview-failure")
                .is_some_and(|line| line.size.height > px(0.)),
            "{path}: its line is drawn"
        );
        assert_eq!(
            read("download-lfs-side-0").is_some() || read("download-lfs-side-1").is_some(),
            offers,
            "{path}: a download is offered only for a missing object"
        );
        app.read_with(cx, |app, _| {
            let Some(Content::Text { old, new, .. }) = app.content.as_deref() else {
                panic!("{path}: the comparison is shown")
            };
            assert_eq!((old.as_str(), new.as_str()), shown, "{path}");
        });
    }

    // Rendered says it in the failing side's own place, so the line
    // gives way there, and comes back on the source tabs.
    let page = app.read_with(cx, |app, _| index("page.md", app));
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(page, window, cx)));
    settle(&app, cx).await;
    for (mode, shown) in [(TextMode::Markdown, false), (TextMode::Unified, true)] {
        written::forget();
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.text_mode = mode;
                app.ensure_editor(window, cx);
                cx.notify();
            })
        });
        settle(&app, cx).await;
        assert_eq!(
            read("lfs-preview-failure").is_some(),
            shown,
            "the line where the side has no words of its own"
        );
    }
}

/// At 18 pt in a 461 × 490 window the sentence for two failing sides
/// takes more lines than the window has to spare: the line gives way to
/// three whole rows of the comparison and scrolls rather than being cut,
/// in Up and Down from the keyboard too, and shows from its top again
/// for the next file that fails.
#[gpui::test]
async fn a_failing_lfs_line_leaves_the_comparison_its_rows_and_scrolls(cx: &mut TestAppContext) {
    use native_accessibility::written;
    use sha2::{Digest, Sha256};
    let oversize = format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize {}\n",
        "e".repeat(64),
        33 * 1024 * 1024
    );
    let missing = format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize 42\n",
        "b".repeat(64)
    );
    let body = b"the true text\n";
    let oid = gitturtle_core::lower_hex(Sha256::digest(body));
    let corrupt = format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{oid}\nsize {}\n",
        body.len()
    );
    let input = file_commits(&[
        (
            "before",
            &[
                ("two.txt", oversize.as_bytes()),
                ("next.txt", oversize.as_bytes()),
                ("notes.txt", oversize.as_bytes()),
                ("older.txt", missing.as_bytes()),
            ],
        ),
        (
            "after",
            &[
                ("two.txt", corrupt.as_bytes()),
                ("next.txt", corrupt.as_bytes()),
                ("notes.txt", missing.as_bytes()),
                ("older.txt", oversize.as_bytes()),
            ],
        ),
    ]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    let root = app.read_with(cx, |app, _| {
        app.repository.clone().unwrap().path().to_path_buf()
    });
    let directory = root
        .join(".git/lfs/objects")
        .join(&oid[..2])
        .join(&oid[2..4]);
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join(&oid), b"the wrong one\n").unwrap();
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(461.), px(490.)));
    let select = |path: &'static str, cx: &mut VisualTestContext| {
        let index = app.read_with(cx, |app, _| {
            app.files
                .iter()
                .position(|file| file.path() == std::path::Path::new(path))
                .expect("the commit changes it")
        });
        cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(index, window, cx)));
    };
    select("two.txt", cx);
    settle(&app, cx).await;
    let rows = (appearance::code_text() * CODE_LINE_HEIGHT).round() * 3.;
    for (mode, comparison) in [
        (TextMode::Unified, "preview-content"),
        (TextMode::Before, "preview-content"),
        (TextMode::Split, "split-text-0"),
    ] {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.text_mode = mode;
                app.ensure_editor(window, cx);
                cx.notify();
            })
        });
        settle(&app, cx).await;
        let shown = cx
            .debug_bounds(comparison)
            .unwrap_or_else(|| panic!("{comparison} is drawn"));
        assert!(
            shown.size.height >= rows,
            "{comparison}: {:?} holds three rows of {rows:?}",
            shown.size.height
        );
        let line = cx
            .debug_bounds("lfs-preview-failure-region")
            .expect("the line's region is drawn");
        assert!(
            line.bottom() <= shown.top(),
            "{comparison}: the line, {line:?}, ends above the comparison, {shown:?}"
        );
        assert!(
            app.read_with(cx, |app, _| app.lfs_failure_line.scroll.max_offset().y) > px(0.),
            "{comparison}: the line scrolls to the rest of its words"
        );
        assert!(
            written::get("lfs-preview-failure")
                .and_then(|line| line.node.value().map(str::to_owned))
                .is_some_and(|words| words.ends_with("is damaged.")),
            "{comparison}: every word is there to read"
        );
    }

    // Tab reaches it while it overflows, and Up and Down then scroll it.
    let offset = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| -app.lfs_failure_line.scroll.offset().y)
    };
    let focused = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| app.read(cx).lfs_failure_line.focus.is_focused(window))
    };
    for _ in 0..60 {
        if focused(cx) {
            break;
        }
        cx.simulate_keystrokes("tab");
        crate::tags::tests::draw(cx);
    }
    assert!(focused(cx), "Tab reaches the line while it overflows");
    cx.simulate_keystrokes("down");
    settle(&app, cx).await;
    assert!(offset(cx) > px(0.), "Down scrolls it");

    // Another file's comparison starts from its top even where its
    // reading lands at the address of the one it replaced, once freed,
    // as a read can (3 of 20 seeds): told apart by that address, it kept
    // the old one's scroll. At that address itself here: the reading
    // shown stays and the file it compares changes.
    let (two, next) = app.read_with(cx, |app, _| {
        let at = |path: &str| {
            app.files
                .iter()
                .position(|file| file.path() == std::path::Path::new(path))
        };
        (at("two.txt").unwrap(), at("next.txt").unwrap())
    });
    cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.selected_file = Some(next);
            cx.notify();
        })
    });
    crate::tags::tests::draw(cx);
    assert_eq!(
        offset(cx),
        px(0.),
        "another comparison at the same address starts at its top"
    );
    cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.selected_file = Some(two);
            cx.notify();
        })
    });
    crate::tags::tests::draw(cx);

    // The next file's words start from their top.
    select("next.txt", cx);
    settle(&app, cx).await;
    assert_eq!(offset(cx), px(0.), "the next sentence starts at its top");

    // A side that offers its download keeps that control pressable and
    // the comparison a whole row: the row's sentence moves to the
    // button, the line gives way, and the comparison ends in its column.
    select("notes.txt", cx);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.text_mode = TextMode::Unified;
            app.ensure_editor(window, cx);
            cx.notify();
        })
    });
    settle(&app, cx).await;
    let button = cx
        .debug_bounds("download-lfs-side-1")
        .expect("After offers its download");
    let comparison = cx
        .debug_bounds("preview-content")
        .expect("the comparison is drawn");
    assert!(
        button.bottom() <= comparison.top(),
        "the button, {button:?}, ends above the comparison, {comparison:?}"
    );
    let (one_row, three_rows) =
        cx.update(|window, _| (comparison_floor(1., window), comparison_rows_floor(window)));
    assert!(
        comparison.size.height >= one_row && comparison.size.height < three_rows,
        "the comparison, {comparison:?}, keeps one whole row, {one_row:?}, beside the Download row"
    );
    let footer = cx
        .debug_bounds("compare-footer")
        .expect("Compare's footer is drawn");
    assert!(
        comparison.bottom() <= footer.top(),
        "the comparison, {comparison:?}, ends above the footer, {footer:?}"
    );
    let toolbar = cx
        .debug_bounds("compare-toolbar")
        .expect("Compare's toolbar is drawn");
    assert!(
        button.right() <= toolbar.right(),
        "the button, {button:?}, stays inside the pane, {toolbar:?}"
    );
    assert!(
        cx.debug_bounds("lfs-preview-download-explanation")
            .is_none(),
        "the row's sentence moved to the button beside a line"
    );
    let node = written::get("download-lfs-side-1").expect("the button is exposed");
    assert_eq!(
        node.node.description(),
        Some(crate::lfs_download::DOWNLOAD_EXPLANATION),
        "the sentence is the button's description"
    );
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.text_mode = TextMode::Split;
            app.ensure_editor(window, cx);
            cx.notify();
        })
    });
    settle(&app, cx).await;
    let button = cx
        .debug_bounds("download-lfs-side-1")
        .expect("Split keeps the button");
    assert!(
        button.right() <= toolbar.right(),
        "Split's button, {button:?}, stays inside the pane, {toolbar:?}"
    );
    // Before's name is the longest the row shows.
    select("older.txt", cx);
    settle(&app, cx).await;
    let button = cx
        .debug_bounds("download-lfs-side-0")
        .expect("Before offers its download");
    assert!(
        button.right() <= toolbar.right(),
        "Before's button, {button:?}, stays inside the pane, {toolbar:?}"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The Download rows the sentence's walk goes through
/// ([`download_sentence_walk`]), in its order: the file compared, the
/// sides its row offers a download for and the interface text size, so
/// one side's download and both sides', each at 18 and 13 pt. Each test
/// of the walk runs a slice of this list ([`DOWNLOAD_SENTENCE_PARTS`]).
const DOWNLOAD_SENTENCE_CASES: [(&str, &[&str], u8); 4] = [
    ("one.txt", &["download-lfs-side-0"], 18),
    ("one.txt", &["download-lfs-side-0"], 13),
    (
        "both.txt",
        &["download-lfs-side-0", "download-lfs-side-1"],
        18,
    ),
    (
        "both.txt",
        &["download-lfs-side-0", "download-lfs-side-1"],
        13,
    ),
];

/// The slices of [`DOWNLOAD_SENTENCE_CASES`] the walk's tests take, each
/// named for the cases it holds.
const ONE_SIDE_AT_18_PT: std::ops::Range<usize> = 0..1;

const ONE_SIDE_AT_13_PT: std::ops::Range<usize> = 1..2;

const BOTH_SIDES_AT_18_PT: std::ops::Range<usize> = 2..3;

const BOTH_SIDES_AT_13_PT: std::ops::Range<usize> = 3..4;

/// Every slice a test of the walk takes, in the list's order. The walk
/// was one test, which on a hosted runner took up to 108.9 s of the
/// 120 s a test may run; a case added to the list goes to the slice with
/// time to spare, or to a new one with a test of its own
/// ([`the_download_sentence_s_walk_takes_each_case_in_one_part`]).
const DOWNLOAD_SENTENCE_PARTS: [std::ops::Range<usize>; 4] = [
    ONE_SIDE_AT_18_PT,
    ONE_SIDE_AT_13_PT,
    BOTH_SIDES_AT_18_PT,
    BOTH_SIDES_AT_13_PT,
];

/// The walk's slices, one after another, are
/// [`DOWNLOAD_SENTENCE_CASES`] whole: each case in one slice, in the
/// list's order, and no slice empty, so a case added to the list that
/// no test takes fails here, and so does one that two tests take.
#[test]
fn the_download_sentence_s_walk_takes_each_case_in_one_part() {
    let taken: Vec<usize> = DOWNLOAD_SENTENCE_PARTS.into_iter().flatten().collect();
    let listed: Vec<usize> = (0..DOWNLOAD_SENTENCE_CASES.len()).collect();
    assert_eq!(
        taken, listed,
        "the slices take each case of the list once, in its order"
    );
    assert!(
        DOWNLOAD_SENTENCE_PARTS.iter().all(|part| !part.is_empty()),
        "a slice with no case would pass having walked nothing"
    );
}

/// A Download row with no failure line draws its sentence only on one
/// line beside its buttons, for one side's download or both, and
/// wherever it would not fit there gives it to each button's tooltip and
/// accessible description, decided in the frame from the measured
/// widths: wrapped inside the pane, at 18 pt in a 461 × 490 window it
/// took three lines above one button and left the comparison 4.5 px, and
/// Split's text none. Across the widths at 18 and 13 pt and scales 2 and
/// 1.2 the comparison keeps a whole row, in Split beneath its whole
/// headings, Compare's footer giving way there first, its words kept in
/// the comparison's description, and only where it would leave no whole
/// row. The sentence first stands at the width where it fits beside the
/// buttons, searched for to the pixel: a pixel narrower, it moves. Walks
/// `cases`, a slice of [`DOWNLOAD_SENTENCE_CASES`], in a window of its
/// own.
async fn download_sentence_walk(
    cases: &[(&'static str, &'static [&'static str], u8)],
    cx: &mut TestAppContext,
) {
    let pointer = |digit: &str| {
        format!(
            "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize 42\n",
            digit.repeat(64)
        )
    };
    let (old, new) = (pointer("b"), pointer("c"));
    let input = file_commits(&[
        (
            "before",
            &[("both.txt", old.as_bytes()), ("one.txt", old.as_bytes())],
        ),
        (
            "after",
            &[("both.txt", new.as_bytes()), ("one.txt", b"plain text\n")],
        ),
    ]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    for &(path, sides, text) in cases {
        cx.update(|window, cx| {
            window.set_scale_factor(2.);
            appearance::apply_text_sizes(text, 12, window, cx)
        });
        cx.simulate_resize(size(px(1800.), px(900.)));
        draw(cx);
        let index = app.read_with(cx, |app, _| {
            app.files
                .iter()
                .position(|file| file.path() == std::path::Path::new(path))
                .expect("the commit changes it")
        });
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.text_mode = TextMode::Unified;
                app.select_file(index, window, cx)
            })
        });
        settle(&app, cx).await;
        for scale in [2.0f32, 1.2] {
            cx.simulate_resize(size(px(1800.), px(900.)));
            cx.update(|window, _| window.set_scale_factor(scale));
            draw(cx);
            draw(cx);
            let at = format!("{path} at {text} pt and scale {scale}");
            assert_eq!(
                cx.update(|window, _| window.scale_factor()),
                scale,
                "{at}: the sentence is measured at the scale asked for"
            );
            let whole = cx
                .debug_bounds(DOWNLOAD_SENTENCE)
                .expect("with the room, the row says why");
            let sentence = (whole.size.width, whole.size.height);
            for width in [461., 990., 1519.] {
                for mode in [TextMode::Unified, TextMode::Split] {
                    let shown = (width, scale, mode);
                    let (drawn, ..) = download_row_at(&app, cx, shown, sides, sentence, &at).await;
                    assert!(
                        width > 461. || !drawn,
                        "{at}: in a 461 px window the sentence moves"
                    );
                }
            }
            // The narrowest window, to the pixel, whose row draws
            // the sentence, and the room on both sides of it.
            let (mut narrower, mut wider) = (461., 1800.);
            while wider - narrower > 1. {
                let width = ((narrower + wider) / 2.0f32).floor();
                let shown = (width, scale, TextMode::Unified);
                let (drawn, ..) = download_row_at(&app, cx, shown, sides, sentence, &at).await;
                if drawn {
                    wider = width;
                } else {
                    narrower = width;
                }
            }
            for mode in [TextMode::Unified, TextMode::Split] {
                let shown = (narrower, scale, mode);
                let (moved, short, need) =
                    download_row_at(&app, cx, shown, sides, sentence, &at).await;
                let shown = (wider, scale, mode);
                let (stands, room, _) =
                    download_row_at(&app, cx, shown, sides, sentence, &at).await;
                assert!(
                    !moved && stands && short < need && need <= room + px(1e-3),
                    "{at}: the sentence first fits, {need:?}, at {wider} px, in \
                     {room:?}, and moves at {narrower} px, in {short:?}"
                );
            }
        }
    }
    cx.update(|window, cx| {
        window.set_scale_factor(2.);
        appearance::apply_text_sizes(13, 12, window, cx);
    });
}

/// [`download_sentence_walk`] for one side's download at 18 pt
/// ([`ONE_SIDE_AT_18_PT`]).
#[gpui::test]
async fn a_download_row_s_sentence_stands_on_one_line_beside_its_buttons_for_one_side_at_18_pt(
    cx: &mut TestAppContext,
) {
    download_sentence_walk(&DOWNLOAD_SENTENCE_CASES[ONE_SIDE_AT_18_PT], cx).await;
}

/// [`download_sentence_walk`] for one side's download at 13 pt
/// ([`ONE_SIDE_AT_13_PT`]).
#[gpui::test]
async fn a_download_row_s_sentence_stands_on_one_line_beside_its_buttons_for_one_side_at_13_pt(
    cx: &mut TestAppContext,
) {
    download_sentence_walk(&DOWNLOAD_SENTENCE_CASES[ONE_SIDE_AT_13_PT], cx).await;
}

/// [`download_sentence_walk`] for both sides' downloads at 18 pt
/// ([`BOTH_SIDES_AT_18_PT`]).
#[gpui::test]
async fn a_download_row_s_sentence_stands_on_one_line_beside_its_buttons_for_both_sides_at_18_pt(
    cx: &mut TestAppContext,
) {
    download_sentence_walk(&DOWNLOAD_SENTENCE_CASES[BOTH_SIDES_AT_18_PT], cx).await;
}

/// [`download_sentence_walk`] for both sides' downloads at 13 pt
/// ([`BOTH_SIDES_AT_13_PT`]).
#[gpui::test]
async fn a_download_row_s_sentence_stands_on_one_line_beside_its_buttons_for_both_sides_at_13_pt(
    cx: &mut TestAppContext,
) {
    download_sentence_walk(&DOWNLOAD_SENTENCE_CASES[BOTH_SIDES_AT_13_PT], cx).await;
}

/// A Download row's sentence follows a change of text size, then of
/// file, beneath a row already drawn: one window shows one side's
/// download at 18 pt, then at 13 pt, then both sides' at 13 pt, rows of
/// [`DOWNLOAD_SENTENCE_CASES`] in the walk's order, each checked as the
/// walk checks a row ([`download_row_at`]), in Diff and in Split, in a
/// window `WIDTH` wide, where the sentence's place differs at each step:
/// it moves at 18 pt, stands at 13 pt and moves again beside both sides'
/// buttons. The walk was one test in one window, its 13 pt rows drawn
/// after its 18 pt ones; each of its four tests now opens a window of
/// its own at one text size, where a width the row kept from another
/// text size (`lfs_download::row_text_width`) is never read, so a row
/// that kept one passes all four.
#[gpui::test]
async fn a_download_row_s_sentence_follows_a_text_size_change_in_one_window(
    cx: &mut TestAppContext,
) {
    // Between the windows where one side's sentence first fits at 13 pt,
    // 861 px, and where both sides' does, 1,017 px; at 18 pt one side's
    // first fits at 1,192 px.
    const WIDTH: f32 = 940.;
    const SCALE: f32 = 2.;
    let steps = [ONE_SIDE_AT_18_PT, ONE_SIDE_AT_13_PT, BOTH_SIDES_AT_13_PT]
        .into_iter()
        .flatten()
        .map(|case| DOWNLOAD_SENTENCE_CASES[case]);
    let (_fixture, app, cx) = lone_download_row_window(cx).await;
    let mut earlier = None;
    for (path, sides, text) in steps {
        // As the walk opens a row: the text size first, drawn with the
        // room the sentence takes whole, then the file.
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(1800.), px(900.)));
        cx.update(|window, _| window.set_scale_factor(SCALE));
        draw(cx);
        app.update(cx, |app, _| app.text_mode = TextMode::Unified);
        lone_download_row_select(&app, path, cx);
        settle(&app, cx).await;
        draw(cx);
        draw(cx);
        let at = format!("{path} at {text} pt and scale {SCALE}");
        assert_eq!(
            cx.update(|window, _| window.scale_factor()),
            SCALE,
            "{at}: the sentence is measured at the scale asked for"
        );
        let whole = cx
            .debug_bounds(DOWNLOAD_SENTENCE)
            .expect("with the room, the row says why");
        let sentence = (whole.size.width, whole.size.height);
        let shown = (WIDTH, SCALE, TextMode::Unified);
        let (stands, ..) = download_row_at(&app, cx, shown, sides, sentence, &at).await;
        let shown = (WIDTH, SCALE, TextMode::Split);
        download_row_at(&app, cx, shown, sides, sentence, &at).await;
        assert_ne!(
            Some(stands),
            earlier,
            "{at}: a {WIDTH} px window tells each step's row from the one before, the \
             sentence standing in one and not in the other"
        );
        earlier = Some(stands);
    }
    cx.update(|window, cx| {
        window.set_scale_factor(2.);
        appearance::apply_text_sizes(13, 12, window, cx);
    });
}

/// The window the lone Download row's sections open, each test its own:
/// History on a commit that changes `both.txt`, an LFS pointer before
/// and after, and `one.txt`, a pointer before and plain text after, so
/// Compare offers both sides' downloads for one and Before's for the
/// other, with no failure line.
async fn lone_download_row_window(
    cx: &mut TestAppContext,
) -> (tempfile::TempDir, Entity<GitTurtle>, &mut VisualTestContext) {
    let pointer = |digit: &str| {
        format!(
            "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize 42\n",
            digit.repeat(64)
        )
    };
    let (old, new) = (pointer("b"), pointer("c"));
    let input = file_commits(&[
        (
            "before",
            &[("both.txt", old.as_bytes()), ("one.txt", old.as_bytes())],
        ),
        (
            "after",
            &[("both.txt", new.as_bytes()), ("one.txt", b"plain text\n")],
        ),
    ]);
    history_window_from(cx, &input).await
}

/// Opens the changed file at `path` in Compare, for the lone Download
/// row's sections.
fn lone_download_row_select(app: &Entity<GitTurtle>, path: &str, cx: &mut VisualTestContext) {
    let index = app.read_with(cx, |app, _| {
        app.files
            .iter()
            .position(|file| file.path() == std::path::Path::new(path))
            .expect("the commit changes it")
    });
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(index, window, cx)));
}

/// Shows the comparison in `mode`, for the lone Download row's sections.
fn lone_download_row_mode(app: &Entity<GitTurtle>, mode: TextMode, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.text_mode = mode;
            app.ensure_editor(window, cx);
            cx.notify();
        })
    });
}

/// Beside a Download row alone Diff, Before, After and Split give way
/// in one order: the sentence, then Compare's footer, its words kept in
/// the comparison's description, then the buttons' word "Download", the
/// footer coming back where the room then holds it with a whole row, and
/// the stack last ([`download_order`]). In a 461 px wide window one
/// button leaves a whole row, beneath Split's headings, down to 440 px
/// at 13 and 18 pt; beside both sides' buttons, which stack there with
/// their word or without it, Diff, Before and After keep it down to
/// 460 px and Split its headings and a row down to 490 px at 18 pt, 440
/// and 480 px at 13 pt. At 18 pt both sides' stacked buttons and the
/// footer left Diff none at 440 px. The first of the three sections that
/// were one test; the order as the room shrinks is
/// [`lone_download_row_s_order`] and the sentence stood by a measurement
/// [`lone_download_row_s_stood_sentence`].
async fn lone_download_row_at_461_px(app: Entity<GitTurtle>, cx: &mut VisualTestContext) {
    let select = |path: &str, cx: &mut VisualTestContext| lone_download_row_select(&app, path, cx);
    let mode = |mode: TextMode, cx: &mut VisualTestContext| lone_download_row_mode(&app, mode, cx);
    for path in ["both.txt", "one.txt"] {
        select(path, cx);
        settle(&app, cx).await;
        for text in [18, 13] {
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            for scale in [2.0f32, 1.2] {
                let device = px(1. / scale);
                for height in [490., 480., 460., 440.] {
                    cx.simulate_resize(size(px(461.), px(height)));
                    cx.update(|window, _| window.set_scale_factor(scale));
                    for (shown, name) in [
                        (TextMode::Unified, "Diff"),
                        (TextMode::Before, "Before"),
                        (TextMode::After, "After"),
                        (TextMode::Split, "Split"),
                    ] {
                        let at =
                            format!("{path}, {text} pt, 461 × {height}, scale {scale}, {name}");
                        let group = if shown == TextMode::Split {
                            "split-comparison"
                        } else {
                            "text-comparison"
                        };
                        COMPACT_LABELS.with(|labels| {
                            let mut labels = labels.borrow_mut();
                            labels.remove(group);
                            labels.remove("download-lfs-row");
                        });
                        mode(shown, cx);
                        settle(&app, cx).await;
                        assert_eq!(
                            cx.update(|window, _| window.scale_factor()),
                            scale,
                            "{at}: drawn at the scale asked for"
                        );
                        let row = cx.update(|window, _| comparison_floor(1., window));
                        let comparison = cx
                            .debug_bounds("preview-content")
                            .expect("the comparison is drawn");
                        let fit = (shown == TextMode::Split).then(|| split_headings(&app, cx, &at));
                        let text_rows = if fit.is_some() {
                            cx.debug_bounds("split-text-0")
                                .expect("Split's Before text")
                        } else {
                            comparison
                        };
                        let button = cx
                            .debug_bounds("download-lfs-side-0")
                            .expect("Before offers its download");
                        let footer = cx.debug_bounds("compare-footer");
                        let status = cx.debug_bounds("status-bar").expect("the status bar");
                        let below = footer.unwrap_or(comparison);
                        assert!(
                            button.bottom() <= comparison.top() + device / 2.
                                && below.bottom() <= status.top() + device / 2.,
                            "{at}: {comparison:?} stands beneath {button:?} and above \
                             {status:?}"
                        );
                        // Where both sides' buttons stack with their word
                        // or without it, as in Compare's 243.5 px column
                        // at 18 pt, the comparison keeps its row down to
                        // 460 px, Split's headings giving way before it,
                        // and Split its headings and a row down to 490 px,
                        // and at 13 pt down to 440 and 480 px, as
                        // DESIGN.md says, and below that the comparison
                        // takes what remains with the footer gone.
                        let stacked = cx
                            .debug_bounds("download-lfs-side-1")
                            .is_some_and(|after| after.top() >= button.bottom() - device / 2.);
                        // The heights measured, at scales 2 and 1.2.
                        let (floor, whole) = if text == 18 {
                            (460., 490.)
                        } else {
                            (440., 480.)
                        };
                        assert!(
                            fit.is_none_or(|fit| fit == crate::split_diff::Headings::Whole)
                                || (stacked && height < whole),
                            "{at}: Split's headings, {fit:?}, stand whole above a row \
                             beside one button and down to {whole} px beside two"
                        );
                        if stacked && height < floor {
                            if text_rows.size.height < row - device / 2. {
                                assert!(
                                    footer.is_none() && below.bottom() >= status.top() - device,
                                    "{at}: the footer gone, beneath stacked buttons \
                                     {comparison:?} takes what remains above {status:?}"
                                );
                            }
                        } else {
                            assert!(
                                text_rows.size.height >= row - device / 2.,
                                "{at}: {text_rows:?} keeps a whole row, {row:?}"
                            );
                        }
                        let (short, ..) = download_order(cx, &at, shown == TextMode::Split);
                        if footer.is_none() {
                            let words =
                                COMPACT_LABELS.with(|labels| labels.borrow().get(group).cloned());
                            assert!(
                                words.is_some_and(|words| words.contains("Modified")),
                                "{at}: the description keeps the footer's words"
                            );
                        }
                        if path == "both.txt" && text == 18 && scale == 2. && name == "Diff" {
                            // The footer stays down to 480 px and gives
                            // way below; the word, which would not let the
                            // buttons share a line here, stays.
                            assert_eq!(
                                (short, footer.is_some()),
                                (false, height >= 480.),
                                "{at}: the word and the footer give way in order"
                            );
                        }
                    }
                }
            }
        }
    }
}

/// Each step of the order a lone Download row and the comparison give
/// way in ([`download_order`]) as the window shortens, in wider windows
/// at 18 pt and both scales: the steps follow in order, none coming
/// back, and every step is met among the walk's windows, which is asked
/// of them all together, so the walk stays whole in one test. The second
/// of the three sections that were one test.
async fn lone_download_row_s_order(app: Entity<GitTurtle>, cx: &mut VisualTestContext) {
    let select = |path: &str, cx: &mut VisualTestContext| lone_download_row_select(&app, path, cx);
    let mode = |mode: TextMode, cx: &mut VisualTestContext| lone_download_row_mode(&app, mode, cx);
    // Where the buttons stack with their word and share a line without
    // it, wider windows at 18 pt, each step of the order as the window
    // shortens, and never back: the footer gives way, then the word,
    // the footer coming back beside the shorter row wherever the room
    // holds it with a whole row (at scale 1.2 in an 829 × 490 window
    // Split once left the footer out with 122.5 px for its headings, a
    // row and the footer's 33.33).
    select("both.txt", cx);
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    let mut seen = [0; 4];
    for scale in [2.0f32, 1.2] {
        for (shown, name) in [(TextMode::Unified, "Diff"), (TextMode::Split, "Split")] {
            mode(shown, cx);
            settle(&app, cx).await;
            for width in [560., 829.] {
                // Each step met and the room the row with its word
                // would leave, which orders them.
                let mut steps = Vec::new();
                let mut probed = std::collections::BTreeMap::new();
                let mut probe = |cx: &mut VisualTestContext,
                                 height: u32,
                                 probed: &mut std::collections::BTreeMap<u32, usize>|
                 -> usize {
                    if let Some(&step) = probed.get(&height) {
                        return step;
                    }
                    let at = format!("both.txt, 18 pt, {width} × {height}, scale {scale}, {name}");
                    COMPACT_LABELS.with(|labels| labels.borrow_mut().remove("download-lfs-row"));
                    cx.simulate_resize(size(px(width), px(height as f32)));
                    cx.update(|window, _| window.set_scale_factor(scale));
                    draw(cx);
                    assert_eq!(
                        cx.update(|window, _| window.scale_factor()),
                        scale,
                        "{at}: drawn at the scale asked for"
                    );
                    let (short, footer, room) = download_order(cx, &at, shown == TextMode::Split);
                    let step = match (short, footer) {
                        (false, true) => 0,
                        (false, false) => 1,
                        (true, true) => 2,
                        (true, false) => 3,
                    };
                    seen[step] += 1;
                    steps.push((room, step, at));
                    probed.insert(height, step);
                    step
                };
                // Recursively bisect every transition in `360..=680` where
                // `step` changes, preserving exact boundary coverage.
                let mut stack = vec![(360u32, 680u32)];
                while let Some((lo, hi)) = stack.pop() {
                    let s_lo = probe(cx, lo, &mut probed);
                    let s_hi = probe(cx, hi, &mut probed);
                    if s_lo != s_hi && hi - lo > 1 {
                        let mid = lo + (hi - lo) / 2;
                        stack.push((mid, hi));
                        stack.push((lo, mid));
                    }
                }
                // As the room shrinks the steps follow in order, none
                // coming back.
                steps.sort_by(|a, b| f32::from(b.0).total_cmp(&f32::from(a.0)));
                for pair in steps.windows(2) {
                    assert!(
                        pair[1].1 >= pair[0].1,
                        "{}: step {} follows step {} of {}",
                        pair[1].2,
                        pair[1].1,
                        pair[0].1,
                        pair[0].2
                    );
                }
            }
        }
    }
    assert!(
        seen.iter().all(|&seen| seen > 0),
        "every step of the order is met: {seen:?}"
    );
}

/// A Download row's sentence, stood beside its buttons by a measurement
/// that disagrees with layout, ends inside the pane, where without a
/// bound its one line ran past the pane's edge. The third of the three
/// sections that were one test.
async fn lone_download_row_s_stood_sentence(app: Entity<GitTurtle>, cx: &mut VisualTestContext) {
    let select = |path: &str, cx: &mut VisualTestContext| lone_download_row_select(&app, path, cx);
    let mode = |mode: TextMode, cx: &mut VisualTestContext| lone_download_row_mode(&app, mode, cx);
    // Stood beside its button whatever they measure, the sentence ends
    // inside the pane, beside the button, which keeps its line.
    crate::lfs_download::SENTENCE_FITS.set(Some(true));
    select("one.txt", cx);
    mode(TextMode::Unified, cx);
    // In a 1,000 px window, whose pane holds the button with room to
    // spare but not the sentence beside it: in a 461 px one the button
    // alone fills the row, so no measurement stands the sentence there.
    cx.update(|window, cx| {
        window.set_scale_factor(2.);
        appearance::apply_text_sizes(18, 12, window, cx)
    });
    cx.simulate_resize(size(px(1000.), px(680.)));
    settle(&app, cx).await;
    draw(cx);
    draw(cx);
    let pane = cx.debug_bounds("compare-toolbar").expect("the pane");
    let inset = cx.update(|window, _| window.pixel_snap(window.rem_size() * 0.75));
    let sentence = cx
        .debug_bounds(DOWNLOAD_SENTENCE)
        .expect("the sentence is stood beside the buttons");
    let button = cx
        .debug_bounds("download-lfs-side-0")
        .expect("Before offers its download");
    let comparison = cx
        .debug_bounds("preview-content")
        .expect("the comparison is drawn");
    let row = cx.update(|window, _| comparison_floor(1., window));
    crate::lfs_download::SENTENCE_FITS.set(None);
    assert_eq!(
        cx.update(|window, _| window.scale_factor()),
        2.,
        "the sentence is stood at the test display's own scale"
    );
    assert!(
        sentence.right() <= pane.right() - inset + px(0.5),
        "{sentence:?} ends inside the pane, {pane:?}"
    );
    // On the sentence's line, centred on it as the row centres its
    // items: in a row that wrapped, the button went beneath the
    // sentence where measurement and layout disagreed.
    assert!(
        (button.center().y - sentence.center().y).abs() <= px(0.5)
            && button.left() >= sentence.right()
            && button.right() <= pane.right() - inset + px(0.5),
        "{button:?} keeps the sentence's line, beside {sentence:?}, inside {pane:?}"
    );
    assert!(
        comparison.size.height >= row - px(0.25),
        "{comparison:?} keeps its row, {row:?}"
    );
}

/// The lone Download row in a 461 px wide window
/// ([`lone_download_row_at_461_px`]) and then its sentence stood by a
/// measurement ([`lone_download_row_s_stood_sentence`]): the first and
/// the third section of what was one test, in its order.
#[gpui::test]
async fn a_download_row_alone_keeps_its_sentence_in_the_pane_and_a_row_below_in_the_461_px_walk_and_the_stood_sentence(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, cx) = lone_download_row_window(cx).await;
    lone_download_row_at_461_px(app.clone(), cx).await;
    lone_download_row_s_stood_sentence(app, cx).await;
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The lone Download row's order as the room shrinks
/// ([`lone_download_row_s_order`]): the second section of what was one
/// test, whole, both scales feeding its "every step of the order is
/// met".
#[gpui::test]
async fn a_download_row_alone_keeps_its_sentence_in_the_pane_and_a_row_below_in_the_order_walk(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, cx) = lone_download_row_window(cx).await;
    lone_download_row_s_order(app, cx).await;
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Beside a Download row, Compare measures the heights its region lays
/// the row, its form without the buttons' word, the review options and
/// a working file's reason out at only where what they follow from
/// changes (`GitTurtle::download_heights`): each frame of a scroll
/// builds the row once, in the form it draws, and lays nothing out to
/// measure, and each step measures them again in the frame that draws
/// it, and nothing in the frame after. Each part of `DownloadHeightsKey`
/// has a step that changes it alone: a new width, the `column`; a new
/// device scale, `scale`; a new interface font at the same size,
/// `line`; a download that starts, the `row`'s write; new review
/// options, `review`; another file's row, the `row`'s Downloads; a
/// failing side's line above the row, the `row`'s line; and a working
/// file's reason beneath its text, `reason`. A new text size changes
/// the `line` and the `column` together. The `row`'s Quick source never
/// changes alone in the region, where `review` is drawn exactly where
/// it is not Quick source.
/// Measured in every frame, the region built the row four times and
/// laid three elements out to measure them, which cost each Compare
/// frame 142–177 µs of the UI thread's time in a release build
/// (2026-11-10).
#[gpui::test]
async fn a_download_row_s_region_measures_only_when_what_it_follows_from_changes(
    cx: &mut TestAppContext,
) {
    use crate::in_frame::probe;
    // A GPUI test's seeds share the thread and the heights it keeps.
    forget_download_heights();
    let pointer = format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize 42\n",
        "b".repeat(64)
    );
    let text: String = (0..400)
        .map(|line| format!("asset line {line}\n"))
        .collect();
    // A file whose objects are missing on both sides, whose row offers
    // two Downloads.
    let both = |object: char| {
        format!(
            "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize 42\n",
            object.to_string().repeat(64)
        )
    };
    let (both_before, both_after) = (both('c'), both('d'));
    // A file whose Before side's object is missing and whose After
    // side's object is there, until the test damages it.
    let half_before = both('e');
    let half_body = b"the half that is here\n";
    let half_after = lfs_pointer(half_body);
    // A tracked pointer whose object is missing, which the working tree
    // changes.
    let tracked = both('f');
    let input = file_commits(&[
        (
            "before",
            &[
                ("asset.txt", pointer.as_bytes()),
                ("both.txt", both_before.as_bytes()),
                ("half.txt", half_before.as_bytes()),
                ("work.txt", tracked.as_bytes()),
            ],
        ),
        (
            "after",
            &[
                ("asset.txt", text.as_bytes()),
                ("both.txt", both_after.as_bytes()),
                ("half.txt", half_after.as_bytes()),
            ],
        ),
    ]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    let root = app.read_with(cx, |app, _| {
        app.repository.clone().unwrap().path().to_path_buf()
    });
    let half_object = store_lfs_object(&root, half_body);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    hold_quiet_reads_for_test(&app, cx);
    cx.simulate_resize(size(px(1480.), px(973.)));
    let index = app.read_with(cx, |app, _| {
        app.files
            .iter()
            .position(|file| file.path() == std::path::Path::new("asset.txt"))
            .expect("the commit changes asset.txt")
    });
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.text_mode = TextMode::Unified;
            app.select_file(index, window, cx)
        })
    });
    settle(&app, cx).await;
    assert!(
        app.read_with(cx, |app, _| app.lfs_download_offered()),
        "asset.txt's Before side, a pointer whose object is not local, offers Download"
    );
    probe::watch();
    let mut work = region_work();
    let editor = app.read_with(cx, |app, _| {
        app.patch_editor.clone().expect("Diff's editor")
    });
    let offset =
        |cx: &mut VisualTestContext| editor.read_with(cx, |editor, _| editor.scroll_offset().y);
    type Work<'a> = &'a mut dyn FnMut() -> (usize, usize, usize);
    // Wheel notches over the text, each a frame that changes nothing
    // the heights follow from.
    let scroll = |cx: &mut VisualTestContext, at: &str, work: Work<'_>| {
        let position = cx
            .debug_bounds("preview-content")
            .expect("the comparison is drawn")
            .center();
        for notch in 0..4 {
            cx.update(|window, cx| window.simulate_next_frame(cx));
            cx.run_until_parked();
            work();
            let before = offset(cx);
            cx.update(|window, cx| {
                window.dispatch_event(
                    gpui_kit::PlatformInput::Scroll(gpui_kit::ScrollEvent {
                        position,
                        delta: gpui_kit::ScrollDelta::Lines(point(0., -3.)),
                        modifiers: gpui_kit::Modifiers::default(),
                        touch_phase: gpui_kit::TouchPhase::Moved,
                        source: Default::default(),
                    }),
                    cx,
                );
            });
            cx.run_until_parked();
            let (rows, measures, drawn) = work();
            assert_ne!(offset(cx), before, "{at}: notch {notch} scrolls the text");
            assert_eq!(
                (rows, measures, drawn),
                (1, 0, 1),
                "{at}: notch {notch}'s frame builds the row once and measures nothing"
            );
        }
    };
    work();
    scroll(cx, "1480 × 973 at 13 pt", &mut work);
    // Each change measures again, in the frame that draws it, the two
    // forms of the row among what it lays out to measure; the frames
    // after it measure nothing.
    let changes = |at: &str, work: Work<'_>| {
        let (rows, measures, drawn) = work();
        assert!(
            drawn >= 1 && rows >= drawn + 2 && measures >= 3,
            "{at}: the region measures again as it is drawn: {rows} rows built and \
             {measures} elements measured in {drawn} frames"
        );
    };
    cx.simulate_resize(size(px(1200.), px(973.)));
    draw(cx);
    changes("a new width", &mut work);
    scroll(cx, "1200 × 973 at 13 pt", &mut work);
    // A new device scale alone, at 13 pt, where the column stands on
    // whole pixels at either scale: the test window's is 2, so the step
    // takes it to 1 and back.
    let column = |cx: &mut VisualTestContext| {
        cx.debug_bounds("compare-toolbar")
            .expect("Compare's toolbar")
            .size
            .width
    };
    let wide = column(cx);
    assert_eq!(
        cx.update(|window, _| window.scale_factor()),
        2.,
        "the test window's scale"
    );
    cx.update(|window, _| window.set_scale_factor(1.));
    assert_eq!(cx.update(|window, _| window.scale_factor()), 1.);
    draw(cx);
    assert_eq!(column(cx), wide, "the column keeps its width at scale 1");
    changes("a new device scale", &mut work);
    scroll(cx, "1200 × 973 at 13 pt, scale 1", &mut work);
    cx.update(|window, _| window.set_scale_factor(2.));
    draw(cx);
    work();
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    draw(cx);
    changes("a new text size", &mut work);
    scroll(cx, "1200 × 973 at 18 pt", &mut work);
    // A new interface font at the same size alone: a new text size
    // changes the column too, its rail `ui_size(44)`.
    let wide = column(cx);
    let font = cx.update(|_, cx| gpui_kit::component::Theme::global(cx).font_family.clone());
    let set_font = |font: SharedString, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            gpui_kit::component::Theme::global_mut(cx).font_family = font;
            window.refresh();
        });
        draw(cx);
    };
    set_font("Desktop Sans".into(), cx);
    assert_eq!(
        column(cx),
        wide,
        "the column keeps its width in the new font"
    );
    changes("a new interface font", &mut work);
    scroll(cx, "1200 × 973 at 18 pt, Desktop Sans", &mut work);
    set_font(font, cx);
    work();
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.simulate_lfs_download(crate::lfs_download::Asker::Compare, window, cx);
        })
    });
    draw(cx);
    changes("a download that starts", &mut work);
    scroll(cx, "1200 × 973 at 18 pt, downloading", &mut work);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.simulate_lfs_download_end(None, window, cx)
        })
    });
    let options = crate::text_review::Options {
        hide_whitespace: true,
        ..Default::default()
    };
    cx.update(|window, cx| app.update(cx, |app, cx| app.set_text_review(options, window, cx)));
    settle(&app, cx).await;
    assert!(
        app.read_with(cx, |app, _| app.review.options == options
            && app.lfs_download_offered()),
        "the review hides whitespace beside the Download row"
    );
    changes("new review options", &mut work);
    scroll(cx, "1200 × 973 at 18 pt, whitespace hidden", &mut work);
    // Another file whose row offers both sides' Downloads. Choosing it
    // puts the options back at their defaults, as they were for
    // asset.txt at this width and size, whose heights are still kept;
    // the window's write and the column as they were, only what the row
    // offers tells the two apart, so both.txt measures again, and a
    // frame after it measures nothing.
    let both = app.read_with(cx, |app, _| {
        app.files
            .iter()
            .position(|file| file.path() == std::path::Path::new("both.txt"))
            .expect("the commit changes both.txt")
    });
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(both, window, cx)));
    settle(&app, cx).await;
    assert!(
        ["download-lfs-side-0", "download-lfs-side-1"]
            .iter()
            .all(|id| cx.debug_bounds(id).is_some()),
        "both.txt's row offers both sides' Downloads"
    );
    assert!(
        app.read_with(cx, |app, _| app.review.options
            == crate::text_review::Options::default()),
        "choosing both.txt puts the options back at their defaults"
    );
    changes("a file offering both sides' Downloads", &mut work);
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    assert_eq!(
        work().1,
        0,
        "a frame after both.txt's row is drawn measures nothing"
    );
    // A line above the row: half.txt offers Before's Download with no
    // line above it, After's object being there, until, opened again
    // after a Refresh, it finds After's object damaged and the failing
    // side's line stands above the row, which then drops its own top
    // padding
    // (`lfs_download::download_row`). Of what the heights follow from,
    // only that changes: the row offers the same Download and the
    // options are the defaults either way. Kept without it, the row
    // measured 0.5 rem too tall beneath the line.
    let select_path = |path: &str, cx: &mut VisualTestContext| {
        let index = app.read_with(cx, |app, _| {
            app.files
                .iter()
                .position(|file| file.path() == std::path::Path::new(path))
                .unwrap_or_else(|| panic!("the commit changes {path}"))
        });
        cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(index, window, cx)));
    };
    select_path("half.txt", cx);
    settle(&app, cx).await;
    assert!(
        app.read_with(cx, |app, _| app.lfs_download_offered()
            && app.lfs_failure_sentence().is_none()),
        "half.txt's Before side offers its Download, with no line above it"
    );
    let [unlined, _] = DOWNLOAD_ROWS.get().expect("the region measured its rows");
    work();
    std::fs::write(&half_object, b"not the object it names\n").unwrap();
    // History's Refresh goes back to History, half.txt still selected,
    // which opens again in Compare.
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    settle(&app, cx).await;
    select_path("half.txt", cx);
    settle(&app, cx).await;
    assert!(
        app.read_with(cx, |app, _| app.lfs_download_offered()
            && app.lfs_failure_sentence().is_some()
            && app.review.options == crate::text_review::Options::default()),
        "after the Refresh, half.txt's damaged After side says so above the row, which \
         still offers Before's Download, the options their defaults"
    );
    changes("a line above the row", &mut work);
    let [lined, _] = DOWNLOAD_ROWS.get().expect("the region measured its rows");
    assert!(
        lined < unlined,
        "beneath the line, the row, without its top padding, measures {lined:?}, \
         shorter than {unlined:?}"
    );
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    assert_eq!(
        work().1,
        0,
        "a frame after the line is drawn measures nothing"
    );
    // A working file's reason: Working Changes shows work.txt, a
    // tracked pointer whose object is missing, changed in the working
    // tree to text, so its row offers Before's Download; its lines can
    // be staged one by one, so no reason stands beneath it. A Refresh
    // after the working tree's file becomes a pointer whose object is
    // there shows that object's text, whose lines cannot be, and the
    // reason why stands beneath it. Of what the heights follow from,
    // only the reason changes: the row offers the same Download, beneath
    // no line, and the options are the defaults either way.
    let reason = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| match app.content.as_deref() {
            Some(Content::Text {
                partial_unavailable,
                ..
            }) => partial_unavailable.clone(),
            _ => None,
        })
    };
    let text: String = (0..400)
        .map(|line| format!("working line {line}\n"))
        .collect();
    show_working_change(&app, cx, &[("work.txt", text.as_bytes())]).await;
    assert!(
        app.read_with(cx, |app, _| app.lfs_download_offered()
            && app.lfs_failure_sentence().is_none())
            && reason(cx).is_none(),
        "work.txt's Before side offers its Download and its lines can be staged one by one"
    );
    work();
    let working_body = b"the working object\n";
    store_lfs_object(&root, working_body);
    std::fs::write(root.join("work.txt"), lfs_pointer(working_body)).unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    settle(&app, cx).await;
    assert!(
        app.read_with(cx, |app, _| app.lfs_download_offered()
            && app.lfs_failure_sentence().is_none())
            && reason(cx).is_some_and(|reason| reason.contains("verified LFS object")),
        "after the Refresh, work.txt shows its working object's text, and why its lines \
         cannot be staged one by one, beside the same Download"
    );
    changes("a working file's reason", &mut work);
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    assert_eq!(
        work().1,
        0,
        "a frame after the reason is drawn measures nothing"
    );
    probe::stop();
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// What Compare's Download row's region did since the last call: the
/// rows it built, the elements laid out to measure them and the frames
/// that drew the region, while `in_frame::probe` watches.
fn region_work() -> impl FnMut() -> (usize, usize, usize) {
    use crate::in_frame::{MEASURES, probe};
    use crate::lfs_download::ROWS_BUILT;
    let mut counted = (ROWS_BUILT.get(), MEASURES.get());
    move || {
        let now = (ROWS_BUILT.get(), MEASURES.get());
        let drawn = probe::take()
            .iter()
            .filter(|frame| frame.region == "compare-download-region")
            .count();
        let done = (now.0 - counted.0, now.1 - counted.1, drawn);
        counted = now;
        done
    }
}

/// Puts `body` in the local Git LFS store of the repository at `root`,
/// where its pointer ([`lfs_pointer`]) finds it, returning where.
fn store_lfs_object(root: &std::path::Path, body: &[u8]) -> std::path::PathBuf {
    use sha2::{Digest, Sha256};
    let oid = gitturtle_core::lower_hex(Sha256::digest(body));
    let directory = root
        .join(".git/lfs/objects")
        .join(&oid[..2])
        .join(&oid[2..4]);
    std::fs::create_dir_all(&directory).unwrap();
    let object = directory.join(oid);
    std::fs::write(&object, body).unwrap();
    object
}

/// Shows Working Changes for the History window `app`, its working tree
/// checked out at HEAD and each of `edits` written over its tracked
/// file, and its first unstaged change in Diff.
async fn show_working_change(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    edits: &[(&str, &[u8])],
) {
    let root = app.read_with(cx, |app, _| {
        app.repository.clone().unwrap().path().to_path_buf()
    });
    fixture_git(&root, &["reset", "--hard", "--quiet"]);
    for (path, bytes) in edits {
        std::fs::write(root.join(path), bytes).unwrap();
    }
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    settle(app, cx).await;
    crate::path_filter::filters_land(app, cx);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.text_mode = TextMode::Unified;
            app.select_working(0, gitturtle_core::ChangeArea::Unstaged, window, cx);
        })
    });
    settle(app, cx).await;
}

/// Beside a Download row, Split takes the height of the reason a
/// working file's lines cannot be staged one by one from the row's
/// region, which keeps it (`GitTurtle::download_heights`): in Working
/// Changes, with review options active, so the reviewed text gives a
/// reason, on a working change to a tracked Git LFS pointer whose object
/// is missing, each frame of a wheel over Split's text measures nothing.
/// Split's room laid the reason out to measure it in every frame it drew
/// before, one element for each notch.
#[gpui::test]
async fn split_beside_a_download_row_takes_its_reason_s_height_from_the_region(
    cx: &mut TestAppContext,
) {
    use crate::in_frame::probe;
    // A GPUI test's seeds share the thread and the heights it keeps.
    forget_download_heights();
    let tracked = format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize 42\n",
        "7".repeat(64)
    );
    let input = file_commits(&[("tracked", &[("work.txt", tracked.as_bytes())])]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    cx.update(|_, cx| cx.set_reduce_motion(true));
    hold_quiet_reads_for_test(&app, cx);
    cx.simulate_resize(size(px(1480.), px(973.)));
    let text: String = (0..400)
        .map(|line| format!("working line {line}\n"))
        .collect();
    show_working_change(&app, cx, &[("work.txt", text.as_bytes())]).await;
    let options = crate::text_review::Options {
        hide_whitespace: true,
        ..Default::default()
    };
    cx.update(|window, cx| app.update(cx, |app, cx| app.set_text_review(options, window, cx)));
    settle(&app, cx).await;
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.text_mode = TextMode::Split;
            app.ensure_editor(window, cx);
            cx.notify();
        })
    });
    settle(&app, cx).await;
    assert!(
        app.read_with(cx, |app, _| {
            app.review.options == options
                && app.lfs_download_offered()
                && matches!(
                    app.content.as_deref(),
                    Some(Content::Text {
                        partial_unavailable: Some(_),
                        ..
                    })
                )
        }),
        "the reviewed working text offers Before's Download and says why its lines \
         cannot be staged one by one"
    );
    probe::watch();
    draw(cx);
    let region = probe::take()
        .iter()
        .rfind(|frame| frame.region == "compare-download-region")
        .map(|frame| frame.bounds)
        .expect("the row's region is drawn");
    let text = cx
        .debug_bounds("split-text-1")
        .expect("Split's After side is drawn");
    assert!(
        region.contains(&text.center()),
        "Split, {text:?}, is drawn in the row's region, {region:?}"
    );
    let split = app.read_with(cx, |app, _| app.split_view.clone().expect("Split's view"));
    let offset = |cx: &mut VisualTestContext| {
        split.read_with(cx, |split, cx| {
            split.editors()[1].read(cx).scroll_offset().y
        })
    };
    let mut work = region_work();
    for notch in 0..4 {
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        work();
        let before = offset(cx);
        cx.update(|window, cx| {
            window.dispatch_event(
                gpui_kit::PlatformInput::Scroll(gpui_kit::ScrollEvent {
                    position: text.center(),
                    delta: gpui_kit::ScrollDelta::Lines(point(0., -3.)),
                    modifiers: gpui_kit::Modifiers::default(),
                    touch_phase: gpui_kit::TouchPhase::Moved,
                    source: Default::default(),
                }),
                cx,
            );
        });
        cx.run_until_parked();
        let (rows, measures, drawn) = work();
        assert_ne!(offset(cx), before, "notch {notch} scrolls Split's text");
        assert_eq!(
            (rows, measures, drawn),
            (1, 0, 1),
            "notch {notch}'s frame builds the row once and measures nothing, the reason \
             among it"
        );
    }
    probe::stop();
}

const DOWNLOAD_SENTENCE: &str = "lfs-preview-download-explanation";

/// Checks, as drawn, the one order Compare's Download row and the
/// comparison beneath it give way in, the comparison's floor a whole row
/// beneath Split's headings where `split`: Compare's footer stands
/// wherever the room holds it with the floor; the buttons' word goes
/// only where the row with it would leave no floor even without the
/// footer, so the footer gives way first, and the buttons then share a
/// line, their whole names their accessible names; and where the floor
/// does not fit beside the row with its word, the word stays only where
/// its going would not let them share a line, so they stack last.
/// Returns whether the word has given way, whether the footer stands
/// and the room the row with its word would leave the comparison and
/// the footer.
fn download_order(cx: &mut VisualTestContext, at: &str, split: bool) -> (bool, bool, Pixels) {
    use native_accessibility::written;
    let (device, row, heading, footer_height) = cx.update(|window, _| {
        (
            px(1. / window.scale_factor()),
            comparison_floor(1., window),
            if split {
                window.pixel_snap(appearance::ui_size(crate::split_diff::SIDE_HEADING_HEIGHT))
            } else {
                px(0.)
            },
            window.pixel_snap(appearance::ui_size(COMPARE_FOOTER_HEIGHT)),
        )
    });
    let [full, without] = DOWNLOAD_ROWS.get().expect("the region measured its rows");
    let floor = row + heading;
    let comparison = cx
        .debug_bounds("preview-content")
        .expect("the comparison is drawn");
    let status = cx.debug_bounds("status-bar").expect("the status bar");
    let footer = cx.debug_bounds("compare-footer").is_some();
    let short = COMPACT_LABELS.with(|labels| labels.borrow().get("download-lfs-row").is_some());
    // What the column leaves the comparison and the footer, and what it
    // would leave them beside the row with its word.
    let left = status.top() - comparison.top();
    let beside_full = if short { left - (full - without) } else { left };
    let holds = |room: Pixels, need: Pixels| room >= need - device / 2.;
    assert_eq!(
        footer,
        holds(left, floor + footer_height),
        "{at}: the footer stands wherever the room holds it with a whole row, {left:?} \
         left for {floor:?} and {footer_height:?}"
    );
    if short {
        assert!(
            !holds(beside_full, floor),
            "{at}: the word gives way only where the row with it leaves no whole row \
             without the footer, {beside_full:?}"
        );
        let before = cx.debug_bounds("download-lfs-side-0").expect("Before");
        let after = cx.debug_bounds("download-lfs-side-1").expect("After");
        assert!(
            (after.top() - before.top()).abs() <= device / 2.,
            "{at}: without their word the buttons share a line, {before:?} and {after:?}"
        );
        assert_eq!(
            written::get("download-lfs-side-0")
                .and_then(|node| node.node.label().map(str::to_owned)),
            Some("Download Before…".to_owned()),
            "{at}: the whole name stays its accessible name"
        );
    } else if !holds(left, floor) {
        assert!(
            without >= full,
            "{at}: the word stays only where its going would not let the buttons share \
             a line, {without:?} beside {full:?}"
        );
    }
    (short, footer, beside_full)
}

/// Draws Compare at `width` × 490 at `scale` in `mode` and checks its
/// Download row of `sides`, whose sentence is `sentence` wide and tall
/// on its one line, and the comparison beneath it: whether the row draws
/// its sentence, the room it has for it and the room it needs beside
/// the buttons, measured as drawn.
async fn download_row_at(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    (width, scale, mode): (f32, f32, TextMode),
    sides: &[&'static str],
    (sentence_width, one_line): (Pixels, Pixels),
    at: &str,
) -> (bool, Pixels, Pixels) {
    use native_accessibility::written;
    cx.simulate_resize(size(px(width), px(490.)));
    COMPACT_LABELS.with(|labels| labels.borrow_mut().remove("split-comparison"));
    cx.update(|window, cx| {
        window.set_scale_factor(scale);
        app.update(cx, |app, cx| {
            app.text_mode = mode;
            app.ensure_editor(window, cx);
            cx.notify();
        })
    });
    settle(app, cx).await;
    let split = mode == TextMode::Split;
    let at = format!(
        "{at} in a {width} px window, {}",
        if split { "Split" } else { "Diff" }
    );
    // Set after the resize, which takes the test display's own scale.
    assert_eq!(
        cx.update(|window, _| window.scale_factor()),
        scale,
        "{at}: drawn at the scale asked for"
    );
    let device = px(1. / scale);
    let pane = cx.debug_bounds("compare-toolbar").expect("the pane");
    let (inset, gap) = cx.update(|window, _| {
        let rem = window.rem_size();
        (window.pixel_snap(rem * 0.75), window.pixel_snap(rem * 0.5))
    });
    let room = pane.size.width - inset * 2.;
    let buttons = sides
        .iter()
        .map(|side| {
            let button = cx.debug_bounds(side).expect("the side offers its download");
            assert!(
                button.right() <= pane.right() + device / 2.,
                "{at}: {side}, {button:?}, stands whole in {pane:?}"
            );
            button
        })
        .collect::<Vec<_>>();
    let need = buttons.iter().fold(sentence_width, |need, button| {
        need + gap + button.size.width
    });
    let sentence = cx.debug_bounds(DOWNLOAD_SENTENCE);
    assert_eq!(
        sentence.is_some(),
        need <= room + px(1e-3),
        "{at}: the sentence stands where it fits beside the buttons, {need:?} in {room:?}"
    );
    let mut above = buttons
        .iter()
        .fold(pane.bottom(), |above, button| above.max(button.bottom()));
    match sentence {
        Some(sentence) => {
            assert!(
                (sentence.size.height - one_line).abs() <= device / 2.
                    && (sentence.size.width - sentence_width).abs() <= device / 2.
                    && sentence.left() >= pane.left() + inset - device / 2.,
                "{at}: {sentence:?} stands whole on its one line, {one_line:?} tall"
            );
            for button in &buttons {
                assert!(
                    sentence.right() <= button.left()
                        && button.top() < sentence.bottom()
                        && sentence.top() < button.bottom(),
                    "{at}: {sentence:?} stands beside {button:?}"
                );
            }
            above = above.max(sentence.bottom());
        }
        None => {
            for side in sides {
                let node = written::get(side).expect("the button is exposed");
                assert_eq!(
                    node.node.description(),
                    Some(crate::lfs_download::DOWNLOAD_EXPLANATION),
                    "{at}: the sentence is {side}'s description"
                );
            }
        }
    }
    let comparison = cx
        .debug_bounds("preview-content")
        .expect("the comparison is drawn");
    assert!(
        above <= comparison.top() + device / 2.,
        "{at}: the row ends above the comparison, {comparison:?}"
    );
    let (row, heading, footer_height) = cx.update(|window, _| {
        (
            comparison_floor(1., window),
            window.pixel_snap(appearance::ui_size(crate::split_diff::SIDE_HEADING_HEIGHT)),
            window.pixel_snap(appearance::ui_size(COMPARE_FOOTER_HEIGHT)),
        )
    });
    let status = cx.debug_bounds("status-bar").expect("the status bar");
    let footer = cx.debug_bounds("compare-footer");
    if let Some(footer) = footer {
        assert!(
            footer.bottom() <= status.top() + device / 2.,
            "{at}: the footer, {footer:?}, ends above the status bar, {status:?}"
        );
    }
    // What the column leaves the comparison and the footer beneath it.
    let left = status.top() - comparison.top();
    if !split {
        assert!(footer.is_some(), "{at}: the footer stays");
        assert!(
            comparison.size.height >= row - device / 2.,
            "{at}: {comparison:?} keeps a whole row, {row:?}"
        );
        return (sentence.is_some(), room, need);
    }
    let fit = split_headings(app, cx, &at);
    let text = cx
        .debug_bounds("split-text-0")
        .expect("Split's Before text");
    assert_eq!(
        footer.is_some(),
        left >= heading + row + footer_height - device / 2.,
        "{at}: the footer gives way only where it would leave no whole row, {left:?} left"
    );
    if footer.is_none() {
        let words = COMPACT_LABELS.with(|labels| labels.borrow().get("split-comparison").cloned());
        assert!(
            words.is_some_and(|words| words.contains("Modified")),
            "{at}: the comparison's description keeps the footer's words"
        );
    }
    if left >= row - device / 2. {
        assert!(
            text.size.height >= row - device / 2.,
            "{at}: {text:?} keeps a whole row, {row:?}, {fit:?}"
        );
    } else {
        // No room for a whole row with nothing else left to give way:
        // the headings take what remains.
        assert!(
            sentence.is_none() && comparison.bottom() >= status.top() - device / 2.,
            "{at}: {comparison:?} takes the room that remains, {left:?}, {fit:?}"
        );
    }
    (sentence.is_some(), room, need)
}

/// Beside a failing Git LFS side's line, Split's footer stands inside
/// Compare's column wherever it is drawn, at the gap Diff's has from its
/// foot, with three whole rows above it; where it cannot have both, as
/// at 18 pt in a 461 × 490 window, it gives way and the comparison's
/// description keeps its words. The floor held for it pushed the room 9
/// px past the column there, and the status bar covered the footer's foot.
#[gpui::test]
async fn split_s_footer_stays_inside_its_column_beside_a_failing_lfs_line(cx: &mut TestAppContext) {
    use sha2::{Digest, Sha256};
    let oversize = format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize {}\n",
        "e".repeat(64),
        33 * 1024 * 1024
    );
    let body = b"the true text\n";
    let oid = gitturtle_core::lower_hex(Sha256::digest(body));
    let corrupt = format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{oid}\nsize {}\n",
        body.len()
    );
    let input = file_commits(&[
        ("before", &[("two.txt", oversize.as_bytes())]),
        ("after", &[("two.txt", corrupt.as_bytes())]),
    ]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    let root = app.read_with(cx, |app, _| {
        app.repository.clone().unwrap().path().to_path_buf()
    });
    let directory = root
        .join(".git/lfs/objects")
        .join(&oid[..2])
        .join(&oid[2..4]);
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join(&oid), b"the wrong one\n").unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    let gap = |cx: &mut VisualTestContext| {
        let footer = cx.debug_bounds("compare-footer")?;
        let text = cx.debug_bounds("compare-footer-text")?;
        let status = cx.debug_bounds("status-bar").expect("the status bar");
        Some((
            footer.bottom() - text.bottom(),
            status.top() - footer.bottom(),
        ))
    };
    for (text, width, height, stays) in [
        (13, 461., 490., true),
        (18, 461., 490., false),
        (18, 1000., 680., true),
    ] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        for scale in [2.0f32, 1.2, 1.] {
            let at = format!("{text} pt, {width} × {height}, scale {scale}");
            let device = px(1. / scale);
            cx.simulate_resize(size(px(width), px(height)));
            let mut diff_gap = None;
            for mode in [TextMode::Unified, TextMode::Split] {
                COMPACT_LABELS.with(|labels| labels.borrow_mut().remove("split-comparison"));
                cx.update(|window, cx| {
                    window.set_scale_factor(scale);
                    app.update(cx, |app, cx| {
                        app.text_mode = mode;
                        app.ensure_editor(window, cx);
                        cx.notify();
                    })
                });
                settle(&app, cx).await;
                draw(cx);
                draw(cx);
                if mode == TextMode::Unified {
                    diff_gap = gap(cx);
                    assert!(diff_gap.is_some(), "{at}: Diff draws the footer");
                    continue;
                }
                let status = cx.debug_bounds("status-bar").expect("the status bar");
                let rows = cx.update(|window, _| comparison_rows_floor(window));
                let side = cx
                    .debug_bounds("split-text-0")
                    .expect("Split's Before text");
                assert!(
                    side.size.height >= rows - device / 2.,
                    "{at}: {side:?} keeps three rows of {rows:?}"
                );
                match gap(cx) {
                    Some((below_text, below_footer)) => {
                        assert!(stays, "{at}: the footer gives way here");
                        assert!(
                            below_footer >= -device / 2.,
                            "{at}: the footer ends {below_footer:?} above the status bar"
                        );
                        let (diff_text, _) = diff_gap.expect("Diff drew its footer");
                        assert!(
                            (below_text - diff_text).abs() <= device + px(1e-3),
                            "{at}: the gap beneath its text, {below_text:?}, is Diff's, \
                             {diff_text:?}"
                        );
                    }
                    None => {
                        assert!(!stays, "{at}: the footer stays here");
                        assert!(
                            side.bottom() <= status.top() + device / 2.,
                            "{at}: {side:?} ends above the status bar, {status:?}"
                        );
                        let words = COMPACT_LABELS
                            .with(|labels| labels.borrow().get("split-comparison").cloned());
                        assert!(
                            words.is_some_and(|words| words.contains("Modified")),
                            "{at}: the description keeps the footer's words"
                        );
                    }
                }
            }
        }
    }
    cx.update(|window, cx| {
        window.set_scale_factor(2.);
        appearance::apply_text_sizes(13, 12, window, cx);
    });
}

/// Beside a failing Git LFS side's line and a Download row, Split gives
/// way in the order it follows beside the line alone: the line first, to
/// its one line, then Compare's footer, its words kept in the
/// comparison's description, while its headings and a whole row stay,
/// as they do in QA's 461 × 490 window at 18 pt and scale 2; only where
/// the column cannot hold them does Split take what the column leaves
/// it, down to the status bar and no further, its headings giving way
/// before its last row ([`split_headings`]). With no floor there, at
/// 18 pt in a 461 × 490 window, the line kept its three lines and left
/// Split a strip 9 device pixels tall, no heading's words drawn; with
/// its headings kept whole as its least, at 461 × 440 it ran 4 px under
/// the status bar.
#[gpui::test]
async fn split_gives_way_in_one_order_beside_a_line_and_a_download_row(cx: &mut TestAppContext) {
    let oversize = format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize {}\n",
        "e".repeat(64),
        33 * 1024 * 1024
    );
    let missing = format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize 42\n",
        "b".repeat(64)
    );
    let input = file_commits(&[
        ("before", &[("notes.txt", oversize.as_bytes())]),
        ("after", &[("notes.txt", missing.as_bytes())]),
    ]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    let mut held = 0;
    // Which way QA's window, 18 pt in 461 x 490 at scale 2, gives way.
    let mut qa = None;
    for text in [18, 13] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        for (width, height) in [(461., 490.), (461., 440.), (1000., 680.)] {
            for scale in [2.0f32, 1.2] {
                let at = format!("{text} pt, {width} × {height}, scale {scale}");
                let device = px(1. / scale);
                COMPACT_LABELS.with(|labels| labels.borrow_mut().remove("split-comparison"));
                cx.simulate_resize(size(px(width), px(height)));
                cx.update(|window, cx| {
                    window.set_scale_factor(scale);
                    app.update(cx, |app, cx| {
                        app.text_mode = TextMode::Split;
                        app.ensure_editor(window, cx);
                        cx.notify();
                    })
                });
                settle(&app, cx).await;
                draw(cx);
                draw(cx);
                let (row, heading, least) = cx.update(|window, _| {
                    (
                        comparison_floor(1., window),
                        window.pixel_snap(appearance::ui_size(
                            crate::split_diff::SIDE_HEADING_HEIGHT,
                        )),
                        crate::empty_state::block_height(1, false, window)
                            + appearance::ui_size(16.)
                            - window.rem_size() * 0.5,
                    )
                });
                let button = cx
                    .debug_bounds("download-lfs-side-1")
                    .expect("After offers its download");
                let line = cx
                    .debug_bounds("lfs-preview-failure-region")
                    .expect("the line is drawn");
                let room = cx
                    .debug_bounds("preview-content")
                    .expect("Split's room is drawn");
                let text = cx
                    .debug_bounds("split-text-0")
                    .expect("Split's Before text");
                let status = cx.debug_bounds("status-bar").expect("the status bar");
                let footer = cx.debug_bounds("compare-footer");
                assert!(
                    line.bottom() <= button.top() + device / 2.
                        && button.bottom() <= room.top() + device / 2.,
                    "{at}: the line, {line:?}, and the row, {button:?}, end above {room:?}"
                );
                let at_least = (line.size.height - least).abs() <= device;
                assert!(
                    footer.is_some() || at_least,
                    "{at}: the line, {line:?}, gives way to its one line, {least:?}, \
                     before the footer"
                );
                if footer.is_none() {
                    let words = COMPACT_LABELS
                        .with(|labels| labels.borrow().get("split-comparison").cloned());
                    assert!(
                        words.is_some_and(|words| words.contains("Modified")),
                        "{at}: the description keeps the footer's words"
                    );
                }
                let fit = split_headings(&app, cx, &at);
                let below = footer.map_or(room.bottom(), |footer| footer.bottom());
                let over = at_least && room.size.height < heading + row - device / 2.;
                if at == "18 pt, 461 × 490, scale 2" {
                    qa = Some(over);
                }
                if over {
                    // Nothing else to give way: the room holds what the
                    // column leaves it, down to its foot, and stops
                    // above the status bar.
                    assert!(
                        footer.is_none()
                            && below >= status.top() - device
                            && room.bottom() <= status.top() + device / 2.,
                        "{at}: {room:?} takes the room that remains above {status:?}"
                    );
                } else {
                    assert_eq!(
                        fit,
                        crate::split_diff::Headings::Whole,
                        "{at}: Split's headings, {heading:?}, stand whole in {room:?}"
                    );
                    held += 1;
                    assert!(
                        text.size.height >= row - device / 2.
                            && below <= status.top() + device / 2.,
                        "{at}: {text:?} keeps a whole row, {row:?}, above {status:?}"
                    );
                }
            }
        }
    }
    assert!(held > 0, "some window holds the headings and a row");
    // QA's own window, not met by 1000 x 680 alone: there the column
    // holds Split's headings and a whole row beneath the line and the
    // Download row.
    assert_eq!(
        qa,
        Some(false),
        "at 18 pt in 461 x 490 at scale 2 Split keeps its headings and a whole row"
    );
    cx.update(|window, cx| {
        window.set_scale_factor(2.);
        appearance::apply_text_sizes(13, 12, window, cx);
    });
}

/// Labels give way before content: beside a failing Git LFS side's line
/// and a Download row at 18 pt in a 461 px wide window, as the window
/// shortens from 490 to 380 px at scales 2 and 1.2, Split's headings
/// stand whole above a whole row where the room holds both, give way
/// where it holds the row but not them, each side's accessible name
/// saying which side it is, and where it holds no whole row they take
/// its height, never cut, their words drawn only where they stand whole,
/// and the focused side is ringed whole, all heading there. Kept whole
/// at 461 × 440 they took 41.5 px of a 37.5 px room, cut, and left the
/// text none, though one row is 34 px, the ring lying on a text 0 px
/// tall.
#[gpui::test]
async fn split_s_headings_give_way_before_its_last_row(cx: &mut TestAppContext) {
    use crate::split_diff::Headings;
    let oversize = format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize {}\n",
        "e".repeat(64),
        33 * 1024 * 1024
    );
    let missing = format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize 42\n",
        "b".repeat(64)
    );
    let input = file_commits(&[
        ("before", &[("notes.txt", oversize.as_bytes())]),
        ("after", &[("notes.txt", missing.as_bytes())]),
    ]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    let accent: Hsla = cx.read(|cx| rgb(appearance::palette(cx).accent).into());
    let mut seen = [false; 3];
    for scale in [2.0f32, 1.2] {
        let device = px(1. / scale);
        for height in [490., 478., 455., 440., 436., 432., 410., 380.] {
            let at = format!("18 pt, 461 × {height}, scale {scale}");
            cx.simulate_resize(size(px(461.), px(height)));
            cx.update(|window, cx| {
                window.set_scale_factor(scale);
                app.update(cx, |app, cx| {
                    app.text_mode = TextMode::Split;
                    app.ensure_editor(window, cx);
                    cx.notify();
                })
            });
            settle(&app, cx).await;
            draw(cx);
            draw(cx);
            let fit = split_headings(&app, cx, &at);
            let room = cx
                .debug_bounds("preview-content")
                .expect("Split's room is drawn");
            let status = cx.debug_bounds("status-bar").expect("the status bar");
            // A room with any height ends above the status bar; at
            // 380 px the line at its least and the row above leave it
            // none.
            assert!(
                room.size.height < device / 2. || room.bottom() <= status.top() + device / 2.,
                "{at}: {room:?} ends above {status:?}"
            );
            if scale == 2. && height == 440. {
                assert_eq!(
                    fit,
                    Headings::GivenWay,
                    "{at}: the room holds one row, not the headings with it"
                );
            }
            seen[match fit {
                Headings::Whole => 0,
                Headings::GivenWay => 1,
                Headings::Room(_) => 2,
            }] = true;
            // Before's side, focused from the keyboard, is ringed whole:
            // its text's edge, or, where it is all heading, its
            // heading's, both inside the side's right border.
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    let editor = app
                        .split_view
                        .as_ref()
                        .expect("Split's view")
                        .read(cx)
                        .editors()[0]
                        .clone();
                    window.focus(&editor.read(cx).focus_handle(cx), cx);
                    app.focus_ring.mark(window);
                })
            });
            draw(cx);
            let text = cx
                .debug_bounds("split-text-0")
                .expect("Split's Before text");
            let side = match fit {
                Headings::Room(_) => {
                    let heading = cx
                        .debug_bounds("split-heading-0")
                        .expect("Before's heading");
                    Bounds::from_corners(
                        point(text.left(), heading.top()),
                        point(text.right(), heading.bottom()),
                    )
                }
                _ => text,
            };
            if side.size.height >= px(4.) {
                let rings: Vec<_> = crate::focus_ring::painted_outlines(cx, accent)
                    .into_iter()
                    .map(|outline| outline.bounds)
                    .collect();
                assert!(
                    crate::focus_ring::sweep::rings_edge(&rings, side),
                    "{at}: Before, focused, is ringed whole on {side:?}, not {rings:?}"
                );
            }
            cx.update(|window, cx| window.blur(cx));
        }
    }
    assert_eq!(
        seen, [true; 3],
        "the headings stand whole, give way and take the room as the window shortens"
    );
    cx.update(|window, cx| {
        window.set_scale_factor(2.);
        appearance::apply_text_sizes(13, 12, window, cx);
    });
}

/// How Split's headings stand, as drawn, in the room its sides have
/// (`preview-content`), labels giving way before content: whole above
/// the text where the room holds them and a whole row; given way where
/// it holds a row but not them, the text taking the room and each side's
/// accessible name saying which side it is; and where it holds no whole
/// row, at the room's height, never cut, their words drawn wherever they
/// stand whole there, the text none.
fn split_headings(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    at: &str,
) -> crate::split_diff::Headings {
    use crate::split_diff::Headings;
    let (device, row, heading, words) = cx.update(|window, _| {
        (
            px(1. / window.scale_factor()),
            comparison_floor(1., window),
            window.pixel_snap(appearance::ui_size(crate::split_diff::SIDE_HEADING_HEIGHT)),
            // GPUI's line height, the golden ratio times the text's size.
            appearance::ui_text(11.) * ((1. + 5f32.sqrt()) / 2.),
        )
    });
    let room = cx
        .debug_bounds("preview-content")
        .expect("Split's room is drawn");
    let text = cx
        .debug_bounds("split-text-0")
        .expect("Split's Before text");
    let drawn = cx.debug_bounds("split-heading-0");
    let shown = cx.debug_bounds("split-heading-words-0");
    let holds = |need: Pixels| room.size.height >= need - device / 2.;
    let inside = |inner: Bounds<Pixels>, outer: Bounds<Pixels>| {
        inner.top() >= outer.top() - device / 2. && inner.bottom() <= outer.bottom() + device / 2.
    };
    if holds(heading + row) {
        let drawn = drawn.unwrap_or_else(|| panic!("{at}: Split's headings are drawn"));
        assert!(
            (drawn.size.height - heading).abs() <= device / 2.
                && shown.is_some_and(|shown| inside(shown, drawn))
                && text.top() >= drawn.bottom() - device / 2.
                && text.size.height >= row - device / 2.
                && inside(text, room),
            "{at}: Split's headings, {drawn:?}, their words {shown:?} whole, stand above \
             {text:?} and its whole row, {row:?}, in {room:?}"
        );
        Headings::Whole
    } else if holds(row) {
        let names = cx.update(|_, cx| {
            let app = app.read(cx);
            let split = app.split_view.as_ref().expect("Split's view").read(cx);
            split
                .views()
                .each_ref()
                .map(|view| view.read(cx).label().clone())
        });
        assert!(
            drawn.is_none()
                && (text.top() - room.top()).abs() <= device / 2.
                && text.size.height >= row - device / 2.
                && inside(text, room),
            "{at}: Split's headings, {drawn:?}, give way to {text:?}'s whole row, {row:?}, \
             which {room:?} holds without them"
        );
        assert!(
            names[0].contains("Before") && names[1].contains("After"),
            "{at}: each side's accessible name says which side it is: {names:?}"
        );
        Headings::GivenWay
    } else {
        let drawn = drawn.unwrap_or_else(|| panic!("{at}: Split's headings are drawn"));
        assert!(
            (drawn.top() - room.top()).abs() <= device / 2.
                && (drawn.bottom() - room.bottom()).abs() <= device / 2.
                && text.size.height <= device / 2.,
            "{at}: Split's headings, {drawn:?}, take the room, {room:?}, which holds no \
             whole row, {row:?}, and {text:?} none"
        );
        if let Some(shown) = shown {
            assert!(
                inside(shown, drawn),
                "{at}: the heading's words, {shown:?}, stand whole in {drawn:?}"
            );
        }
        assert!(
            shown.is_some() || drawn.size.height < words + device,
            "{at}: the heading's words, {words:?} tall, are drawn in {drawn:?}"
        );
        Headings::Room(drawn.size.height)
    }
}

/// A Download row is one of the 0.75 rem bars whose padding cannot hold
/// a ghost Button's pull and its ring (DESIGN.md, "One left edge"): its
/// Buttons stand their frames on the failure line's text edge above it,
/// at 13 and 18 pt, in Diff and Split, the icon and label their own
/// padding in.
#[gpui::test]
async fn a_download_button_s_frame_stands_on_the_failure_line_s_text_edge(cx: &mut TestAppContext) {
    let oversize = format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize {}\n",
        "e".repeat(64),
        33 * 1024 * 1024
    );
    let missing = format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize 42\n",
        "b".repeat(64)
    );
    let input = file_commits(&[
        ("before", &[("notes.txt", oversize.as_bytes())]),
        ("after", &[("notes.txt", missing.as_bytes())]),
    ]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        for (width, height) in [(461., 490.), (1000., 680.)] {
            for scale in [2.0f32, 1.2] {
                cx.simulate_resize(size(px(width), px(height)));
                for mode in [TextMode::Unified, TextMode::Split] {
                    let name = if mode == TextMode::Split {
                        "Split"
                    } else {
                        "Diff"
                    };
                    let at = format!("{text} pt, {width} × {height}, scale {scale}, {name}");
                    cx.update(|window, cx| {
                        window.set_scale_factor(scale);
                        app.update(cx, |app, cx| {
                            app.text_mode = mode;
                            app.ensure_editor(window, cx);
                            cx.notify();
                        })
                    });
                    settle(&app, cx).await;
                    draw(cx);
                    let edge = cx.update(|window, _| window.rem_size() * 0.75);
                    let line = cx
                        .debug_bounds("lfs-preview-failure-region")
                        .expect("the line is drawn");
                    let button = cx
                        .debug_bounds("download-lfs-side-1")
                        .expect("After offers its download");
                    assert!(
                        (button.left() - (line.left() + edge)).abs() <= px(0.5 / scale),
                        "{at}: {button:?} stands its frame on the line's text edge, \
                         {edge:?} into {line:?}"
                    );
                }
            }
        }
    }
    cx.update(|window, cx| {
        window.set_scale_factor(2.);
        appearance::apply_text_sizes(13, 12, window, cx);
    });
}

/// A changed image offers Open in default app on each side, and each
/// control sits in its own side's caption, after the side's dimensions,
/// as a document's header has it: both once shared a row of their own
/// above the comparison's modes, which began at the Before column's edge
/// and ran over Before though one of them opens After. Without literal
/// source to copy, the comparison draws no such row.
#[cfg(target_os = "linux")]
#[gpui::test]
async fn open_in_default_app_sits_in_its_image_sides_caption(cx: &mut TestAppContext) {
    use crate::system_preview::tests::png;
    let (before, after) = (png(Some(b"before")), png(Some(b"after")));
    let input = file_commits(&[
        ("add", &[("image.png", &before)]),
        ("change", &[("image.png", &after)]),
    ]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    cx.simulate_resize(size(px(1480.), px(980.)));
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    let both = app.read_with(cx, |app, _| match app.content.as_deref() {
        Some(Content::Images { old, new }) => {
            old.system_preview.is_some() && new.system_preview.is_some()
        }
        _ => false,
    });
    assert!(both, "both sides of the changed PNG offer the action");
    for (control, caption) in [
        ("image-system-preview-0", "image-side-caption-0"),
        ("image-system-preview-1", "image-side-caption-1"),
    ] {
        let control = cx.debug_bounds(control).expect("the side offers it");
        let caption = cx.debug_bounds(caption).expect("the side's caption");
        assert!(
            holds_with_ring(caption, control),
            "{control:?} and its ring lie in its side's caption {caption:?}"
        );
    }
    assert!(
        cx.debug_bounds("image-captured-actions").is_none(),
        "no row of actions above the modes"
    );
}

/// A changed image's captions keep each side's open control where it can
/// be seen and leave both sides still. In a 461 × 490 window the modes
/// (233 px) and zooms (191 px) ran past the 177 px column on two rows, the
/// scale notice took four lines, and each caption wrapped its control to a
/// third line below the preview's clip: offered, never drawn. Now the
/// groups become one-control menus where they do not fit, the scale
/// notice follows the image with the guidance, one line each, and the
/// control follows the side's name, or stands in the toolbar where the
/// caption cannot hold it there, so in the narrow window, at 13 and at
/// 18 pt, each control and its ring lie in what the preview shows of its
/// caption or the toolbar, and the two
/// names share their top (Before once sat 8 px below After, centred
/// beside a wrapped control). The notes keep their one line where the
/// column holds it and otherwise leave. When a click opens nothing, the
/// line saying why takes its own room beneath that side's caption, so
/// neither caption nor name moves (a two-line refusal once grew the
/// captions by 42.5 px and dropped Before's caption 20.5 px) and the image
/// gives way below it.
#[cfg(target_os = "linux")]
#[gpui::test]
async fn image_captions_keep_their_controls_in_view_and_still(cx: &mut TestAppContext) {
    use crate::system_preview::{
        DISMISSED, NotOpened,
        tests::{latest_note, png, queue, seen_as_svg},
    };
    let (before, after) = (png(Some(b"before")), png(Some(b"after")));
    let input = file_commits(&[
        ("add", &[("image.png", &before)]),
        ("change", &[("image.png", &after)]),
    ]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    cx.update(|_, cx| appearance::ThemeChoice::Midnight.apply(None, cx));
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    let bounds = |selector: &'static str, cx: &mut VisualTestContext| {
        cx.debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is drawn"))
    };
    let sides = [
        ("image-system-preview-0", "image-side-caption-0"),
        ("image-system-preview-1", "image-side-caption-1"),
    ];
    let mut one_line = Vec::new();
    for (text, width, height) in [
        (13, 1480., 980.),
        (13, 461., 490.),
        (18, 1480., 980.),
        (18, 461., 490.),
    ] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        let at = format!("{text} pt in {width} × {height}");
        let content = bounds("preview-content", cx);
        let in_toolbar = cx.debug_bounds("image-open-controls").is_some();
        for (control, caption) in sides {
            let control = bounds(control, cx);
            let caption = bounds(if in_toolbar { "image-toolbar" } else { caption }, cx);
            let visible = caption.intersect(&content);
            assert!(
                holds_with_ring(visible, control),
                "{at}: {control:?} and its ring lie in the visible part {visible:?} of its side's caption or the toolbar {caption:?}"
            );
        }
        let names = ["image-side-name-0", "image-side-name-1"].map(|name| bounds(name, cx));
        assert!(
            (names[0].top() - names[1].top()).abs() <= px(0.5),
            "{at}: the side names share their top: {names:?}"
        );
        // The modes and zooms, labelled or as their menus, lie in the
        // column with their focus rings.
        let narrow = width < 1000.;
        let (shown, hidden) = (
            ["image-modes", "image-zooms"],
            ["image-mode-menu", "image-zoom-menu"],
        );
        let (shown, hidden) = if narrow {
            (hidden, shown)
        } else {
            (shown, hidden)
        };
        for selector in shown {
            let group = bounds(selector, cx);
            assert!(
                holds_with_ring(content, group),
                "{at}: {selector} {group:?} lies in the column {content:?}"
            );
        }
        for selector in hidden {
            assert!(cx.debug_bounds(selector).is_none(), "{at}: no {selector}");
        }
        if narrow {
            assert_eq!(
                ["image-mode-menu", "image-zoom-menu"].map(|selector| {
                    COMPACT_LABELS.with(|names| names.borrow().get(selector).cloned())
                }),
                [
                    Some("Comparison mode: Side by side".into()),
                    Some("Zoom: Fit".into())
                ],
                "{at}: each menu is named by its group and current choice"
            );
        }
        // The notes keep the one line they take in a full window where
        // the column holds it, and otherwise leave rather than lie under
        // the preview's clip.
        let lines =
            ["image-source-scale", "image-interaction-guidance"].map(|note| cx.debug_bounds(note));
        for note in lines.iter().flatten() {
            assert!(
                note.bottom() <= content.bottom() + px(0.5),
                "{at}: {note:?} lies in the column {content:?}"
            );
        }
        let lines = lines.map(|note| note.map(|note| note.size.height));
        if narrow {
            let full = one_line.pop().unwrap();
            for (line, full) in lines.into_iter().zip(full) {
                assert!(
                    line.is_none_or(|line| Some(line) == full),
                    "{at}: one line each"
                );
            }
        } else {
            assert!(
                lines.iter().all(Option::is_some),
                "{at}: both notes are drawn"
            );
            one_line.push(lines);
        }
    }

    // A click that opens nothing moves neither caption.
    let refusal = "The desktop would open this copy as an SVG document (image/svg+xml) rather than as a PNG image, so nothing was opened.";
    for (width, height) in [(1480., 980.), (461., 490.)] {
        cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        let still = |cx: &mut VisualTestContext| {
            [
                "image-side-caption-0",
                "image-side-caption-1",
                "image-side-name-0",
                "image-side-name-1",
            ]
            .map(|selector| bounds(selector, cx))
        };
        let rest = still(cx);
        for (outcome, expected) in [
            (
                Err(seen_as_svg("a PNG image")),
                (format!("Could not open After. {refusal}"), true),
            ),
            (Err(NotOpened::Dismissed), (DISMISSED.to_owned(), false)),
        ] {
            queue(outcome);
            let control = bounds("image-system-preview-1", cx);
            cx.simulate_click(control.center(), Modifiers::default());
            cx.run_until_parked();
            draw(cx);
            let at = format!("{width} × {height}, {:?}", expected.0);
            assert_eq!(cx.read(latest_note), Some(expected), "{at}");
            assert_eq!(still(cx), rest, "{at}: the captions and names stay put");
            let caption = bounds("image-side-caption-1", cx);
            let note = bounds("image-side-note-1", cx);
            assert!(
                note.top() >= caption.bottom() - px(0.5)
                    && note.left() >= caption.left() - px(0.5)
                    && note.right() <= caption.right() + px(0.5),
                "{at}: the line {note:?} lies beneath After's caption {caption:?}"
            );
            assert!(cx.debug_bounds("image-system-preview-1/note").is_some());
            // In its own room: the image gives way rather than lying
            // beneath it.
            let image = bounds("image-canvas-area", cx);
            assert!(
                image.top() >= note.bottom() - px(0.5),
                "{at}: the image {image:?} starts below the line {note:?}"
            );
        }
    }
}

/// Both sides' open controls take one form and one place, chosen from the
/// narrower room a side's name leaves its control: at 18 pt in a
/// 461 × 490 window only Before's control, beside the wider name,
/// wrapped onto a line of its own, 48 px of the image's room, while
/// After's stayed beside its name. Each control stays on its name's line
/// wherever the name, the gap and the scaled 28 px icon fit in the
/// narrower caption, and otherwise both stand in the toolbar's row; both
/// are labelled or both icons. At 13 and 18 pt in 461 × 490, 461 × 980,
/// 640 × 680 and 1,480 × 980 windows, the controls share their top and
/// their width, and the walk meets both places. Where only Before offers
/// its control, its place is chosen from both captions' rooms, as with
/// both offered, and both names and both sides' dimensions stay level
/// (beneath the names they once ended about 36 px apart). A source
/// image's one caption places its control by the same rule.
#[cfg(target_os = "linux")]
#[gpui::test]
async fn image_caption_controls_take_one_place(cx: &mut TestAppContext) {
    use crate::system_preview::tests::png;
    let (before, after) = (png(Some(b"before")), png(Some(b"after")));
    let input = file_commits(&[
        ("add", &[("image.png", &before)]),
        ("change", &[("image.png", &after)]),
    ]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    cx.update(|_, cx| appearance::ThemeChoice::Midnight.apply(None, cx));
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    let both = caption_controls_take_one_place(cx, "both offered", &[0, 1], ["Before", "After"]);
    assert_eq!(
        both,
        (true, true, true),
        "with both offered, the walk meets controls on the names' line, in the toolbar, and level dimensions beneath the names"
    );
    edit_image_sides(&app, cx, |side, image| {
        if side == 1 {
            image.system_preview = None;
        }
    });
    let single =
        caption_controls_take_one_place(cx, "Before alone offered", &[0], ["Before", "After"]);
    assert_eq!(
        single,
        (true, true, true),
        "with Before alone offered, the walk meets its control on the names' line, in the toolbar, and level dimensions beneath the names"
    );
    // After alone, beside the shorter name, stands where both do too.
    let offer = app.read_with(cx, |app, _| match app.content.as_deref() {
        Some(Content::Images { old, .. }) => old.system_preview,
        _ => None,
    });
    assert!(offer.is_some(), "Before still offers its control");
    edit_image_sides(&app, cx, |side, image| {
        image.system_preview = offer.filter(|_| side == 1);
    });
    let after =
        caption_controls_take_one_place(cx, "After alone offered", &[1], ["Before", "After"]);
    assert_eq!(
        after,
        (true, true, true),
        "with After alone offered, the walk meets its control on the names' line, in the toolbar, and level dimensions beneath the names"
    );
    show_source(&app, cx, "image").await;
    let source = caption_controls_take_one_place(cx, "a source", &[1], ["Source", "Source"]);
    assert!(
        source.0,
        "a source's control stays beside its name where it fits"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}
