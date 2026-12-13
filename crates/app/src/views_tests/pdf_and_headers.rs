use super::super::*;
use super::helpers::*;
use core::prelude::v1::test;

/// The body's test inset ends with its guard when a test fails while it
/// is set. Reset only at a test's end, it outlived a failing test, but
/// only on that test's thread: libtest runs each test on a thread of its
/// own, and GPUI ends a test at its first failing seed, so the leak could
/// reach only another run of the same test on that thread, a retry GPUI
/// makes for a test that asks for retries, or code run after catching
/// the failure, as this test does.
#[test]
fn the_body_inset_ends_with_a_failing_test() {
    let failed = std::panic::catch_unwind(|| {
        let _inset = Seam::new(&BODY_INSET, 100.);
        assert_eq!(BODY_INSET.with(std::cell::Cell::get), 100.);
        panic!("a test fails with the body inset");
    });
    assert!(failed.is_err());
    assert_eq!(BODY_INSET.with(std::cell::Cell::get), 0.);
}

/// The Working inspector keeps its layout as the project pane comes and
/// goes. Kept where the inspector is built in its frame, the layout's
/// state took a key under that frame's ancestors, which the pane changes,
/// so showing or hiding the pane started it again from its estimate.
#[gpui::test]
async fn the_working_inspector_keeps_its_layout_beside_the_project_pane(cx: &mut TestAppContext) {
    use crate::workspace::WORKING_LAYOUT_STATE;
    let (_fixture, app, cx) = working_window(cx).await;
    // The state the inspector draws with, as the next draw records it.
    let drawn = |cx: &mut VisualTestContext| {
        WORKING_LAYOUT_STATE.with(|state| state.set(None));
        draw(cx);
        let state = WORKING_LAYOUT_STATE.with(|state| state.get());
        assert!(state.is_some(), "the Working inspector is drawn");
        state
    };
    cx.simulate_resize(size(px(1480.), px(980.)));
    let mut states = vec![drawn(cx)];
    for shown in [true, false, true] {
        app.update(cx, |app, cx| {
            app.settings.project_pane = shown;
            cx.notify();
        });
        states.push(drawn(cx));
    }
    assert!(
        states.windows(2).all(|pair| pair[0] == pair[1]),
        "one layout state as the pane comes and goes: {states:?}"
    );
}

/// The controls of a 3D model's and the PDF page view's own side headers
/// take their form (labelled, a short reading or the icon) from the
/// preview column's width in the frame Compare draws it
/// ([`crate::in_frame`]), as its toolbar does. Every frame drawn as the
/// window narrows and widens by 60 px between 461 and 1,481 px, at 13
/// and 18 pt, draws each header control and each side's open control in
/// the form of the frame it settles in, and the walk meets both
/// labelled and as icons. Fed the comparison's width a frame late, the
/// first frame after a width step drew the forms of the width before.
#[cfg(target_os = "linux")]
#[gpui::test]
async fn a_side_header_takes_its_forms_in_the_frame_compare_draws(cx: &mut TestAppContext) {
    use crate::in_frame::probe;
    let before = b"v 0 0 0\nv 2 0 0\nv 0 2 0\nf 1 2 3\n";
    let obj = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    let pdf =
        |text: &str| format!("%PDF-1.4\n% {text}\n1 0 obj\n<<>>\nendobj\ntrailer\n<<>>\n%%EOF\n");
    let (first, second) = (pdf("first"), pdf("second"));
    let input = file_commits(&[
        (
            "first",
            &[("document.pdf", first.as_bytes()), ("shape.obj", before)],
        ),
        (
            "second",
            &[("document.pdf", second.as_bytes()), ("shape.obj", obj)],
        ),
    ]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    // Each control's form, in the order the frame laid them out: a header
    // control's as it was drawn, an open control's by its width.
    let forms = |frame: &probe::Frame, icon: Pixels| -> Vec<&'static str> {
        frame
            .parts
            .iter()
            .filter_map(|(part, bounds)| match *part {
                "open-control" if bounds.size.width > icon => Some("open-control/labelled"),
                "open-control" => Some("open-control/icon"),
                part if part.starts_with("header-control/") => Some(part),
                _ => None,
            })
            .collect()
    };
    let mut met = std::collections::BTreeSet::new();
    probe::watch();
    for path in ["shape.obj", "document.pdf"] {
        let index = app.read_with(cx, |app, _| {
            app.files
                .iter()
                .position(|file| file.path() == std::path::Path::new(path))
                .expect("the commit changes it")
        });
        cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(index, window, cx)));
        settle(&app, cx).await;
        if path == "document.pdf" {
            // Each side paged, as a build that renders pages prepares it.
            app.update(cx, |app, cx| {
                let Some(Content::Rich(preview)) = app.content.as_deref() else {
                    panic!("a changed PDF is a document comparison");
                };
                app.content = Some(Arc::new(crate::pdf_view::tests::paged(preview)));
                cx.notify();
            });
            draw(cx);
            crate::pdf_view::tests::drain_pages();
            draw(cx);
        }
        for text in [13, 18] {
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            let icon = cx.update(|window, _| window.pixel_snap(appearance::ui_size(28.))) + px(1.);
            let mut probe_forms = |w: u16| -> (bool, bool) {
                probe::take();
                cx.simulate_resize(size(px(w as f32), px(980.)));
                draw(cx);
                let frame = probe::take()
                    .into_iter()
                    .rfind(|frame| frame.region == "compare-preview")
                    .expect("Compare's preview is drawn");
                let fs = forms(&frame, icon);
                (
                    fs.contains(&"header-control/labelled"),
                    fs.contains(&"open-control/labelled"),
                )
            };
            let f_lo = probe_forms(461);
            let f_hi = probe_forms(1481);
            let mut key_widths = vec![461u16, 1481];
            if f_lo != f_hi {
                let mut stack = vec![(461u16, 1481u16, f_lo, f_hi)];
                while let Some((lo, hi, a, b)) = stack.pop() {
                    if hi - lo <= 1 {
                        key_widths.extend([lo, hi]);
                        continue;
                    }
                    let mid = lo + (hi - lo) / 2;
                    let m = probe_forms(mid);
                    if m != b {
                        stack.push((mid, hi, m, b));
                    }
                    if a != m {
                        stack.push((lo, mid, a, m));
                    }
                }
            }
            key_widths.sort_unstable();
            key_widths.dedup();
            cx.simulate_resize(size(px(1481.), px(980.)));
            draw(cx);
            let widths = key_widths
                .iter()
                .copied()
                .rev()
                .chain(key_widths.iter().copied().skip(1));
            for width in widths {
                let at = format!("{path} at {text} pt, resized to {width} × 980");
                probe::take();
                cx.simulate_resize(size(px(width as f32), px(980.)));
                draw(cx);
                let frames = probe::take();
                draw(cx);
                let settled = probe::take()
                    .into_iter()
                    .rfind(|frame| frame.region == "compare-preview")
                    .unwrap_or_else(|| panic!("{at}: Compare's preview is drawn"));
                let settled = forms(&settled, icon);
                assert!(
                    settled
                        .iter()
                        .any(|form| form.starts_with("header-control/")),
                    "{at}: the side headers' controls are drawn"
                );
                let drawn: Vec<_> = frames
                    .iter()
                    .filter(|frame| frame.region == "compare-preview")
                    .collect();
                assert!(
                    !drawn.is_empty(),
                    "{at}: the preview was drawn after the step"
                );
                for (index, frame) in drawn.iter().enumerate() {
                    assert_eq!(
                        forms(frame, icon),
                        settled,
                        "{at}: frame {index} of {} draws the side headers' controls in the forms it settles in",
                        drawn.len()
                    );
                }
                met.extend(settled);
            }
        }
    }
    probe::stop();
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    for form in [
        "header-control/labelled",
        "header-control/icon",
        "open-control/labelled",
        "open-control/icon",
    ] {
        assert!(met.contains(form), "the walk meets {form}: {met:?}");
    }
}

/// Compare's toolbar and footer choose their form from the preview
/// column's width in the frame they are drawn ([`crate::in_frame`]), for
/// text as for an image. Chosen from the column's width a frame before,
/// the first frame after a width change drew the form of the width
/// before: the path's actions (Blame labelled, as its icon, or folded
/// with the others into File actions), the text modes (labelled or one
/// menu, beside the path or on a row of their own) and the footer's whole
/// or short line, so at 18 pt the native toolbar kept its form for a
/// 701 px window in the first frame at 661 px, until the next input.
/// Every frame drawn as the window narrows and widens by 40 px between
/// 501 and 1,061 px, at 13 and 18 pt, lays the preview out as the frame
/// it settles in, and the walk meets each of those forms.
#[gpui::test]
async fn compare_chooses_its_toolbar_and_footer_in_the_frame_it_is_drawn(cx: &mut TestAppContext) {
    let script = history_script(2, 40).replace("notes.txt", "src/compare/notes.txt");
    let (_fixture, app, cx) = history_window_from(cx, &script).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    crate::in_frame::probe::watch();
    let mut met = std::collections::BTreeSet::new();
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        let control = cx.update(|window, _| window.pixel_snap(appearance::ui_size(28.)));
        let mut probe_toolbar = |w: u16| -> (u8, bool, bool) {
            crate::in_frame::probe::take();
            cx.simulate_resize(size(px(w as f32), px(980.)));
            draw(cx);
            let settled = crate::in_frame::probe::take()
                .into_iter()
                .rfind(|frame| frame.region == "compare-preview")
                .expect("compare-preview is drawn");
            let blame = match settled.part("open-blame") {
                Some(b) if b.size.width > control => 2,
                Some(_) => 1,
                None => 0,
            };
            (
                blame,
                settled.part("text-modes").is_some(),
                settled.part("compare-footer-line").is_some(),
            )
        };
        let p_lo = probe_toolbar(501);
        let p_hi = probe_toolbar(1061);
        let mut key_widths = vec![501u16, 1061];
        if p_lo != p_hi {
            let mut stack = vec![(501u16, 1061u16, p_lo, p_hi)];
            while let Some((lo, hi, a, b)) = stack.pop() {
                if hi - lo <= 1 {
                    key_widths.extend([lo, hi]);
                    continue;
                }
                let mid = lo + (hi - lo) / 2;
                let m = probe_toolbar(mid);
                if m != b {
                    stack.push((mid, hi, m, b));
                }
                if a != m {
                    stack.push((lo, mid, a, m));
                }
            }
        }
        key_widths.sort_unstable();
        key_widths.dedup();
        cx.simulate_resize(size(px(1061.), px(980.)));
        draw(cx);
        let widths = key_widths
            .iter()
            .copied()
            .rev()
            .chain(key_widths.iter().copied().skip(1));
        for width in widths {
            let at = format!("{text} pt, resized to {width} × 980");
            let settled =
                frames_match_their_settled_frame(cx, &at, "compare-preview", None, |cx| {
                    cx.simulate_resize(size(px(width as f32), px(980.)));
                    draw(cx);
                });
            let has = |part| settled.part(part).is_some();
            met.insert(match settled.part("open-blame") {
                Some(blame) if blame.size.width > control => "Blame labelled",
                Some(_) => "Blame as its icon",
                None => "actions folded",
            });
            met.insert(if has("text-modes") {
                "modes labelled"
            } else if has("text-mode-menu") {
                "modes as a menu"
            } else {
                "no modes"
            });
            met.insert(if has("compare-footer-line") {
                "footer whole"
            } else if has("compare-footer-short") {
                "footer short"
            } else {
                "no footer"
            });
        }
    }
    crate::in_frame::probe::stop();
    assert_eq!(
        met.into_iter().collect::<Vec<_>>(),
        [
            "Blame as its icon",
            "Blame labelled",
            "actions folded",
            "footer short",
            "footer whole",
            "modes as a menu",
            "modes labelled",
        ],
        "the walk meets every form"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The inspector's title keeps a file name whole where it fits beside
/// the message's scrollbar. The text kept a scaled 20 px clear of the
/// bar, which is 16 px wide at every interface size, so at 18 pt it gave
/// the bar 11.7 px more than it takes, and in a 461 × 490 window "Add
/// polyglot.png" broke before the file name's last letter, leaving "g"
/// alone on a line. In the test fonts, whose glyphs are wider, the same room
/// falls at 18 pt in a 468 × 490 window for "Add sketch.png": the title
/// now takes two lines, "sketch.png" whole on the second, where it took
/// three.
#[gpui::test]
async fn the_inspector_title_keeps_a_file_name_whole_beside_the_scrollbar(cx: &mut TestAppContext) {
    let input = file_commits(&[("Add sketch.png", &[("sketch.png", b"sketch")])]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(468.), px(490.)));
    draw(cx);
    let title = cx
        .debug_bounds("commit-message-piece-0")
        .expect("the title is drawn");
    // The title's lines, inside its `pt_2`, at its 1.35 line height.
    let (line, top) = cx.update(|window, _| {
        (
            window.pixel_snap(appearance::ui_text(15.) * 1.35),
            window.rem_size() * 0.5,
        )
    });
    let lines = (title.size.height - top) / line;
    assert!(
        (lines - 2.).abs() < 0.05,
        "the title {title:?} takes two lines of {line:?}, \"Add\" and \"sketch.png\" whole: {lines}"
    );
}

/// A document's two side headers keep one height, their first line as
/// tall as the scaled 28 px open control, so Before and After align with
/// or without it: an added PDF's After header, which offers the control,
/// stood 8.5 px taller than Before's. In a 461 × 490 window After's
/// control wraps beneath "After PDF" while Before's "Absent" wraps
/// beneath its name, a line of text shorter than the control's, and
/// Before's header ended 10 px above After's at 13 pt (14.5 at 18 pt).
/// An added and a changed PDF, at the default size and at 18 pt, in a
/// full and a half-tile window.
#[cfg(target_os = "linux")]
#[gpui::test]
async fn side_headers_align_with_or_without_the_open_control(cx: &mut TestAppContext) {
    let pdf = |text: &str| format!("%PDF-1.4\n% {text}\n1 0 obj\n<<>>\nendobj\n%%EOF\n");
    let (first, changed, added) = (pdf("first"), pdf("changed"), pdf("added"));
    let input = file_commits(&[
        ("first", &[("changed.pdf", first.as_bytes())]),
        (
            "second",
            &[
                ("added.pdf", added.as_bytes()),
                ("changed.pdf", changed.as_bytes()),
            ],
        ),
    ]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    for (text, width, height) in [
        (13, 1480., 980.),
        (13, 461., 490.),
        (18, 1480., 980.),
        (18, 461., 490.),
    ] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        for (path, offers) in [("added.pdf", [false, true]), ("changed.pdf", [true, true])] {
            let index = app.read_with(cx, |app, _| {
                app.files
                    .iter()
                    .position(|file| file.path() == std::path::Path::new(path))
                    .unwrap()
            });
            cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(index, window, cx)));
            settle(&app, cx).await;
            let at = format!("{path} at {text} pt in {width} × {height}");
            assert_eq!(
                [
                    cx.debug_bounds("system-preview-0").is_some(),
                    cx.debug_bounds("system-preview-1").is_some(),
                ],
                offers,
                "{at}: the sides that offer the control"
            );
            let before = cx.debug_bounds("rich-side-header-0").unwrap();
            let after = cx.debug_bounds("rich-side-header-1").unwrap();
            assert!(
                (before.top() - after.top()).abs() <= px(0.5)
                    && (before.size.height - after.size.height).abs() <= px(0.5),
                "{at}: Before's header {before:?} aligns with After's {after:?}"
            );
            // The shorter header's lines keep to its top.
            let headings = ["rich-side-heading-0", "rich-side-heading-1"]
                .map(|heading| cx.debug_bounds(heading).unwrap());
            assert!(
                (headings[0].top() - headings[1].top()).abs() <= px(0.5),
                "{at}: the side names share their top: {headings:?}"
            );
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Open in default app answers on its own control, as a copy does, and
/// never in the window-wide notice, which once said "Opened a read-only
/// copy of the captured bytes in the default app." with Dismiss and kept
/// saying it eleven files later. Opened, the control reads Opened in its
/// own bounds for 1.5 s and one polite announcement names no application.
/// A refusal is a line beneath the header's controls in the warning color
/// fitted to the page, and a closed chooser a muted line saying nothing
/// opened, in a dark and a light palette; the line goes once another file
/// is shown, even though the worker's cache shows the same preview again.
#[cfg(target_os = "linux")]
#[gpui::test]
async fn open_in_default_app_answers_on_its_control(cx: &mut TestAppContext) {
    use crate::{
        copy_feedback::{
            RESTORE_AFTER,
            tests::{announced, wait},
        },
        system_preview::{
            DISMISSED, NotOpened, OPENED,
            tests::{latest_note, queue, seen_as_svg},
        },
    };
    let pdf = "%PDF-1.4\n1 0 obj\n<<>>\nendobj\ntrailer\n<<>>\n%%EOF\n";
    let input = format!(
        "commit refs/heads/main\ncommitter Fixture <fixture@example.invalid> 1700000000 +0000\ndata 5\nmedia\nM 100644 inline launcher.desktop\ndata {}\n{pdf}\nM 100644 inline notes.txt\ndata 6\nnotes\n\ndone\n",
        pdf.len(),
    );
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    cx.simulate_resize(size(px(1480.), px(980.)));
    let open = |file: usize, cx: &mut VisualTestContext| {
        cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(file, window, cx)));
    };
    let click = |cx: &mut VisualTestContext| {
        let control = cx
            .debug_bounds("system-preview-1")
            .expect("After offers it");
        cx.simulate_click(control.center(), Modifiers::default());
        cx.run_until_parked();
        draw(cx);
    };
    let notice = |cx: &mut VisualTestContext| {
        let notice = app.read_with(cx, |app, _| app.operation_notice.clone());
        (
            notice,
            cx.debug_bounds("operation-notice-summary").is_some(),
        )
    };
    let captured = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| match app.content.as_deref() {
            Some(Content::Rich(preview)) => preview.new.captured.clone(),
            _ => None,
        })
    };
    open(0, cx);
    settle(&app, cx).await;
    let rest = cx
        .debug_bounds("system-preview-1")
        .expect("After offers it");

    queue(Ok(()));
    click(cx);
    assert!(cx.debug_bounds("system-preview-1/opened").is_some());
    assert!(cx.debug_bounds("system-preview-1/rest").is_none());
    assert_eq!(cx.debug_bounds("system-preview-1"), Some(rest));
    assert_eq!(announced(cx).map(|(_, name)| name).as_deref(), Some(OPENED));
    assert_eq!(notice(cx), (None, false), "no window-wide notice");
    assert!(cx.debug_bounds("system-preview-1/note").is_none());
    wait(cx, RESTORE_AFTER);
    draw(cx);
    assert!(cx.debug_bounds("system-preview-1/rest").is_some());
    assert_eq!(cx.debug_bounds("system-preview-1"), Some(rest));
    assert_eq!(announced(cx), None);

    let refusal = "The desktop would open this copy as an SVG document (image/svg+xml) rather than as a PDF document, so nothing was opened.";
    for theme in [
        appearance::ThemeChoice::Midnight,
        appearance::ThemeChoice::Porcelain,
    ] {
        cx.update(|window, cx| theme.apply(Some(window), cx));
        draw(cx);
        let (warning, accent, muted) = cx.read(|cx| {
            let colors = palette(cx);
            (appearance::labels(cx).warning, colors.accent, colors.muted)
        });
        assert_ne!(warning, accent, "{theme:?}: unlike a confirmation");

        queue(Err(seen_as_svg("a PDF document")));
        click(cx);
        let control = cx.debug_bounds("system-preview-1").unwrap();
        let line = cx
            .debug_bounds("system-preview-1/note")
            .expect("the refusal stays beside its control");
        assert!(
            line.top() >= control.bottom() && line.left() <= control.left(),
            "{theme:?}: {line:?} is a line beneath {control:?}"
        );
        assert_eq!(
            cx.read(latest_note),
            Some((format!("Could not open After. {refusal}"), true))
        );
        assert_eq!(
            appearance::drawn_color("system-preview-1/note"),
            Some(rgb(warning).into()),
            "{theme:?}: the warning color"
        );
        assert!(cx.debug_bounds("system-preview-1/rest").is_some());
        assert_eq!(notice(cx), (None, false), "no window-wide notice");

        queue(Err(NotOpened::Dismissed));
        click(cx);
        assert!(cx.debug_bounds("system-preview-1/note").is_some());
        // The portal answers a closed chooser with no application to
        // offer as it answers one the person closed, so the line names
        // no cause.
        assert_eq!(DISMISSED, "Nothing opened.");
        assert_eq!(cx.read(latest_note), Some((DISMISSED.into(), false)));
        assert_eq!(
            appearance::drawn_color("system-preview-1/note"),
            Some(rgb(muted).into()),
            "{theme:?}: a closed chooser is not a failure"
        );
        assert_eq!(notice(cx), (None, false));
    }

    queue(Err(seen_as_svg("a PDF document")));
    click(cx);
    assert!(cx.debug_bounds("system-preview-1/note").is_some());
    let shown = app.read_with(cx, |app, _| app.content.clone());
    open(1, cx);
    settle(&app, cx).await;
    assert!(cx.debug_bounds("system-preview-1/note").is_none());
    open(0, cx);
    settle(&app, cx).await;
    assert!(cx.debug_bounds("system-preview-1").is_some());
    assert!(
        cx.debug_bounds("system-preview-1/note").is_none(),
        "gone once another file was shown"
    );
    // The worker's cache can hand back the very preview, captured bytes
    // and all, as a restored inspection does: still a new showing.
    open(1, cx);
    settle(&app, cx).await;
    cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.clear_preview();
            app.selected_file = Some(0);
            app.content = shown;
            cx.notify();
        })
    });
    draw(cx);
    assert!(captured(cx).is_some());
    assert!(cx.debug_bounds("system-preview-1").is_some());
    assert!(
        cx.debug_bounds("system-preview-1/note").is_none(),
        "the same preview shown again"
    );
    assert_eq!(notice(cx), (None, false));
}

/// A document's header says why a click on its Open in default app opened
/// nothing in the short line an image side's band shows, reason first
/// ("Seen as an SVG document, so not opened"), its whole answer kept in
/// the line's tooltip, accessible name and announcement, as the header's
/// last line beneath all of its controls. Content stays whole before the
/// line shows more than one line: the page or model beneath keeps its
/// scaled 96 px minimum, and the line shows every line it wraps to where
/// the room beneath the controls holds them above that, otherwise the
/// whole lines it holds, and always one, the content then giving way
/// below its minimum. For a PDF, which Linux shows in the rich document
/// header (as it does a Mermaid file's diagrams), and a text 3D model's
/// header, at 13 and 18 pt in 461, 640 and 1480 px windows, the line
/// shows at least one whole line, inside the preview at every size, the
/// content keeps its minimum wherever the line shows more than one, and
/// one more line would cut into it. The model's own header lies in the
/// preview above the line, and where its controls are taller than the
/// room the line leaves them, as at 13 and 18 pt in a 461 × 490 window
/// and at 18 pt in 640 × 680, it scrolls to its end and back; they once
/// wrapped past the preview's foot and took the line out of view, which
/// the test then let pass unchecked. At 18 pt in a 461 × 490
/// window the room held no line above the minimum and the line drew
/// none, so a failed open changed nothing on screen; before that the line
/// took every line the clip left it, which left the page no height there,
/// and in the model's header it sat among the source actions, pushing the
/// camera controls and the views down; they now stay where they were,
/// whole in the preview where they were. Every frame after the answer
/// arrives, and after a resize, lays the line and the content out as the
/// frame they settle in: the line was once drawn unclamped in the
/// answer's first frame and clamped a frame late after each resize.
#[cfg(target_os = "linux")]
#[gpui::test]
async fn a_document_header_says_why_in_a_short_line(cx: &mut TestAppContext) {
    use crate::system_preview::tests::{latest_note, queue, seen_as_svg};
    let pdf = b"%PDF-1.4\n1 0 obj\n<<>>\nendobj\ntrailer\n<<>>\n%%EOF\n";
    let obj = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    let input = file_commits(&[("media", &[("document.pdf", pdf), ("shape.obj", obj)])]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    cx.update(|_, cx| appearance::ThemeChoice::Midnight.apply(None, cx));
    let bounds = |selector: &'static str, cx: &mut VisualTestContext| {
        cx.debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is drawn"))
    };
    let short = "Seen as an SVG document, so not opened";
    let slack = px(0.5);
    let (mut shown_every, mut shown_fewer, mut controls_inside) = (false, false, false);
    let (mut kept_one, mut scrolled) = (false, false);
    crate::in_frame::probe::watch();
    // Each document: its file, its control, its line, the region its
    // header ends in, and the controls that come before the line in a
    // header of the side's own, with that header.
    let headers = [
        (
            "document.pdf",
            "system-preview-1",
            "system-preview-1/note",
            ("rich-sides", "rich-sides/body"),
            None,
            "a PDF document",
        ),
        (
            "shape.obj",
            "model-external-1",
            "model-external-1/note",
            ("model-side-1", "model-side-1/body"),
            Some(("model-camera-controls-1", "model-side-header-1")),
            "plain text",
        ),
    ];
    for (path, control, note, (region, body), controls, kind) in headers {
        let index = app.read_with(cx, |app, _| {
            app.files
                .iter()
                .position(|file| file.path() == std::path::Path::new(path))
                .expect("the commit adds it")
        });
        cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(index, window, cx)));
        settle(&app, cx).await;
        for (text, width, height) in [
            (13, 461., 490.),
            (18, 461., 490.),
            (13, 640., 680.),
            (18, 640., 680.),
            (13, 1480., 980.),
            (18, 1480., 980.),
        ] {
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            cx.simulate_resize(size(px(width), px(height)));
            draw(cx);
            let at = format!("{path} at {text} pt in {width} × {height}");
            let content = bounds("preview-content", cx);
            // A side's own header that scrolls shows the control once
            // scrolled to it, as a wheel or Tab does.
            if let Some(held) = cx.debug_bounds(format!("{region}/header").leak()) {
                let open = bounds(control, cx);
                if open.bottom() > held.bottom() {
                    cx.simulate_event(gpui::ScrollEvent {
                        position: held.center(),
                        delta: gpui::ScrollDelta::Pixels(point(
                            px(0.),
                            held.bottom() - open.bottom(),
                        )),
                        ..Default::default()
                    });
                    draw(cx);
                }
            }
            let before = controls.map(|(controls, _)| bounds(controls, cx));
            queue(Err(seen_as_svg(kind)));
            let center = bounds(control, cx).center();
            frames_match_their_settled_frame(cx, &at, region, Some("header-note"), |cx| {
                cx.simulate_click(center, Modifiers::default());
                cx.run_until_parked();
            });
            let (whole, failed) = cx.read(latest_note).expect("a line says why");
            assert!(
                failed && whole.starts_with("Could not open After. The desktop would open"),
                "{at}: the whole answer {whole:?} stays the line's"
            );
            let line = bounds(note, cx);
            let body = bounds(body, cx);
            let (line_height, wrapped, minimum) = cx.update(|window, _| {
                let size = appearance::ui_text(11.);
                (
                    crate::image_compare::text_line(size, window),
                    crate::image_compare::wrapped_lines(short, size, line.size.width, window),
                    appearance::ui_size(96.),
                )
            });
            let lines = line.size.height / line_height;
            assert!(
                (lines - lines.round()).abs() * line_height <= slack,
                "{at}: the line {line:?} ends at a whole line of {line_height:?}"
            );
            let lines = lines.round() as usize;
            assert!(
                (1..=wrapped).contains(&lines),
                "{at}: the line shows {lines} of its {wrapped} lines, and at least one"
            );
            // Whole in the preview at every size: a narrow side's own
            // header controls scroll above it where they are taller than
            // the room it leaves them. They once wrapped past the
            // preview's foot, at 13 and 18 pt in a 461 × 490 window and
            // at 18 pt in 640 × 680, and took the line out of view.
            assert!(
                line.top() >= content.top() - slack
                    && line.bottom() <= content.bottom() + slack
                    && line.left() >= content.left() - slack
                    && line.right() <= content.right() + slack,
                "{at}: the line {line:?} lies whole in the preview {content:?}"
            );
            if body.size.height < minimum - slack {
                assert_eq!(
                    lines, 1,
                    "{at}: the content {body:?} gives way below its minimum {minimum:?} only for the line's one line"
                );
                kept_one = true;
            }
            // A failed open on a PDF here once changed nothing on screen.
            if path == "document.pdf" && (text, width, height) == (18, 461., 490.) {
                assert!(
                    body.size.height < minimum - slack,
                    "{at}: the line {line:?} is in view above the content {body:?}, which gives way for it"
                );
            }
            if lines < wrapped {
                shown_fewer = true;
                assert!(
                    body.size.height - line_height < minimum + slack,
                    "{at}: another line would leave the content {body:?} its minimum {minimum:?}, yet the line shows {lines} of {wrapped}"
                );
            } else {
                shown_every = true;
            }
            if let (Some((controls, header)), Some(before)) = (controls, before) {
                let after = bounds(controls, cx);
                assert_eq!(after, before, "{at}: the line moves no control above it");
                let held = format!("{region}/header").leak();
                if side_header_scrolls(cx, &at, held, header, line, content) {
                    scrolled = true;
                } else {
                    controls_inside = true;
                    assert!(
                        after.bottom() <= content.bottom() + slack,
                        "{at}: the controls {after:?} stay whole in the preview {content:?}"
                    );
                }
            }
            // A resize keeps the line laid out for the room it has.
            let taller = format!("{at}, 40 px taller");
            frames_match_their_settled_frame(cx, &taller, region, None, |cx| {
                cx.simulate_resize(size(px(width), px(height + 40.)));
                draw(cx);
            });
            cx.simulate_resize(size(px(width), px(height)));
            draw(cx);
            // The next showing starts without the line.
            app.update(cx, |app, cx| {
                app.preview_showing = crate::system_preview::Showing::next();
                cx.notify();
            });
            draw(cx);
        }
    }
    crate::in_frame::probe::stop();
    assert!(
        shown_every && shown_fewer && kept_one,
        "lines shown whole, lines the room cuts short, and one line the room holds none above the content's minimum for"
    );
    assert!(
        controls_inside && scrolled,
        "the model's controls whole in the preview, and its header scrolling where they are taller than its room"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A side's own header, laid out in `region` (`<name>/header`) as
/// `system_preview::header_ends` lays it out, lies in the preview
/// `content` above its `line`, and where the header's controls (`header`)
/// are taller than that region, it scrolls: a wheel over it brings the
/// header's end to the region's foot, and another back to its top.
/// Whether it scrolls.
#[cfg(target_os = "linux")]
fn side_header_scrolls(
    cx: &mut VisualTestContext,
    at: &str,
    region: &'static str,
    header: &'static str,
    line: Bounds<Pixels>,
    content: Bounds<Pixels>,
) -> bool {
    let slack = px(0.5);
    let held = cx
        .debug_bounds(region)
        .unwrap_or_else(|| panic!("{at}: {region} is drawn"));
    assert!(
        held.top() >= content.top() - slack && held.bottom() <= line.top() + slack,
        "{at}: the header {held:?} lies in the preview {content:?} above the line {line:?}"
    );
    let start = cx.debug_bounds(header).expect("the side's header");
    if start.size.height <= held.size.height + slack {
        return false;
    }
    let wheel = |cx: &mut VisualTestContext, by: f32| {
        cx.simulate_event(gpui::ScrollEvent {
            position: held.center(),
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(by))),
            ..Default::default()
        });
        draw(cx);
    };
    wheel(cx, -4000.);
    let end = cx.debug_bounds(header).expect("the side's header");
    assert!(
        (end.bottom() - held.bottom()).abs() <= slack,
        "{at}: scrolled to its end, the header {end:?} ends at its region's foot {held:?}"
    );
    wheel(cx, 4000.);
    let back = cx.debug_bounds(header).expect("the side's header");
    assert!(
        (back.top() - held.top()).abs() <= slack,
        "{at}: scrolled back, the header {back:?} starts at its region's top {held:?}"
    );
    true
}

/// The PDF page view, which a build that renders PDF pages (macOS, with
/// PDFKit) draws for a PDF, ends each side's header as a document's
/// header does (`system_preview::header_ends`): a side with its pages
/// and a side whose document has none each say why a click on Open in
/// default app opened nothing in the short line beneath their controls,
/// which shows at least one whole line, inside the preview at every size
/// beneath the side's header, which lies in the preview: a narrow side
/// takes the compact header, whose "more" menu holds the open control,
/// and it never scrolls at 1,480 × 980 or at 13 pt in 640 × 680; in
/// 461 × 490, and at 18 pt in 640 × 680, where the page's minimum leaves
/// its region shorter than the compact header, it scrolls to its end and
/// back (a narrow After side's
/// controls once wrapped past the preview's foot and took the line out
/// of view), above a page that keeps its
/// scaled 96 px minimum wherever the
/// line shows more than one and gives way below it only for the one line,
/// with one more line cutting into it where the line shows fewer than it
/// wraps to; every frame after the answer, and after a 40 px resize, lays
/// the line and the page out as the frame they settle in. Each control
/// Tab reaches lies whole with its ring in the header's region. At 18 pt
/// in a 461 × 490 window the page keeps its minimum beneath the header's
/// floor, where the floor once counted its ring's room and its padding
/// together and took 5.5 px of it. Linux renders
/// no pages, so the test gives After a one-page document by hand, whose
/// page request fails there as on any build without PDFKit; Before is the
/// side Linux prepares, with no pages, which the view's other call site
/// draws.
#[cfg(target_os = "linux")]
#[gpui::test]
async fn the_pdf_page_view_says_why_in_a_short_line(cx: &mut TestAppContext) {
    use crate::system_preview::tests::{latest_note, queue, seen_as_svg};
    let pdf =
        |text: &str| format!("%PDF-1.4\n% {text}\n1 0 obj\n<<>>\nendobj\ntrailer\n<<>>\n%%EOF\n");
    let (first, second) = (pdf("first"), pdf("second"));
    let input = file_commits(&[
        ("first", &[("document.pdf", first.as_bytes())]),
        ("second", &[("document.pdf", second.as_bytes())]),
    ]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    cx.update(|_, cx| appearance::ThemeChoice::Midnight.apply(None, cx));
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    // After as a build that renders pages prepares it.
    app.update(cx, |app, cx| {
        let Some(Content::Rich(preview)) = app.content.as_deref() else {
            panic!("a changed PDF is a document comparison");
        };
        let bytes = preview.new.captured.clone().expect("After's bytes");
        let mut paged =
            crate::rich_preview::Side::prepare(bytes.to_vec(), &preview.new.name, || Ok(()))
                .expect("After prepares");
        paged.pdf = Some(Arc::new(
            crate::pdf_view::Document::new(bytes, 1, None, || Ok(())).expect("a document"),
        ));
        let old = preview.old.clone();
        app.content = Some(Arc::new(Content::Rich(crate::rich_preview::Comparison {
            old,
            new: Arc::new(paged),
        })));
        cx.notify();
    });
    draw(cx);
    let bounds = |selector: &'static str, cx: &mut VisualTestContext| {
        cx.debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is drawn"))
    };
    let short = "Seen as an SVG document, so not opened";
    let slack = px(0.5);
    let (mut shown_every, mut shown_fewer, mut scrolled) = (false, false, false);
    let mut kept_at_18 = false;
    crate::in_frame::probe::watch();
    for (control, note, region, body, header) in [
        (
            "pdf-system-0",
            "pdf-system-0/note",
            "pdf-side-0",
            "pdf-side-0/body",
            "pdf-side-header-0",
        ),
        (
            "pdf-system-1",
            "pdf-system-1/note",
            "pdf-side-1",
            "pdf-side-1/body",
            "pdf-side-header-1",
        ),
    ] {
        for (text, width, height) in [
            (13, 461., 490.),
            (18, 461., 490.),
            (13, 640., 680.),
            (18, 640., 680.),
            (13, 1480., 980.),
            (18, 1480., 980.),
        ] {
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            cx.simulate_resize(size(px(width), px(height)));
            draw(cx);
            let at = format!("{region} at {text} pt in {width} × {height}");
            let content = bounds("preview-content", cx);
            queue(Err(seen_as_svg("a PDF document")));
            // Where the side's header is compact, its "more" menu holds
            // the open control: the menu opens, and its item is clicked.
            let center = match cx.debug_bounds(control) {
                Some(drawn) => drawn.center(),
                None => {
                    // Focused, so the header's region reveals it where
                    // it scrolls, and opened from the keyboard.
                    let side = if region == "pdf-side-0" { 0usize } else { 1 };
                    let reveal = cx
                        .update(|_, cx| {
                            crate::system_preview::side_header(app.entity_id(), region, cx)
                        })
                        .expect("the side's header");
                    reveal.reveal_next_focus();
                    cx.update(|window, cx| reveal.focus(("pdf-more", side), cx).focus(window, cx));
                    draw(cx);
                    cx.simulate_keystrokes("enter");
                    draw(cx);
                    let item = format!(
                        "menu-item: Open in default app: {}, a read-only copy as a PDF document · MenuItem",
                        if region == "pdf-side-0" {
                            "Before"
                        } else {
                            "After"
                        }
                    );
                    bounds(item.leak(), cx).center()
                }
            };
            frames_match_their_settled_frame(cx, &at, region, Some("header-note"), |cx| {
                cx.simulate_click(center, Modifiers::default());
                cx.run_until_parked();
            });
            let (whole, failed) = cx.read(latest_note).expect("a line says why");
            assert!(
                failed && whole.contains("The desktop would open this copy as an SVG"),
                "{at}: the whole answer {whole:?} stays the line's"
            );
            let line = bounds(note, cx);
            let body = bounds(body, cx);
            let (line_height, wrapped, minimum) = cx.update(|window, _| {
                let size = appearance::ui_text(11.);
                (
                    crate::image_compare::text_line(size, window),
                    crate::image_compare::wrapped_lines(short, size, line.size.width, window),
                    appearance::ui_size(96.),
                )
            });
            let lines = line.size.height / line_height;
            assert!(
                (lines - lines.round()).abs() * line_height <= slack,
                "{at}: the line {line:?} ends at a whole line of {line_height:?}"
            );
            let lines = lines.round() as usize;
            assert!(
                (1..=wrapped).contains(&lines),
                "{at}: the line shows {lines} of its {wrapped} lines, and at least one"
            );
            // Whole in the preview at every size: a narrow side's own
            // header controls scroll above it where they are taller than
            // the room it leaves them. They once wrapped past the
            // preview's foot, at 13 and 18 pt in a 461 × 490 window and
            // at 18 pt in 640 × 680, and took the line out of view.
            assert!(
                line.top() >= content.top() - slack
                    && line.bottom() <= content.bottom() + slack
                    && line.left() >= content.left() - slack
                    && line.right() <= content.right() + slack,
                "{at}: the line {line:?} lies whole in the preview {content:?}"
            );
            if body.size.height < minimum - slack {
                assert_eq!(
                    lines, 1,
                    "{at}: the page {body:?} gives way below its minimum {minimum:?} only for the line's one line"
                );
            }
            // A narrow side takes the compact header rather than a
            // whole one that scrolls. In 461 × 490 the preview is 199 px
            // tall at 13 pt and 225 px at 18 pt, so the page's minimum
            // leaves the header's region 75.5 px and its 57.5 px floor,
            // shorter than even a side without pages' header at 18 pt
            // (105 px), and at 18 pt in 640 × 680 After's region is
            // 110.5 px for a compact header 297 px tall: there the
            // region scrolls, as a short box's does. Elsewhere it holds
            // the header whole.
            let held = format!("{region}/header").leak();
            let scrolls = side_header_scrolls(cx, &at, held, header, line, content);
            assert!(
                !scrolls
                    || (width, height) == (461., 490.)
                    || (text, width, height) == (18, 640., 680.),
                "{at}: the header scrolls only where its region is at its floor"
            );
            scrolled |= scrolls;
            // At 18 pt in 461 × 490 the header's floor leaves the page
            // its minimum: counting the ring's room and the padding
            // together, it once took 5.5 px of it.
            if (text, width, height) == (18, 461., 490.) {
                kept_at_18 = true;
                assert!(
                    body.size.height >= minimum - slack,
                    "{at}: the page {body:?} keeps its minimum {minimum:?} beneath the header's floor"
                );
                eprintln!("{at}: the page's room {:?}", body.size);
            }
            // The header's region shows each control Tab reaches whole
            // with its ring.
            let side = if region == "pdf-side-0" { 0 } else { 1 };
            // In either form: the compact one's menus hold the open
            // control, Retry page and the zooms.
            let controls: Vec<_> = [
                ("pdf-system", side),
                ("pdf-retry", side),
                ("pdf-page-number", side),
                ("pdf-zoom", side * 3 + 1),
                ("pdf-zoom", side * 3),
                ("pdf-zoom", side * 3 + 2),
                ("pdf-zoom-menu", side),
                ("pdf-more", side),
            ]
            .into_iter()
            .map(|(name, index)| crate::focus_reveal::tests::control(name, index))
            .filter(|(_, selector)| cx.debug_bounds(selector).is_some())
            .collect();
            assert_tab_shows_each_control_whole(cx, &app, region, header, &controls, &at);
            if lines < wrapped {
                shown_fewer = true;
                assert!(
                    body.size.height - line_height < minimum + slack,
                    "{at}: another line would leave the page {body:?} its minimum {minimum:?}, yet the line shows {lines} of {wrapped}"
                );
            } else {
                shown_every = true;
            }
            let taller = format!("{at}, 40 px taller");
            frames_match_their_settled_frame(cx, &taller, region, None, |cx| {
                cx.simulate_resize(size(px(width), px(height + 40.)));
                draw(cx);
            });
            app.update(cx, |app, cx| {
                app.preview_showing = crate::system_preview::Showing::next();
                cx.notify();
            });
            draw(cx);
        }
    }
    crate::in_frame::probe::stop();
    assert!(
        shown_every && shown_fewer && scrolled,
        "lines shown whole, lines the room cuts short, and a header that scrolls above its line"
    );
    assert!(kept_at_18, "the walk draws the page at 18 pt in 461 × 490");
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A PDF side's header scrolls only where even its narrowest form is
/// taller than the room the page's minimum leaves it, and keeps the
/// scrollbar's gutter only there (`pdf_view::header_layout`). At 13 pt in
/// a 461 × 490 window (88 px sides, 102 px of room) and at 18 pt in
/// 640 × 680 (122 px sides, 144 px), lines that always kept the gutter
/// put Previous and Next on separate lines and the header scrolled; now
/// the narrowest form, Previous, the page number, Next and the "more"
/// menu, holds both whole, at scales 2, 1.2 and 1, as it does at
/// 1,000 × 680 and 1,480 × 980 at 13 and 18 pt. Each side's header is as
/// tall as its layout says, so the choice made before layout holds, as
/// wide as its region where it does not scroll (no gutter), and the same
/// in a second frame. At 18 pt in 461 × 490 (91 px of room) the narrowest
/// form scrolls, its lines less the gutter, and Tab reaches each of its
/// controls whole with its ring, each drawn in the header.
#[cfg(target_os = "linux")]
#[gpui::test]
async fn a_pdf_side_header_scrolls_only_where_its_narrowest_form_overflows(
    cx: &mut TestAppContext,
) {
    let started = std::time::Instant::now();
    let pdf =
        |text: &str| format!("%PDF-1.4\n% {text}\n1 0 obj\n<<>>\nendobj\ntrailer\n<<>>\n%%EOF\n");
    let (first, second) = (pdf("first"), pdf("second"));
    let input = file_commits(&[
        ("first", &[("document.pdf", first.as_bytes())]),
        ("second", &[("document.pdf", second.as_bytes())]),
    ]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    app.update(cx, |app, cx| {
        let Some(Content::Rich(preview)) = app.content.as_deref() else {
            panic!("a changed PDF is a document comparison");
        };
        app.content = Some(Arc::new(crate::pdf_view::tests::paged(preview)));
        cx.notify();
    });
    draw(cx);
    crate::pdf_view::tests::drain_pages();
    draw(cx);
    let gutter = crate::tags::ScrollCue::gutter();
    let mut fell_back = false;
    for scale in [2f32, 1.2, 1.] {
        for (text, width, height) in [
            (13, 461., 490.),
            (18, 461., 490.),
            (13, 640., 680.),
            (18, 640., 680.),
            (13, 1000., 680.),
            (18, 1000., 680.),
            (13, 1480., 980.),
            (18, 1480., 980.),
        ] {
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            cx.simulate_resize(size(px(width), px(height)));
            // A resize sets the platform's scale again.
            cx.update(|window, _| window.set_scale_factor(scale));
            draw(cx);
            let at = format!("scale {scale}, {text} pt in {width} × {height}");
            let falls_back = (text, width, height) == (18, 461., 490.);
            // The narrower side's region, to whose width less the
            // gutter where it scrolls both headers are held.
            let narrower = [0, 1]
                .map(|side| {
                    cx.debug_bounds(format!("pdf-side-{side}/header").leak())
                        .expect("a side's region")
                        .size
                        .width
                })
                .into_iter()
                .fold(Pixels::MAX, Pixels::min);
            let snapped_gutter = cx.update(|window, _| window.pixel_snap(gutter));
            for side in 0..2usize {
                let read = |cx: &mut VisualTestContext| {
                    let layout = crate::pdf_view::DRAWN_LAYOUTS
                        .with_borrow(|drawn| drawn.get(&side).copied())
                        .expect("the side's header is laid out");
                    let header = cx
                        .debug_bounds(format!("pdf-side-header-{side}").leak())
                        .expect("the header");
                    let region = cx
                        .debug_bounds(format!("pdf-side-{side}/header").leak())
                        .expect("its region");
                    (layout, header, region)
                };
                let (layout, header, region) = read(cx);
                eprintln!(
                    "{at}, side {side}: {:?}, {} gutter, header {:?} tall in {:?} of room, region {:?}",
                    layout.form,
                    if layout.scrolls { "with the" } else { "no" },
                    header.size.height,
                    crate::pdf_view::DRAWN_ROOMS.with_borrow(|drawn| drawn[&side]),
                    region.size.height,
                );
                assert!(
                    (header.size.height - layout.height).abs() < px(0.01),
                    "{at}, side {side}: the header {header:?} is as tall as its layout {layout:?}"
                );
                assert_eq!(layout.scrolls, falls_back, "{at}, side {side}: {layout:?}");
                // Both sides' headers are held to the pair's line, as
                // layout gives the narrower side (`pdf_view::pair_line`):
                // as wide as the narrower side's region, less the gutter
                // where they scroll, so the wider side's is short of its
                // region by the device pixel its region is wider. A
                // header as wide as its own region is not held.
                let short = region.size.width - header.size.width;
                let wider = region.size.width - narrower;
                if falls_back {
                    assert!(
                        layout.form == crate::pdf_view::HeaderForm::Narrowest
                            && header.size.height > region.size.height
                            && (short - wider - snapped_gutter).abs() < px(0.01),
                        "{at}, side {side}: the narrowest header {header:?} scrolls in {region:?}, held to the narrower side's {narrower:?} less the gutter"
                    );
                } else {
                    assert!(
                        header.size.height <= region.size.height + px(0.01)
                            && (short - wider).abs() < px(0.01),
                        "{at}, side {side}: the header {header:?} fits its region {region:?}, keeping no gutter, held to the narrower side's {narrower:?}"
                    );
                }
                // A second frame lays it out alike.
                app.update(cx, |_, cx| cx.notify());
                draw(cx);
                assert_eq!(read(cx).0, layout, "{at}, side {side}: a second frame");
            }
            if falls_back {
                fell_back = true;
                let controls: Vec<_> = [
                    ("pdf-back", 1),
                    ("pdf-page-number", 1),
                    ("pdf-forward", 1),
                    ("pdf-more", 1),
                ]
                .into_iter()
                .map(|(name, index)| crate::focus_reveal::tests::control(name, index))
                .collect();
                // Previous is unavailable on the first page: the walk
                // starts on the page number.
                assert_tab_shows_each_control_whole(
                    cx,
                    &app,
                    "pdf-side-1",
                    "pdf-side-header-1",
                    &controls[1..],
                    &at,
                );
                for (_, selector) in &controls {
                    assert!(
                        cx.debug_bounds(selector).is_some(),
                        "{at}: {selector} is drawn"
                    );
                }
            }
        }
    }
    assert!(fell_back, "the walk reaches the narrowest form's fallback");
    cx.update(|window, cx| {
        window.set_scale_factor(2.);
        appearance::apply_text_sizes(13, 12, window, cx)
    });
    eprintln!("took {:?}", started.elapsed());
}

/// A side's own header's region `<name>/header`, which never holds less
/// than its floor (`system_preview::header_ends`), shows each of
/// `controls` whole with its focus ring as Tab reaches it, from the
/// first, which takes focus as a page that opens on it does, and each
/// lies across the side's header `header`, cut by neither the side's
/// edge nor its scrollbar's gutter: Retry page and the page number,
/// wider than an 88 px side, were cut at its edge.
#[cfg(target_os = "linux")]
fn assert_tab_shows_each_control_whole(
    cx: &mut VisualTestContext,
    app: &Entity<GitTurtle>,
    name: &'static str,
    header: &'static str,
    controls: &[crate::focus_reveal::tests::Control],
    at: &str,
) {
    let list = cx
        .update(|_, cx| crate::system_preview::side_header(app.entity_id(), name, cx))
        .expect("the side's header");
    let region = format!("{name}/header").leak();
    let ring = appearance::BUTTON_FOCUS_RING.width + appearance::BUTTON_FOCUS_RING.gap;
    for (step, (id, selector)) in controls.iter().enumerate() {
        if step == 0 {
            list.reveal_next_focus();
            cx.update(|window, cx| list.focus(id.clone(), cx).focus(window, cx));
        } else {
            cx.simulate_keystrokes("tab");
        }
        draw(cx);
        assert_eq!(
            cx.update(|window, _| list.focused(window)).as_ref(),
            Some(id),
            "{at}: Tab reaches {selector}"
        );
        let shown = cx.debug_bounds(selector).expect("the control").dilate(ring);
        let held = cx.debug_bounds(region).expect("the header's region");
        assert!(
            shown.top() >= held.top() - px(0.01) && shown.bottom() <= held.bottom() + px(0.01),
            "{at}: {selector} and its ring {shown:?} lie whole in the header's region {held:?}"
        );
        let across = cx.debug_bounds(header).expect("the side's header");
        assert!(
            shown.left() >= across.left() - px(0.01) && shown.right() <= across.right() + px(0.01),
            "{at}: {selector} and its ring {shown:?} lie across the side's header {across:?}"
        );
    }
}

/// A narrow document side's own header, a 3D model's and the PDF page
/// view's, keeps its content first and its controls reachable. At 13 pt
/// in a 461 × 482 window, the room a 461 × 490 one left while the
/// header's profile picker was 36 px tall (at 28 px the wrapped header
/// gives the page 8 px more, and the region's first control no longer
/// reaches its bottom fade), where the header once took the side's whole
/// room and left the model and the page 0 px, the content keeps its
/// scaled 96 px minimum and the header scrolls above it, cued while it
/// overflows as every scrolling list is: at 13 and 18 pt, at its 36–44 px
/// floor, where the kit's 48 px thumb once filled its track, by no
/// scrollbar and a fade at each edge its controls continue past, the
/// bottom's at its top and the top's alone scrolled to its end; the
/// model's details, a label, gave their
/// room before the controls were cut, where at 18 pt they kept 48 px and
/// left After's open control 10 px. At 13 and 18 pt Tab moves through
/// every control of the model's and the page view's header and Shift+Tab
/// back, each revealed whole with its ring in the region in every frame
/// painted after the key (they were focused undrawn), and each lies
/// across the side whole with its ring: labelled, Copy source, the
/// views menu, Linked, Read page text, Retry page, the page number and
/// Linked pages were wider than the 88 px side at 13 pt and cut at its
/// edge. At 18 pt the side is 121 px. At the region's floor no fade lies
/// over the ring of the control Tab or Shift+Tab brings to its edge, and
/// a fade cut short of a ring returns whole as focus leaves the region.
/// The page view's sides, too narrow for their whole headers and for
/// the compact form's line, take the narrowest form (Previous, the page
/// number, Next and the "more" menu, which holds the zooms and Read page
/// text or Retry page), which their regions, shorter here than even that
/// form, scroll; Tab moves through it from the page number.
/// The page view's position, a polite live region, lies outside the
/// header's region, over none of its controls. A
/// header scrolled down starts at its top again in the next showing, as
/// a new file's does.
#[cfg(target_os = "linux")]
#[gpui::test]
async fn a_narrow_side_header_keeps_its_content_and_reveals_its_controls(cx: &mut TestAppContext) {
    use crate::focus_reveal::tests::{Control, assert_every_frame_reveals, control};
    use crate::native_accessibility::written;
    // Before has a model too, so each side offers to link the cameras.
    let before = b"v 0 0 0\nv 2 0 0\nv 0 2 0\nf 1 2 3\n";
    let obj = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    let pdf =
        |text: &str| format!("%PDF-1.4\n% {text}\n1 0 obj\n<<>>\nendobj\ntrailer\n<<>>\n%%EOF\n");
    let (first, second) = (pdf("first"), pdf("second"));
    let input = file_commits(&[
        (
            "first",
            &[("document.pdf", first.as_bytes()), ("shape.obj", before)],
        ),
        (
            "second",
            &[("document.pdf", second.as_bytes()), ("shape.obj", obj)],
        ),
    ]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    cx.update(|_, cx| appearance::ThemeChoice::Midnight.apply(None, cx));
    let slack = px(0.5);
    let bounds = |selector: &'static str, cx: &mut VisualTestContext| {
        cx.debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is drawn"))
    };
    let select = |path: &str, app: &Entity<GitTurtle>, cx: &mut VisualTestContext| {
        let index = app.read_with(cx, |app, _| {
            app.files
                .iter()
                .position(|file| file.path() == std::path::Path::new(path))
                .expect("the commit changes it")
        });
        cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(index, window, cx)));
    };
    let reveal = |name: &'static str, app: &Entity<GitTurtle>, cx: &mut VisualTestContext| {
        cx.update(|_, cx| crate::system_preview::side_header(app.entity_id(), name, cx))
            .expect("the side's header")
    };
    // Whether side `name`'s header region, which overflows, cues the
    // controls beyond its edges as every scrolling list does: along a
    // track a thumb moves on with a scrollbar's thumb at its edge, and
    // shorter, as at its 36–44 px floor, where the kit's 48 px thumb once
    // filled its track, with no scrollbar and a fade at each edge its
    // controls continue past, none at an end it is scrolled to. The
    // region's height, for the caller to tell which.
    let cued = |name: &'static str, cx: &mut VisualTestContext| -> (bool, Pixels) {
        let held = bounds(format!("{name}/header").leak(), cx);
        let width = gpui_kit::component::scroll::Scrollbar::width();
        let track = Bounds::new(
            point(held.right() - width - px(4.), held.top()),
            size(width + px(4.), held.size.height),
        );
        let thumb = crate::tags::tests::painted_thumb(cx, track);
        let scrollbar = cx.debug_bounds(format!("{name}/scrollbar").leak());
        let (top, bottom) = crate::tags::tests::painted_fades(cx, held);
        let scroll = reveal(name, &app, cx).scroll().clone();
        let scrolled = -scroll.offset().y;
        let cued = if held.size.height < crate::tags::SHORTEST_SCROLL_TRACK {
            thumb.is_none()
                && scrollbar.is_none()
                && top.is_some() == (scrolled > px(0.5))
                && bottom.is_some() == (scrolled < scroll.max_offset().y - px(0.5))
        } else {
            thumb.is_some() && scrollbar.is_some() && top.is_none() && bottom.is_none()
        };
        (cued, held.size.height)
    };
    // From focus on `first`, revealed as a page that opens on it does,
    // Tab moves through `controls` of side `name`'s header and Shift+Tab
    // back, each revealed whole with its ring in every frame painted
    // after the key, the first that draws the new focus included. Each
    // lies across the side's header `header` whole with its ring, cut
    // by neither the side's edge nor its scrollbar's gutter.
    let walk = |cx: &mut VisualTestContext,
                at: &str,
                (name, header): (&'static str, &'static str),
                first: &Control,
                controls: &[Control]| {
        let list = reveal(name, &app, cx);
        list.reveal_next_focus();
        cx.update(|window, cx| list.focus(first.0.clone(), cx).focus(window, cx));
        draw(cx);
        let region = format!("{name}/header").leak();
        assert_every_frame_reveals(cx, &list, region, controls);
        let held = bounds(header, cx);
        let ring = appearance::BUTTON_FOCUS_RING.width + appearance::BUTTON_FOCUS_RING.gap;
        for (_, selector) in std::iter::once(first).chain(controls) {
            let shown = bounds(selector, cx).dilate(ring);
            assert!(
                shown.left() >= held.left() - px(0.01) && shown.right() <= held.right() + px(0.01),
                "{at}: {selector} and its ring {shown:?} lie across the side's header {held:?}"
            );
        }
    };
    // A fade never obscures a focus indicator. From focus on `first` at
    // the top of side `name`'s region at its floor, Tab moves through
    // `controls` and Shift+Tab back, bringing controls to each edge the
    // region continues past, within a fade's height of it: no fade
    // reaches the focused control's ring, or its label inside it. Where
    // focus leaves the region, Shift+Tab from `first`, the fade it cut
    // returns whole. It once lay over the ring of a control at the edge.
    let unobscured = |cx: &mut VisualTestContext,
                      at: &str,
                      name: &'static str,
                      first: &Control,
                      controls: &[Control]| {
        let list = reveal(name, &app, cx);
        let region = format!("{name}/header").leak();
        list.reveal_next_focus();
        cx.update(|window, cx| list.focus(first.0.clone(), cx).focus(window, cx));
        draw(cx);
        let room = cx.update(|_, cx| appearance::button_ring_room(cx));
        let full = |held: Bounds<Pixels>, cx: &mut VisualTestContext| {
            cx.update(|_, _| appearance::ui_size(8.))
                .min(held.size.height / 4.)
        };
        let steps = controls
            .iter()
            .map(|control| ("tab", control))
            .chain(
                controls
                    .iter()
                    .rev()
                    .skip(1)
                    .map(|control| ("shift-tab", control)),
            )
            .chain([("shift-tab", first)]);
        let (mut top, mut bottom) = (0, 0);
        for (key, (id, selector)) in steps {
            cx.simulate_keystrokes(key);
            draw(cx);
            assert_eq!(
                cx.update(|window, _| list.focused(window)).as_ref(),
                Some(id),
                "{at}: {key} reaches {selector}"
            );
            let held = bounds(region, cx);
            let ring = bounds(selector, cx).dilate(room);
            let (top_fade, bottom_fade) = crate::tags::tests::painted_fades(cx, held);
            assert!(
                top_fade.is_none_or(|fade| held.top() + fade <= ring.top() + px(0.01))
                    && bottom_fade
                        .is_none_or(|fade| held.bottom() - fade >= ring.bottom() - px(0.01)),
                "{at}: after {key}, {selector}'s ring {ring:?} lies clear of the fades {top_fade:?} and {bottom_fade:?} over {held:?}"
            );
            // Whether the ring lies within a fade's height of an edge
            // the region continues past.
            let (scroll, fade) = (list.scroll(), full(held, cx));
            let scrolled = -scroll.offset().y;
            top += usize::from(scrolled > slack && ring.top() < held.top() + fade);
            bottom += usize::from(
                scrolled < scroll.max_offset().y - slack && ring.bottom() > held.bottom() - fade,
            );
        }
        assert!(
            top > 0 && bottom > 0,
            "{at}: Tab and Shift+Tab bring controls to each edge, {top} to the top and {bottom} to the bottom"
        );
        // Focus on `first` at the region's top leaves the bottom fade
        // short of its ring; Shift+Tab takes focus out of the region,
        // which stays where it is, and the fade returns whole.
        let held = bounds(region, cx);
        let (_, cut) = crate::tags::tests::painted_fades(cx, held);
        let offset = list.scroll().offset().y;
        cx.simulate_keystrokes("shift-tab");
        draw(cx);
        assert_eq!(
            cx.update(|window, _| list.focused(window)),
            None,
            "{at}: Shift+Tab from {} leaves the region",
            first.1
        );
        let (_, returned) = crate::tags::tests::painted_fades(cx, held);
        let fade = full(held, cx);
        assert!(
            list.scroll().offset().y == offset
                && cut.is_none_or(|cut| cut < fade - slack)
                // Painted, the band snaps to device pixels.
                && returned.is_some_and(|returned| (returned - fade).abs() < slack),
            "{at}: the bottom fade, {cut:?} short of {}'s ring, returns whole, {fade:?}, as focus leaves, not {returned:?}",
            first.1
        );
    };
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    cx.simulate_resize(size(px(461.), px(482.)));

    // The model: its content keeps its minimum, its details give way.
    select("shape.obj", &app, cx);
    settle(&app, cx).await;
    draw(cx);
    let minimum = cx.update(|_, _| appearance::ui_size(96.));
    let body = bounds("model-side-1/body", cx);
    assert!(
        body.size.height >= minimum - slack,
        "the model {body:?} keeps its minimum {minimum:?}"
    );
    let held = bounds("model-side-1/header", cx);
    assert!(
        bounds("model-side-header-1", cx).bottom() > held.bottom() + slack,
        "the header {held:?} scrolls"
    );
    let (cue, floor) = cued("model-side-1", cx);
    assert!(
        cue && floor < crate::tags::SHORTEST_SCROLL_TRACK,
        "at its {floor:?} floor the region cues the rest with a fade, not a scrollbar"
    );
    let details = bounds("model-side-1/foot", cx);
    assert!(
        details.size.height < slack,
        "the details {details:?} give way before the header's controls are cut"
    );
    // Tab moves through the header's controls, each revealed whole with
    // its ring in every frame painted after the key, the first that
    // draws the new focus included. The walk starts on Copy source as a
    // page that opens on it does, revealed: focused without a reveal it
    // lay partly outside the region, and the frame GPUI draws before it
    // dispatches a key to a window that has changed still showed it
    // there, which read as Tab's reveal landing a frame late. The views
    // menu and Linked, wider than the 88 px side, once ended it short.
    let model = ("model-side-1", "model-side-header-1");
    let source = control("model-source", 1);
    let mut controls = vec![control("model-external", 1)];
    controls.extend((5..10).map(|index| control("model-camera", index)));
    controls.extend([control("model-views", 1), control("model-link", 1)]);
    walk(cx, "the model at 13 pt", model, &source, &controls);
    // The next showing starts at the header's top.
    let top = bounds("model-side-1/header", cx).top();
    assert!(
        bounds("model-side-header-1", cx).top() < top - slack,
        "Tab left the header scrolled"
    );
    app.update(cx, |app, cx| {
        app.preview_showing = crate::system_preview::Showing::next();
        cx.notify();
    });
    draw(cx);
    assert!(
        (bounds("model-side-header-1", cx).top() - top).abs() <= slack,
        "the next showing's header starts at its top"
    );
    unobscured(cx, "the model at 13 pt", "model-side-1", &source, &controls);
    // At 18 pt the details still give their room first.
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    draw(cx);
    let details = bounds("model-side-1/foot", cx);
    assert!(
        details.size.height < slack,
        "at 18 pt the details {details:?} give way before the header's controls are cut"
    );
    let (cue, floor) = cued("model-side-1", cx);
    assert!(
        cue && floor < crate::tags::SHORTEST_SCROLL_TRACK,
        "at 18 pt, at its {floor:?} floor, the region cues the rest with a fade, not a scrollbar"
    );
    walk(cx, "the model at 18 pt", model, &source, &controls);
    unobscured(cx, "the model at 18 pt", "model-side-1", &source, &controls);
    // In a full window the details stay, beneath a header that fits.
    cx.simulate_resize(size(px(1480.), px(980.)));
    draw(cx);
    assert!(
        bounds("model-side-1/foot", cx).size.height > slack
            && bounds("model-side-header-1", cx).bottom()
                <= bounds("model-side-1/header", cx).bottom() + slack,
        "the details stay where the header's controls fit"
    );
    cx.simulate_resize(size(px(461.), px(482.)));
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));

    // The PDF page view, each side given three pages as a build with
    // PDFKit has: Before's first page prepared, so it offers Read page
    // text, and After's failed, as Linux renders none, so it offers
    // Retry page. Each offers to link their pages.
    select("document.pdf", &app, cx);
    settle(&app, cx).await;
    app.update(cx, |app, cx| {
        let Some(Content::Rich(preview)) = app.content.as_deref() else {
            panic!("a changed PDF is a document comparison");
        };
        app.content = Some(Arc::new(crate::pdf_view::tests::paged(preview)));
        cx.notify();
    });
    draw(cx);
    crate::pdf_view::tests::drain_pages();
    draw(cx);
    // Each side, too narrow for its whole header and for the compact
    // form's line, takes the narrowest form, whose "more" menu holds the
    // zooms, then After's Retry page and Before's Read page text, as
    // its tooltip lists.
    for (index, holds) in [
        (
            0,
            "More · 100% · Fit page width, Zoom out, Zoom in, Read page text, Linked pages, Open in default app",
        ),
        (
            1,
            "More · 100% · Fit page width, Zoom out, Zoom in, Retry page, Linked pages, Open in default app",
        ),
    ] {
        assert_eq!(
            crate::pdf_view::DRAWN_FORMS.with_borrow(|drawn| drawn.get(&index).copied()),
            Some(crate::pdf_view::HeaderForm::Narrowest),
            "side {index}'s form"
        );
        let tooltip = crate::system_preview::DRAWN_CONTROLS.with_borrow(|drawn| {
            drawn
                .get(&format!("pdf-more-{index}"))
                .and_then(|more| more.tooltip.clone())
        });
        assert_eq!(tooltip.as_deref(), Some(holds), "side {index}'s more menu");
    }
    let body = bounds("pdf-side-1/body", cx);
    assert!(
        body.size.height >= minimum - slack,
        "the page {body:?} keeps its minimum {minimum:?}"
    );
    assert!(cued("pdf-side-1", cx).0, "the region cues the rest");
    written::forget();
    draw(cx);
    assert!(
        written::get("pdf-position-status-1").is_some()
            && !written::lies_in("pdf-position-status-1", "pdf-side-1/header"),
        "the position's live region lies outside the header's region"
    );
    // And over none of the side's controls or its page, which an
    // assistive technology's hit test would otherwise miss for it: laid
    // over the whole side, it covered Fit, −, +, the page number and the
    // page.
    let uncovered = |cx: &mut VisualTestContext, at: &str| {
        written::forget();
        draw(cx);
        let status = written::get("pdf-position-status-1")
            .and_then(|written| written.node.bounds())
            .expect("the position's live region is drawn");
        for selector in [
            "pdf-system-1",
            "pdf-retry-1",
            "pdf-back-1",
            "pdf-forward-1",
            "pdf-page-number-1",
            "pdf-link-1",
            "pdf-zoom-3",
            "pdf-zoom-4",
            "pdf-zoom-5",
            "pdf-zoom-menu-1",
            "pdf-more-1",
            "pdf-side-1/body",
        ] {
            let Some(drawn) = cx.debug_bounds(selector) else {
                continue;
            };
            let drawn = node_bounds(cx, drawn);
            assert!(
                status.x1 <= drawn.x0
                    || drawn.x1 <= status.x0
                    || status.y1 <= drawn.y0
                    || drawn.y1 <= status.y0,
                "{at}: the position's live region {status:?} covers {selector} {drawn:?}"
            );
        }
    };
    uncovered(cx, "at the header's top");
    // Tab moves through each side's narrowest header from the page
    // number (Previous is unavailable on the first page): Next and the
    // "more" menu, at 13 and 18 pt.
    let sides = [
        (("pdf-side-0", "pdf-side-header-0"), 0),
        (("pdf-side-1", "pdf-side-header-1"), 1),
    ];
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        draw(cx);
        for (side, index) in sides {
            let controls = ["pdf-forward", "pdf-more"]
                .map(|name| control(name, index))
                .to_vec();
            let at = format!("{} at {text} pt", side.0);
            walk(cx, &at, side, &control("pdf-page-number", index), &controls);
        }
        // Scrolled to its end, After's header leaves its controls
        // uncovered too.
        let list = reveal("pdf-side-1", &app, cx);
        cx.update(|window, _| {
            let end = list.scroll().max_offset().y;
            list.scroll().set_offset(point(px(0.), -end));
            window.refresh();
        });
        uncovered(
            cx,
            &format!("at {text} pt with the header scrolled to its end"),
        );
        // Scrolled to its end, the region cues the controls above it
        // alone: a thumb at its track's end, or where it is too short
        // for one, a fade at its top edge.
        let (cue, height) = cued("pdf-side-1", cx);
        assert!(
            cue,
            "at {text} pt, scrolled to its end, the {height:?} region cues the controls above it alone"
        );
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A 3D model's details, a label beneath the model, give way within
/// their own scroll: where the side's room takes part of their height,
/// their scroll area shrinks with it, so it lies whole in what is left
/// and every line stays within its reach. Down a 461 px window at 13 pt,
/// from 980 to 490 px tall, the side once clipped the details' scroll
/// area, as tall as their lines, and cut them mid-line out of its reach;
/// shrinking, it still kept its own padding, 13 px in an 11 px room.
#[cfg(target_os = "linux")]
#[gpui::test]
async fn a_model_s_details_give_way_within_their_own_scroll(cx: &mut TestAppContext) {
    let obj = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    let input = file_commits(&[
        ("first", &[("note.txt", b"first\n".as_slice())]),
        ("second", &[("shape.obj", obj.as_slice())]),
    ]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    let index = app.read_with(cx, |app, _| {
        app.files
            .iter()
            .position(|file| file.path() == std::path::Path::new("shape.obj"))
            .expect("the commit adds the model")
    });
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(index, window, cx)));
    settle(&app, cx).await;
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    let slack = px(0.5);
    let bounds = |selector: &'static str, cx: &mut VisualTestContext| {
        cx.debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is drawn"))
    };
    let mut probe_foot = |h: u16| -> Pixels {
        // Approach `h` from `980` (the top-down walk) so `ScrollCue`'s
        // header gutter stays in the descending state across probes.
        cx.simulate_resize(size(px(461.), px(980.)));
        draw(cx);
        if h != 980 {
            cx.simulate_resize(size(px(461.), px(h as f32)));
            draw(cx);
        }
        bounds("model-side-1/foot", cx).size.height
    };
    let whole = probe_foot(980);
    let mut heights = vec![490u16, 980];
    if probe_foot(490) < slack {
        let (mut lo, mut hi) = (490u16, 980u16);
        while hi - lo > 1 {
            let mid = lo + (hi - lo) / 2;
            if probe_foot(mid) < slack {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        heights.extend([hi, (hi + 2).min(980)]);
    }
    let t_low = *heights
        .iter()
        .find(|&&h| h != 980 && h != 490)
        .unwrap_or(&490);
    if probe_foot(490) <= whole - slack {
        let (mut lo, mut hi) = (490u16, 980u16);
        while hi - lo > 1 {
            let mid = lo + (hi - lo) / 2;
            if probe_foot(mid) <= whole - slack {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        heights.extend([lo.saturating_sub(2).max(490), lo, hi]);
        if t_low < lo {
            heights.push((t_low + lo) / 2);
        }
    }
    heights.sort_unstable();
    heights.dedup();
    let mut walk = Vec::new();
    for height in heights.into_iter().rev() {
        cx.simulate_resize(size(px(461.), px(height as f32)));
        draw(cx);
        walk.push((
            height,
            bounds("model-side-1/foot", cx),
            bounds("model-details-1", cx),
        ));
    }
    let mut met = false;
    for (height, foot, details) in walk {
        if foot.size.height < slack || foot.size.height > whole - slack {
            continue;
        }
        met = true;
        assert!(
            details.top() >= foot.top() - slack && details.bottom() <= foot.bottom() + slack,
            "13 pt in 461 × {height}: the details' scroll area {details:?} lies whole in what is left of their room {foot:?}"
        );
    }
    assert!(met, "the walk meets the details giving way in part");
}

/// A 3D model's details cue the lines beyond their room with a visible
/// scrollbar at their edge while they overflow, as a comparable bounded
/// scroll area does (the commit inspector's message), and draw none where
/// they fit. Their room holds their padding and four of their lines, so
/// in a 1,480 × 980 window at 13 pt a triangle's details show whole with
/// no scrollbar. Where they overflow, at 13 and 18 pt down a 461 px
/// window from 980 to 490 px tall, where the 88 px side wraps them far
/// past their room, and in 1,000 and 1,480 px windows, a scrollbar cues
/// them, and where they have their whole room its thumb is shorter than
/// its track and moves to the track's end as they scroll to theirs.
/// Capped at an unscaled 48 px, the kit's shortest thumb, the thumb
/// filled its track and never moved. Their scroll area, shrunk to a
/// sliver where the side gave them part of their room, once showed part
/// of their lines with no sign that the rest scrolled. Where the side
/// gives them less than the shortest track a thumb moves along
/// ([`crate::tags::SHORTEST_SCROLL_TRACK`]), they draw no scrollbar but
/// fade the edge their lines continue past, the bottom's at their top and
/// the top's alone at their end, a wheel still scrolls them to the end of
/// their lines and back, and any thumb drawn lies within its track:
/// between about 16 and 56 px the kit's 48 px thumb once ran out of its
/// track against the scroll, or barely moved (at 13 pt in a 461 × 688
/// window, a 52.5 px room drew one). That a foot draws none where its
/// lines fit is also
/// `system_preview::tests::a_side_s_foot_cues_its_scroll_only_while_it_overflows`.
#[cfg(target_os = "linux")]
#[gpui::test]
async fn a_model_s_details_cue_their_scroll_while_they_overflow(cx: &mut TestAppContext) {
    let obj = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    let input = file_commits(&[
        ("first", &[("note.txt", b"first\n".as_slice())]),
        ("second", &[("shape.obj", obj.as_slice())]),
    ]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    cx.update(|_, cx| appearance::ThemeChoice::Midnight.apply(None, cx));
    let index = app.read_with(cx, |app, _| {
        app.files
            .iter()
            .position(|file| file.path() == std::path::Path::new("shape.obj"))
            .expect("the commit adds the model")
    });
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(index, window, cx)));
    settle(&app, cx).await;
    let bounds = |selector: &'static str, cx: &mut VisualTestContext| {
        cx.debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is drawn"))
    };
    let bar = gpui_kit::component::scroll::Scrollbar::width();
    let thumb = |area: Bounds<Pixels>, cx: &mut VisualTestContext| {
        let track = Bounds::new(
            point(area.right() - bar - px(4.), area.top()),
            size(bar + px(4.), area.size.height),
        );
        crate::tags::tests::painted_thumb(cx, track)
    };
    let wheel = |area: Bounds<Pixels>, by: f32, cx: &mut VisualTestContext| {
        cx.simulate_event(ScrollEvent {
            position: area.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(by))),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
            source: Default::default(),
        });
        draw(cx);
    };
    let (mut moved, mut short, mut rooms) = (0, 0, Vec::new());
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(461.), px(980.)));
        draw(cx);
        let max_room = bounds("model-details-1", cx).size.height;
        let mut probe_area = |h: u16| -> Pixels {
            // Approach `h` from `980` (the top-down walk) so `ScrollCue`'s
            // header gutter stays in the descending state across probes.
            cx.simulate_resize(size(px(461.), px(980.)));
            draw(cx);
            if h != 980 {
                cx.simulate_resize(size(px(461.), px(h as f32)));
                draw(cx);
            }
            bounds("model-details-1", cx).size.height
        };
        let a_490 = probe_area(490);
        let a_980 = probe_area(980);
        let mut key_heights = vec![490u16, 980];
        let mut t16 = None;
        let mut t_track = None;
        let mut t_whole = None;
        for (kind, thresh) in [
            (0, px(16.)),
            (1, crate::tags::SHORTEST_SCROLL_TRACK),
            (2, max_room - px(0.5)),
        ] {
            if a_490 < thresh && a_980 >= thresh {
                let (mut lo, mut hi) = (490u16, 980u16);
                while hi - lo > 1 {
                    let mid = lo + (hi - lo) / 2;
                    if probe_area(mid) < thresh {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                key_heights.extend([lo.saturating_sub(2).max(490), lo, hi, (hi + 2).min(980)]);
                match kind {
                    0 => t16 = Some(hi),
                    1 => t_track = Some(lo),
                    _ => t_whole = Some(hi),
                }
            }
        }
        if let (Some(a), Some(b)) = (t16, t_track)
            && a < b
        {
            key_heights.push((a + b) / 2);
        }
        if let (Some(a), Some(b)) = (t_track, t_whole)
            && a < b
        {
            key_heights.push((a + b) / 2);
        }
        key_heights.sort_unstable();
        key_heights.dedup();
        let sizes = key_heights
            .into_iter()
            .rev()
            .map(|height| (461., height as f32))
            .chain([(1000., 980.), (1480., 980.)]);
        let mut whole = Pixels::ZERO;
        for (width, height) in sizes {
            cx.simulate_resize(size(px(width), px(height)));
            draw(cx);
            let at = format!("{text} pt in {width} × {height}");
            let area = bounds("model-details-1", cx);
            let lines = bounds("model-details-lines-1", cx);
            let overflows = lines.size.height > area.size.height + px(0.005);
            if (text, width) == (13, 1480.) {
                assert!(
                    !overflows,
                    "{at}: the details {lines:?} fit their room {area:?}"
                );
            }
            if !overflows {
                assert!(
                    thumb(area, cx).is_none(),
                    "{at}: the details {lines:?} fit their room {area:?}, with no scrollbar"
                );
                continue;
            }
            whole = whole.max(area.size.height);
            // Too short for a thumb that moves, they draw no scrollbar
            // and fade the edge their lines continue past.
            if area.size.height < crate::tags::SHORTEST_SCROLL_TRACK {
                let fades = crate::tags::tests::painted_fades;
                assert!(
                    thumb(area, cx).is_none()
                        && cx.debug_bounds("model-details-1/scrollbar").is_none(),
                    "{at}: the details' room {area:?}, too short for a thumb that moves, draws no scrollbar"
                );
                // A room a few pixels tall takes a fade a pixel tall at
                // most, a quarter of it.
                let (top, bottom) = fades(cx, area);
                assert!(
                    area.size.height < px(4.) || (top.is_none() && bottom.is_some()),
                    "{at}: at their top the details {area:?} fade their bottom edge alone, not {top:?} and {bottom:?}"
                );
                if area.size.height >= px(16.) {
                    // With no scrollbar they still scroll, to the end
                    // of their lines and back, and fade the edge their
                    // lines then continue past.
                    wheel(area, -10_000., cx);
                    let end = bounds("model-details-lines-1", cx);
                    assert!(
                        end.top() < lines.top() && (end.bottom() - area.bottom()).abs() < px(0.5),
                        "{at}: the details {area:?}, with no scrollbar, scroll their lines {lines:?} to their end {end:?}"
                    );
                    let (top, bottom) = fades(cx, area);
                    assert!(
                        top.is_some() && bottom.is_none(),
                        "{at}: at their end the details {area:?} fade their top edge alone, not {top:?} and {bottom:?}"
                    );
                    wheel(area, 10_000., cx);
                    let back = bounds("model-details-lines-1", cx);
                    assert!(
                        (back.top() - lines.top()).abs() < px(0.5),
                        "{at}: the details scroll back to their top {lines:?}, not {back:?}"
                    );
                    short += 1;
                }
                continue;
            }
            let top = thumb(area, cx).unwrap_or_else(|| {
                panic!("{at}: the details {area:?} cue the rest of their lines {lines:?} with a scrollbar")
            });
            assert!(
                top.top() >= area.top() && top.bottom() <= area.bottom(),
                "{at}: the thumb {top:?} lies within its track {area:?}"
            );
            if area.size.height < whole - px(0.5) {
                continue;
            }
            // With their whole room, the thumb, inset 4 px from each of
            // the track's ends, is shorter than the track and moves.
            assert!(
                top.size.height < area.size.height - px(9.),
                "{at}: the thumb {top:?} is shorter than its track {area:?}"
            );
            wheel(area, -10_000., cx);
            let end = thumb(area, cx).expect("a thumb at the details' end");
            assert!(
                end.top() > top.top() + px(1.)
                    && (area.bottom() - end.bottom() - px(4.)).abs() < px(0.5),
                "{at}: scrolled to their end, the thumb {top:?} moves to its track's end {end:?} in {area:?}"
            );
            wheel(area, 10_000., cx);
            moved += 1;
        }
        rooms.push(whole);
    }
    assert!(
        moved >= 2,
        "the walk meets details with their whole room that overflow"
    );
    assert!(
        short >= 1,
        "the walk meets details partly given way to a room too short for a thumb that moves"
    );
    // Their room holds the same lines at either size, so it scales.
    let scale = rooms[1] / rooms[0];
    assert!(
        (scale - 18. / 13.).abs() < 0.05,
        "their room {rooms:?} scales with the interface size"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A seed releases the app it built once it ends, and with it the
/// window and the preference, operation and reader threads the app
/// started. The window context `add_window_view` hands out holds the app
/// until the test context quits, and the test macro's teardown once quit
/// only the app, which the test platform ignores: every seed's app lived
/// on, about 15 MB a seed, and the app suite at 20 iterations grew past
/// 20 GB until the kernel killed it (`vendor/gpui-pre-macros`). Each
/// seed finds the app of the seed before it gone.
#[gpui::test(iterations = 2)]
async fn each_seed_releases_the_app_it_built(cx: &mut TestAppContext) {
    thread_local! {
        /// The app the previous seed on this test's thread built.
        static EARLIER: std::cell::RefCell<Option<std::rc::Weak<gpui::AppCell>>> =
            const { std::cell::RefCell::new(None) };
    }
    let earlier = EARLIER.with(|earlier| earlier.replace(Some(std::rc::Rc::downgrade(&cx.app))));
    if let Some(earlier) = earlier {
        assert_eq!(
            earlier.strong_count(),
            0,
            "the previous seed's app is still held"
        );
    }
    let (_fixture, _app, _cx) = history_window(cx).await;
}

/// A seed's app quits as a real one does, waiting for what its quit
/// observers queue on its own threads, even in a test that never let the
/// scheduler park: here the repository session save and the preferences
/// barrier answer from the preferences thread while the shutdown waits.
/// The test macro's teardown quit with parking forbidden, so such a reply
/// tripped GPUI's check that no other thread wakes a deterministic test,
/// and on a loaded host any seed could fail with "Detected activity on
/// thread gitturtle-preferences" (`vendor/gpui-pre-macros`). The thread is
/// held until the shutdown has polled the app's observers, so the replies
/// land then every time; the check runs as the seed ends.
#[gpui::test]
fn a_seed_quits_while_its_saves_answer_from_their_thread(cx: &mut TestAppContext) {
    let commits = vec![crate::commit_message::tests::commit("a", "Title", "Body.")];
    let (app, cx) = crate::copy_feedback::tests::history(cx, commits);
    let mut held = Some(app.read_with(cx, |app, _| app.preferences_writer.hold()));
    let app = app.downgrade();
    cx.update(|_, cx| {
        // Registered after the app's own, so the shutdown calls this once
        // they have queued their saves, and polls it after theirs.
        cx.on_app_quit(move |cx| {
            let (done, answered) = std::sync::mpsc::channel();
            let marker = app.update(cx, |app, _| {
                app.preferences_writer.submit(move || {
                    let _ = done.send(());
                    Ok(())
                })
            });
            let held = held.take();
            async move {
                drop(held);
                if marker.is_ok() {
                    answered.recv().expect("the preferences thread answered");
                }
            }
        })
        .detach();
    });
}

/// One height per row kind: the header's profile picker is as tall as
/// Settings beside it and on the same line, labelled in a wide window,
/// as its icon below the 800 px breakpoint and in the compact header, at
/// 13 and 18 pt: the 461 × 400 window is too short for the full chrome.
/// In the full header it was a 36 px tile, 50 px at 18 pt, beside the
/// 28 px Settings, 39 px at 18 pt.
#[gpui::test]
async fn the_profile_picker_is_as_tall_as_the_headers_controls(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window(cx).await;
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        for (width, height) in [
            (1480., 800.),
            (1000., 800.),
            (760., 800.),
            (461., 800.),
            (461., 400.),
        ] {
            cx.simulate_resize(size(px(width), px(height)));
            settle(&app, cx).await;
            draw(cx);
            let at = format!("{text} pt at {width} × {height}");
            assert_eq!(
                predicted_chrome(&app, cx).1.is_compact(),
                height < 800.,
                "{at}: the compact header only in the short window"
            );
            let mut bounds = |selector: &'static str| {
                cx.debug_bounds(selector)
                    .unwrap_or_else(|| panic!("{at}: {selector}"))
            };
            let (profile, settings) = (bounds("profile-button"), bounds("settings"));
            assert_eq!(
                profile.size.height, settings.size.height,
                "{at}: the profile {profile:?} beside Settings {settings:?}"
            );
            assert_eq!(profile.center().y, settings.center().y, "{at}: one line");
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A write's fresh outcome in the status line is kept for each outcome,
/// font, size and scale factor drawn lately, as the line's whole text
/// is (`STATUS_TEXT`): two outcomes drawn in turn three times are
/// measured twice in all. Its one slot measured each again whenever the
/// other had been drawn, as two windows, each with its own outcome,
/// drawn in turn did on every frame.
#[gpui::test]
async fn two_status_outcomes_drawn_in_turn_are_measured_once_each(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window(cx).await;
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    // Empty, as a GPUI test's seeds share the thread and its cache.
    STATUS_OUTCOME.with_borrow_mut(|cache| *cache = Measured::new());
    let before = STATUS_OUTCOME_MEASURED.with(std::cell::Cell::get);
    for _ in 0..3 {
        for outcome in ["Staged 2 files", "Unstaged 1 file"] {
            app.update(cx, |app, cx| {
                app.record_outcome(&repository, outcome.into(), cx);
                cx.notify();
            });
            draw(cx);
            assert_eq!(
                app.read_with(cx, |app, _| app.fresh_outcome().map(str::to_owned)),
                Some(outcome.to_owned()),
                "the line shows {outcome:?}"
            );
        }
    }
    assert_eq!(
        STATUS_OUTCOME_MEASURED.with(std::cell::Cell::get) - before,
        2,
        "each outcome is measured once"
    );
}

/// Tiling window managers such as Hyprland ignore the window's minimum
/// size, so a half-screen tile is often 600–800 px wide, and at a
/// fractional scale a half tile of a display about 1,000 logical pixels
/// wide is 460–560 px wide and shorter than the minimum height.
#[gpui::test]
async fn narrow_windows_keep_the_inspector_whole_and_the_header_on_one_row(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, cx) = history_window(cx).await;

    let one_row = appearance::ui_size(60.);
    for (width, height) in [
        (1000., 680.),
        (800., 718.),
        (664., 718.),
        (600., 718.),
        (560., 718.),
        (493., 526.),
        (460., 526.),
    ] {
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        let files = cx
            .debug_bounds("commit-inspector-files")
            .expect("the inspector lists the commit's files");
        assert!(
            files.right() <= px(width),
            "inspector clipped at {width}: {files:?}"
        );
        // One row holds down to a half tile of a 1366 px display; a
        // narrower header wraps rather than clipping.
        if width >= 640. {
            let header = cx.debug_bounds("repository-header").unwrap();
            assert!(
                header.size.height < one_row,
                "header wrapped at {width}: {header:?}"
            );
        }
        // A label-less kit button is a square icon button; the compact
        // profile button must keep its whole icon rather than a sliver.
        let profile = cx.debug_bounds("profile-button").unwrap();
        assert!(
            profile.right() <= px(width),
            "profile at {width}: {profile:?}"
        );
        if width < COMPACT_HEADER_WIDTH {
            assert_eq!(profile.size.width, appearance::ui_size(28.), "at {width}");
        }
        let sidebar = cx.debug_bounds("history-sidebar").is_some();
        let rail = cx.debug_bounds("repository-rail").is_some();
        assert_eq!(
            (sidebar, rail),
            (width >= SIDEBAR_FIT_WIDTH, width < SIDEBAR_FIT_WIDTH),
            "navigation at {width}"
        );
    }
    // Width alone hides the navigation; the user's choice is untouched.
    app.read_with(cx, |app, _| {
        assert!(app.sidebar);
        assert!(app.history_sidebar);
    });
    cx.simulate_resize(size(px(1000.), px(680.)));
    draw(cx);
    assert!(cx.debug_bounds("history-sidebar").is_some());

    // Compare's path row keeps its buttons in the preview column.
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    for (width, height) in [(1000., 680.), (600., 718.), (493., 526.), (460., 526.)] {
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        let files = cx
            .debug_bounds("commit-inspector-files")
            .expect("Compare keeps the commit's files");
        assert!(
            files.right() <= px(width),
            "Compare files clipped at {width}: {files:?}"
        );
        // Blame, or the File actions menu that holds it where the whole
        // path needs the room, is the row's last control.
        let blame = cx
            .debug_bounds("open-blame")
            .or_else(|| cx.debug_bounds("file-actions-menu"))
            .expect("a text comparison offers Blame");
        assert!(
            blame.right() <= files.left(),
            "Blame under the inspector at {width}: {blame:?}, files {files:?}"
        );
    }
}

/// The commit inspector's message toolbar ends above "Changed files",
/// and the toolbar, its copy controls and the commit's Actions, and the
/// files stay in the window.
fn assert_inspector_whole(cx: &mut VisualTestContext, width: f32, state: &str) {
    let window = Bounds::new(point(px(0.), px(0.)), size(px(width), px(10_000.)));
    let files = cx.debug_bounds("commit-inspector-files").unwrap();
    let header = cx.debug_bounds("changed-files-header").unwrap();
    let toolbar = cx.debug_bounds("commit-message-toolbar").unwrap();
    assert!(
        toolbar.bottom() <= files.top() && toolbar.bottom() <= header.top(),
        "{state}: toolbar {toolbar:?} over Changed files {header:?}"
    );
    assert!(within(files, window), "{state}: files {files:?}");
    for id in ["copy-message", "copy-commit", "commit-recovery-menu"] {
        let control = cx.debug_bounds(id).unwrap();
        assert!(
            within(control, toolbar) && control.left() >= files.left(),
            "{state}: {id} {control:?} outside the {toolbar:?} toolbar"
        );
    }
}

/// The status bar reports the working tree in Changes: from the moment it
/// is shown, and through a working preview, whose file list holds only the
/// previewed file. Back in History the commit's own count returns, and one
/// file is singular.
#[gpui::test]
async fn changes_reports_the_working_tree_in_the_status_bar(cx: &mut TestAppContext) {
    let (fixture, app, cx) = history_window_from(cx, &history_script(2, 1)).await;
    settle(&app, cx).await;
    let status = |cx: &mut VisualTestContext| cx.read(|cx| app.read(cx).status.clone());
    assert!(
        status(cx).starts_with("1 changed file · "),
        "{}",
        status(cx)
    );

    // The import leaves the index empty, so notes.txt is a staged deletion.
    let worktree = fixture.path().join("narrow");
    for name in ["a.txt", "b.txt"] {
        std::fs::write(worktree.join(name), "new\n").unwrap();
    }
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    settle(&app, cx).await;
    assert_eq!(status(cx), "3 working changes · 1 staged");

    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let index = app
                .work_status
                .as_ref()
                .unwrap()
                .entries
                .iter()
                .position(|entry| entry.path == std::path::Path::new("a.txt"))
                .unwrap();
            app.select_working(index, gitturtle_core::ChangeArea::Unstaged, window, cx);
        })
    });
    settle(&app, cx).await;
    assert!(
        status(cx).starts_with("3 working changes · 1 staged · content read "),
        "{}",
        status(cx)
    );

    cx.update(|window, cx| app.update(cx, |app, cx| app.back_to_history(window, cx)));
    settle(&app, cx).await;
    assert_eq!(status(cx), "1 changed file");
}

/// A measured timing in the status line reads whole or gives way whole,
/// with the parts after it, never cut mid-number: at 18 pt in Compare
/// and History, in a 461 × 490 half tile and the default 1,000 × 680
/// window, the line draws the whole parts of its text that fit its box,
/// all of them where they fit, the hints beside it in the form they
/// take for the line's ellipsis. In the half tile Compare's whole hints,
/// "Esc Back to history · ↑↓ Files", 250 px, left the 307 px of
/// "1 changed file · content read 12.3 ms" a 161 px line, Cancel's room
/// in it, which cut it inside a part; the app showed it cut mid-number.
#[gpui::test]
async fn the_status_lines_timing_reads_whole_or_gives_way_whole(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window(cx).await;
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    let weight = cx.update(|window, _| window.text_style().font_weight);
    let mut gave_way = Vec::new();
    for (mode, status) in [
        ("Compare", "1 changed file · content read 12.3 ms"),
        ("History", "History rows 1–1 · 12.3 ms · captured snapshot"),
    ] {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| match mode {
                "Compare" => app.select_file(0, window, cx),
                _ => app.back_to_history(window, cx),
            })
        });
        settle(&app, cx).await;
        app.update(cx, |app, cx| {
            app.status = status.into();
            cx.notify();
        });
        for (width, height) in [(461., 490.), (1000., 680.)] {
            cx.simulate_resize(size(px(width), px(height)));
            draw(cx);
            let at = format!("{mode} at 18 pt in {width} × {height}");
            let drawn =
                cx.update(|window, cx| app.update(cx, |app, cx| app.status_line_drawn(window, cx)));
            let line = cx.debug_bounds("status-line").expect("the status line");
            let hints = cx.debug_bounds("status-hints");
            let need = cx
                .update(|window, _| shaped_width(&drawn, appearance::ui_text(10.), weight, window));
            let parts: Vec<&str> = status.split(STATUS_SEPARATOR).collect();
            let kept = (1..=parts.len())
                .find(|&count| drawn == parts[..count].join(STATUS_SEPARATOR))
                .unwrap_or_else(|| panic!("{at}: {drawn:?} is whole parts of {status:?}"));
            assert!(
                kept == 1 || need <= line.size.width,
                "{at}: {drawn:?}, {need:?} wide, whole in the line {line:?}"
            );
            assert!(
                hints.is_none_or(|hints| line.right() <= hints.left()),
                "{at}: the line {line:?} before the hints {hints:?}"
            );
            if width == 1000. {
                assert_eq!(drawn, status, "{at}: the whole line");
            } else if kept < parts.len() {
                gave_way.push(mode);
            }
        }
    }
    assert!(
        gave_way.contains(&"Compare"),
        "Compare's timing gives way in the half tile"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The status line's whole text is measured as layout lays it out, one
/// rounding with parts or without: at scale 1.5, where a device pixel
/// is two thirds of a pixel, a status without parts whose shaped width
/// rounds up to an odd whole pixel, between two device pixels, measures
/// the device pixel after it, as a status with parts measures its whole
/// text (`laid_out_text_width`). Rounded to a whole pixel only, a text
/// without parts measured a third of a pixel less than layout gives it,
/// so the bar could fit it beside spare hints in one place and find it
/// cut in another. History's keyboard hint forms are measured the same
/// way at every size from 13 to 18 pt, among them forms whose whole pixel
/// lies between two device pixels, which a whole pixel alone measured
/// short of the parts fit's room for them.
#[gpui::test]
async fn the_status_lines_whole_width_rounds_one_way_at_a_fractional_scale(
    cx: &mut TestAppContext,
) {
    const STATUSES: [&str; 8] = [
        "Up to date",
        "Ready",
        "Refreshed",
        "Nothing to commit",
        "Up to date with origin",
        "Reached the end of this captured history",
        "Loading history",
        "Fetched origin",
    ];
    let (_fixture, app, cx) = history_window(cx).await;
    cx.update(|window, _| window.set_scale_factor(1.5));
    draw(cx);
    // History's keyboard hints, each form the bar can draw measured as
    // layout lays it out, at each interface size: the forms whose whole
    // pixel lies between two device pixels are the ones a whole pixel
    // alone measured short.
    let mut boundary_forms = Vec::new();
    for interface in 13..=18 {
        cx.update(|window, cx| appearance::apply_text_sizes(interface, 12, window, cx));
        draw(cx);
        cx.update(|window, cx| {
            let hints = app
                .update(cx, |app, cx| app.key_hints(window, cx))
                .expect("History's keyboard hints");
            let widths = app.read(cx).status_widths(&hints, window);
            let weight = window.text_style().font_weight;
            for (form, width) in &widths.forms {
                let shaped = shaped_width(form, appearance::ui_text(10.), weight, window);
                assert_eq!(
                    *width,
                    laid_out_text_width(shaped, window),
                    "at {interface} pt the hint form {form:?} measures what layout gives it"
                );
                if (f32::from(shaped.ceil()) * 1.5).fract() != 0. {
                    boundary_forms.push((interface, form.clone()));
                }
            }
        });
    }
    assert!(
        !boundary_forms.is_empty(),
        "a hint form whose whole pixel lies between two device pixels"
    );
    // The interface size whose status text first has such a status.
    let mut widths = Vec::new();
    let interface = (13..=18).find(|interface| {
        cx.update(|window, cx| appearance::apply_text_sizes(*interface, 12, window, cx));
        draw(cx);
        cx.update(|window, _| {
            let weight = window.text_style().font_weight;
            STATUSES.iter().any(|text| {
                let shaped = shaped_width(text, appearance::ui_text(10.), weight, window);
                widths.push((*interface, *text, shaped));
                (f32::from(shaped.ceil()) * 1.5).fract() != 0.
            })
        })
    });
    assert!(
        interface.is_some(),
        "a status whose whole pixel lies between two device pixels: {widths:?}"
    );
    cx.update(|window, _| {
        let weight = window.text_style().font_weight;
        let shaped = |text: &str| shaped_width(text, appearance::ui_text(10.), weight, window);
        let boundary = STATUSES
            .iter()
            .find(|text| (f32::from(shaped(text).ceil()) * 1.5).fract() != 0.)
            .expect("the status found above");
        let laid = laid_out_text_width(shaped(boundary), window);
        assert!(
            laid > shaped(boundary).ceil(),
            "{boundary:?} lays out past its whole pixel, at {laid:?}"
        );
        assert_eq!(
            whole_status_width(boundary, window),
            laid,
            "{boundary:?}, without parts, measures what layout gives it"
        );
        let parts = format!("{boundary}{STATUS_SEPARATOR}content read 12.3 ms");
        assert_eq!(
            whole_status_width(&parts, window),
            laid_out_text_width(shaped(&parts), window),
            "{parts:?}, with parts, measures what layout gives it"
        );
    });
    cx.update(|window, cx| {
        appearance::apply_text_sizes(appearance::DEFAULT_INTERFACE_TEXT_SIZE, 12, window, cx)
    });
}

/// A status line that drops a part or ends in an ellipsis reads whole to
/// assistive technology and on hover, as a dialog's cut error line does:
/// at 18 pt in Compare in a 461 × 490 half tile, "1 changed file ·
/// content read 12.3 ms" draws "1 changed file", and "Reached the end of
/// this captured history", with no parts, ends in an ellipsis; each is
/// the line's accessible value whole, and a hover shows it whole in the
/// app's tooltip once the shared delay has passed. In 1,000 × 680 each
/// is drawn whole, and a hover shows no tooltip. A dropped part left no
/// sign that more was there, and the line had no accessible text.
#[gpui::test]
async fn a_shortened_status_line_reads_whole_and_on_hover(cx: &mut TestAppContext) {
    use crate::native_accessibility::written;
    use crate::tags::tests::hovered_tooltips;
    let (_fixture, app, cx) = history_window(cx).await;
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    let weight = cx.update(|window, _| window.text_style().font_weight);
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    for (status, shortened) in [
        ("1 changed file · content read 12.3 ms", "1 changed file"),
        ("Reached the end of this captured history", ""),
    ] {
        app.update(cx, |app, cx| {
            app.status = status.into();
            cx.notify();
        });
        for (width, height) in [(461., 490.), (1000., 680.)] {
            cx.simulate_resize(size(px(width), px(height)));
            written::forget();
            draw(cx);
            let at = format!("{status:?} at 18 pt in Compare in {width} × {height}");
            let drawn =
                cx.update(|window, cx| app.update(cx, |app, cx| app.status_line_drawn(window, cx)));
            let line = cx.debug_bounds("status-line").expect("the status line");
            let need = cx
                .update(|window, _| shaped_width(&drawn, appearance::ui_text(10.), weight, window));
            let whole = width == 1000.;
            if whole {
                assert!(
                    drawn == status && need <= line.size.width,
                    "{at}: drawn whole, {drawn:?} {need:?} in {line:?}"
                );
            } else if shortened.is_empty() {
                assert!(
                    drawn == status && need > line.size.width,
                    "{at}: ends in an ellipsis, {drawn:?} {need:?} in {line:?}"
                );
            } else {
                assert_eq!(drawn, shortened, "{at}: drops its timing");
            }
            let value =
                written::get("status-line").and_then(|line| line.node.value().map(str::to_owned));
            assert_eq!(value.as_deref(), Some(status), "{at}: its accessible value");
            assert_eq!(
                hovered_tooltips(cx, "status-line"),
                usize::from(!whole),
                "{at}: a tooltip only where it is shortened"
            );
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A hover's tooltip on the status line answers for the frame drawn
/// last, its text, width and text size together, whatever changed
/// during the hover's delay: at 18 pt in Compare in a 461 × 490 half
/// tile, "1 changed file · content read 12.3 ms" draws "1 changed file"
/// and a hover shows it whole; "2 changed files · content read 4.5 ms"
/// taking its place during the delay, the hover shows the new text;
/// "Ready", drawn whole, taking its place, none; and resized in one step
/// to 1,000 × 490 during the delay, where the line is whole, none. A
/// tooltip already shown keeps its text through a status change until
/// the pointer leaves the line. Decided from the frame the hover began
/// in, the tooltip showed the old text, or one for a line drawn whole.
#[gpui::test]
async fn a_status_change_during_the_hover_delay_is_answered_by_the_frame_drawn_last(
    cx: &mut TestAppContext,
) {
    const DELAY: std::time::Duration = std::time::Duration::from_millis(500);
    let (_fixture, app, cx) = history_window(cx).await;
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    cx.simulate_resize(size(px(461.), px(490.)));
    let set = |cx: &mut VisualTestContext, status: &str| {
        app.update(cx, |app, cx| {
            app.status = status.into();
            cx.notify();
        });
        draw(cx);
    };
    let (first, second) = (
        "1 changed file · content read 12.3 ms",
        "2 changed files · content read 4.5 ms",
    );
    set(cx, first);
    let line = cx.debug_bounds("status-line").expect("the status line");
    let rest = point(line.left() + px(20.), line.center().y);
    // A resize reads the pointer's place from the platform, which the
    // test platform puts at the window's corner, so before the resize's
    // frame draws the pointer is put back where it rests, as the
    // desktop reports it (`tags::tests`, the error lines' hover).
    let rests = std::rc::Rc::new(std::cell::Cell::new(None::<Point<Pixels>>));
    let _kept = cx.update(|window, cx| {
        let rests = rests.clone();
        let watcher = cx.new(|_| ());
        let observing = watcher.update(cx, |_, cx| {
            cx.observe_window_bounds(window, move |_, window, cx| {
                if let Some(position) = rests.get() {
                    window.dispatch_event(
                        gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                            position,
                            modifiers: Modifiers::default(),
                            pressed_button: None,
                        }),
                        cx,
                    );
                }
            })
        });
        (watcher, observing)
    });
    let popover = cx.read(|cx| {
        gpui_kit::Background::from(gpui_kit::component::Theme::global(cx).tokens.popover)
    });
    // The popover fills the frame paints: the page's own, and a tooltip.
    let popups = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| quad.background == popover)
                .count() as isize
        })
    };
    // What the tooltip shows once a hover's delay has passed, `change`
    // made as the pointer has come to rest on the line, and the popover
    // fills painted then; `leave` moves the pointer off until the
    // tooltip has gone, and gives the fills painted then.
    let hover = |cx: &mut VisualTestContext, change: &dyn Fn(&mut VisualTestContext)| {
        STATUS_TOOLTIP.take();
        rests.set(Some(rest));
        cx.simulate_mouse_move(rest, None, Modifiers::default());
        change(cx);
        cx.executor().advance_clock(DELAY);
        cx.run_until_parked();
        draw(cx);
        (STATUS_TOOLTIP.take(), popups(cx))
    };
    let leave = |cx: &mut VisualTestContext| {
        rests.set(None);
        cx.simulate_mouse_move(point(px(-1.), px(-1.)), None, Modifiers::default());
        cx.executor().advance_clock(DELAY);
        cx.run_until_parked();
        draw(cx);
        popups(cx)
    };
    let shown = |text: &str| Some(SharedString::from(text.to_owned()));

    let (tooltip, painted) = hover(cx, &|_| ());
    assert_eq!(tooltip, shown(first), "cut, its tooltip shows it whole");
    // Shown, it keeps its text until the pointer leaves.
    set(cx, second);
    assert_eq!(
        (STATUS_TOOLTIP.take(), popups(cx)),
        (None, painted),
        "a shown tooltip stays as shown through a status change"
    );
    assert_eq!(
        painted - leave(cx),
        1,
        "one tooltip, gone once the pointer leaves"
    );
    set(cx, first);
    let (tooltip, painted) = hover(cx, &|cx| set(cx, second));
    assert_eq!(
        tooltip,
        shown(second),
        "changed during the delay, the new text"
    );
    assert_eq!(painted - leave(cx), 1, "its one tooltip");
    let (tooltip, painted) = hover(cx, &|cx| set(cx, "Ready"));
    assert_eq!(
        (tooltip, painted - leave(cx)),
        (None, 0),
        "whole once changed during the delay, none"
    );
    set(cx, first);
    let (tooltip, painted) = hover(cx, &|cx| cx.simulate_resize(size(px(1000.), px(490.))));
    assert_eq!(
        (tooltip, painted - leave(cx)),
        (None, 0),
        "whole once resized during the delay, none"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The status line's tooltip shows a long text's first lines within the
/// bound a dialog's error line keeps (`tags::error_tooltip`): a read's
/// error of forty lines, as Git's stderr can make it, in History at 13
/// pt in 1,000 × 680, shows its first twelve, the last ending in an
/// ellipsis, while its accessible value keeps it whole. Unbounded, the
/// tooltip had no height of its own to keep and ran past the window.
#[gpui::test]
async fn a_long_status_error_shows_its_first_lines_on_hover(cx: &mut TestAppContext) {
    use crate::native_accessibility::written;
    use crate::tags::tests::hovered_tooltips;
    let (_fixture, app, cx) = history_window(cx).await;
    let report = (1..=40)
        .map(|line| format!("fatal: line {line} of the read's report"))
        .collect::<Vec<_>>()
        .join("\n");
    app.update(cx, |app, cx| {
        app.error = Some(report.clone());
        cx.notify();
    });
    written::forget();
    draw(cx);
    let value = written::get("status-line").and_then(|line| line.node.value().map(str::to_owned));
    assert_eq!(value.as_deref(), Some(report.as_str()), "its whole text");
    STATUS_TOOLTIP.take();
    assert_eq!(hovered_tooltips(cx, "status-line"), 1, "its tooltip");
    let shown = STATUS_TOOLTIP.take().expect("the tooltip's text");
    assert_eq!(shown.lines().count(), 12, "{shown:?}");
    assert!(
        shown.starts_with("fatal: line 1 of") && shown.ends_with("line 12 of the read's report…"),
        "{shown:?}"
    );
}

/// A status of more than one line draws one line of it, inside the bar,
/// its accessible value the whole text, and its tooltip the whole text
/// where the line is shortened: at 13 pt in 1,480 × 973, Git's two-line
/// report draws its first line in an ellipsis, a CRLF's carriage return
/// dropped; a read's error, whose parts are not known, naming a
/// repository at "/srv/a · b" draws its first line in an ellipsis, never
/// ending at "/srv/a"; a cloned repository's status whose path holds a
/// line break draws "Repository cloned" and the project's name, the path
/// giving way whole; "Git operation failed in" a path that holds one,
/// the status's first part, draws the path to its break in an ellipsis,
/// so it never reads as another, whole path; a status ending in a line
/// break draws whole, with no tooltip, and one beginning with one draws
/// its first line with text; and the marked tab's reason, once its
/// `.git` has moved away and Refresh found no repository there
/// (`repository_access::explain`), draws its reason in an ellipsis
/// without the folder on the line after it. Drawn whole, the reason laid
/// out as two lines centred in the 26 px bar, the first above its top
/// edge, where the page painted over it (native QA-106a N2). The texts
/// the line draws and carries are built once for a status, and a frame
/// that draws the same status again builds nothing.
#[gpui::test]
async fn a_status_of_more_lines_draws_only_its_first_line(cx: &mut TestAppContext) {
    use crate::native_accessibility::written;
    use crate::tags::tests::hovered_tooltips;
    let (fixture, app, cx) = history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    hold_quiet_reads_for_test(&app, cx);
    cx.simulate_resize(size(px(1480.), px(973.)));
    draw(cx);
    let check =
        |cx: &mut VisualTestContext, case: &str, whole: &str, shown: &str, shortened: bool| {
            STATUS_DRAWN.take();
            written::forget();
            draw(cx);
            let bar = cx.debug_bounds("status-bar").expect("the status bar");
            let line = cx.debug_bounds("status-line").expect("the status line");
            assert!(
                line.top() >= bar.top() && line.bottom() <= bar.bottom(),
                "{case}: the line {line:?} inside the bar {bar:?}"
            );
            let drawn = STATUS_DRAWN.take().expect("the status line drawn");
            assert_eq!(drawn.as_ref(), shown, "{case}: the line it draws");
            assert!(!drawn.contains(['\n', '\r']), "{case}: no line break drawn");
            // Drawn again, the same status draws the text built for it.
            let built = STATUS_TEXT_BUILT.get();
            app.update(cx, |_, cx| cx.notify());
            draw(cx);
            let again = STATUS_DRAWN.take().expect("the status line drawn again");
            assert_eq!(
                (again, STATUS_TEXT_BUILT.get()),
                (drawn, built),
                "{case}: drawn again, the text kept, nothing built"
            );
            let value =
                written::get("status-line").and_then(|line| line.node.value().map(str::to_owned));
            assert_eq!(
                value.as_deref(),
                Some(whole),
                "{case}: its accessible value"
            );
            STATUS_TOOLTIP.take();
            assert_eq!(
                hovered_tooltips(cx, "status-line"),
                usize::from(shortened),
                "{case}: a tooltip only for a shortened line"
            );
            assert_eq!(
                STATUS_TOOLTIP.take(),
                shortened.then(|| crate::tags::error_tooltip(whole)),
                "{case}: the tooltip shows the whole text"
            );
        };

    let report = "error: could not lock config file .git/config: Permission denied\r\n\
                  fatal: could not set upstream of HEAD to origin/main";
    app.update(cx, |app, cx| {
        app.error = Some(report.to_owned());
        cx.notify();
    });
    check(
        cx,
        "Git's report",
        report,
        "error: could not lock config file .git/config: Permission denied…",
        true,
    );

    // A read's error, its parts not known, naming a repository whose
    // path holds " · ": the break falls in its first part.
    let failed_read = "Git history read failed: fatal: '/srv/a · b' is not a working tree\n\
                       hint: open the repository's folder";
    app.update(cx, |app, cx| {
        app.error = Some(failed_read.to_owned());
        cx.notify();
    });
    check(
        cx,
        "a read's error naming a path with a separator",
        failed_read,
        "Git history read failed: fatal: '/srv/a · b' is not a working tree…",
        true,
    );

    app.update(cx, |app, cx| {
        app.error = None;
        cx.notify();
    });
    let path = "/srv/clones/a\nb";
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.register_completed_repository(
                path.into(),
                "Repository cloned",
                "demo-project",
                window,
                cx,
            )
        })
    });
    let cloned = app.read_with(cx, |app, _| app.status.clone());
    assert_eq!(
        cloned,
        format!("Repository cloned · demo-project · {path} · open its repository tab or folder")
    );
    check(
        cx,
        "a path with a line break",
        &cloned,
        "Repository cloned · demo-project",
        true,
    );

    // Another tab's write, its path the status's first part
    // (`GitTurtle::tab_operation_feedback`).
    let failed = "Git operation failed in /srv/a\nb";
    app.update(cx, |app, cx| {
        app.set_status_parts(&[failed, "open that tab for details"]);
        cx.notify();
    });
    check(
        cx,
        "a line break in the first part",
        &format!("{failed} · open that tab for details"),
        "Git operation failed in /srv/a…",
        true,
    );

    for (case, status, shown, shortened) in [
        (
            "a status ending in a line break",
            "Up to date\n",
            "Up to date",
            false,
        ),
        (
            "a status beginning with a line break",
            "\nFetched origin",
            "Fetched origin",
            true,
        ),
    ] {
        app.update(cx, |app, cx| {
            app.status = status.into();
            cx.notify();
        });
        check(cx, case, status, shown, shortened);
    }

    std::fs::rename(root.join(".git"), fixture.path().join("moved-git")).unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    settle(&app, cx).await;
    let reason = app.read_with(cx, |app, _| app.error.clone().expect("the window says why"));
    let (first, folder) = reason.split_once('\n').expect("the folder on its own line");
    let sentence = first
        .strip_suffix('.')
        .unwrap_or_else(|| panic!("the reason ends a sentence: {first}"));
    assert!(
        first.starts_with("This folder is not an available Git repository.")
            && folder.starts_with("Folder: "),
        "{reason}"
    );
    // The sentence's full stop gives way to the ellipsis.
    check(
        cx,
        "the marked tab's reason",
        &reason,
        &format!("{sentence}…"),
        true,
    );
}

/// The status line gives way only where its parts end, never inside a
/// part from user text: with a repository cloned into a folder whose
/// path holds " · " itself, at 13 pt in History at every fourth width
/// from 461 to 1,000 px, the line reads "Repository cloned", then the
/// project's name, the whole path and the hint after it, each part
/// after the first whole, so "Repository cloned" alone where the name
/// does not fit beside it, and the name without the path where the
/// path's head alone would fit. Split at each separator it held, the
/// line read "Repository cloned · demo-project · /srv/clones/a long
/// folder name", a whole path, and another one; with the notice one
/// part, a narrow line read "Repository cloned · de…".
#[gpui::test]
async fn the_status_line_keeps_a_path_whole_or_drops_it(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window(cx).await;
    let weight = cx.update(|window, _| window.text_style().font_weight);
    let (done, name) = ("Repository cloned", "demo-project");
    let head = "/srv/clones/a long folder name";
    let path = format!("{head} · b");
    let hint = "open its repository tab or folder";
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.register_completed_repository(path.clone().into(), done, name, window, cx)
        })
    });
    let notice = format!("{done} · {name}");
    let kept = [
        done.to_owned(),
        notice.clone(),
        format!("{notice} · {path}"),
        format!("{notice} · {path} · {hint}"),
    ];
    let read_as_whole = format!("{notice} · {head}");
    let (mut alone, mut dropped_whole) = (false, false);
    let mut probe_tier = |w: u16| -> usize {
        cx.simulate_resize(size(px(w as f32), px(680.)));
        draw(cx);
        let drawn =
            cx.update(|window, cx| app.update(cx, |app, cx| app.status_line_drawn(window, cx)));
        kept.iter()
            .position(|k| *k == drawn)
            .unwrap_or_else(|| panic!("at {w}: {drawn:?}"))
    };
    let t_461 = probe_tier(461);
    let t_1000 = probe_tier(1000);
    let mut widths = vec![461u16, 1000];
    for tier in 1..4 {
        if t_461 < tier && t_1000 >= tier {
            let (mut lo, mut hi) = (461u16, 1000u16);
            while hi - lo > 1 {
                let mid = lo + (hi - lo) / 2;
                if probe_tier(mid) < tier {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            widths.extend([lo.saturating_sub(1).max(461), lo, hi, (hi + 1).min(1000)]);
        }
    }
    widths.sort_unstable();
    widths.dedup();
    for width in widths {
        cx.simulate_resize(size(px(width as f32), px(680.)));
        draw(cx);
        let drawn =
            cx.update(|window, cx| app.update(cx, |app, cx| app.status_line_drawn(window, cx)));
        assert!(kept.contains(&drawn), "at {width}: {drawn:?}");
        let line = cx.debug_bounds("status-line").expect("the status line");
        let need = |cx: &mut VisualTestContext, text: &str| {
            cx.update(|window, _| shaped_width(text, appearance::ui_text(10.), weight, window))
        };
        let drawn_width = need(cx, &drawn);
        assert!(
            drawn == done || drawn_width <= line.size.width + px(0.5),
            "at {width}: {drawn:?}, {drawn_width:?} wide, whole in {line:?}"
        );
        alone |= drawn == done;
        dropped_whole |= drawn == notice && need(cx, &read_as_whole) + px(1.) <= line.size.width;
    }
    assert!(alone, "a narrow line reads \"{done}\" whole");
    assert!(
        dropped_whole,
        "a line with room for the path's head drops the path whole"
    );
    assert_eq!(
        app.read_with(cx, |app, _| app.status.clone()),
        kept[3],
        "the status reads all its parts"
    );
}

/// At an 18 pt interface size the column and inspector minimums grow with
/// the text: in a 461 × 490 half tile History's compact paging stays in
/// the column, the inspector ends at the window's edge, its message
/// toolbar reserves the rows it wraps to above "Changed files", in History
/// and Compare alike, and Changes' filter field, whose text area clips its
/// placeholder, stays inside the window, focused or not.
#[gpui::test]
async fn narrow_large_text_keeps_paging_and_the_inspector_whole(cx: &mut TestAppContext) {
    let (_fixture, app, cx) =
        history_window_from(cx, &history_script(history_paging::PAGE_SIZE + 20, 1)).await;
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    // At 560 px the inspector is wide enough for the labelled Copy
    // message, and Hash, as wide as its copied state, wraps below it; at
    // 461 only their icons fit, side by side on one row.
    for (width, height, compact) in [(461., 490., true), (560., 600., false)] {
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        let toolbar = cx.debug_bounds("history-scope-toolbar").unwrap();
        for selector in ["columns", "history-newest", "history-previous", "load-more"] {
            let control = cx.debug_bounds(selector).unwrap();
            assert!(
                control.left() >= toolbar.left()
                    && control.right() <= toolbar.right()
                    && control.right() <= px(width),
                "{selector} outside the {toolbar:?} column at {width}: {control:?}"
            );
        }
        assert_inspector_whole(cx, width, &format!("History at {width}"));
        let copy = cx.debug_bounds("copy-message").unwrap();
        let hash = cx.debug_bounds("copy-commit").unwrap();
        assert_eq!(
            copy.size.width == appearance::ui_size(28.).ceil(),
            compact,
            "Copy message at {width}: {copy:?}"
        );
        assert_eq!(hash.size == copy.size, compact, "Hash at {width}: {hash:?}");
        if compact {
            assert_eq!(hash.top(), copy.top(), "Hash at {width}: {hash:?}");
        } else {
            assert!(hash.top() > copy.top(), "Hash at {width}: {hash:?}");
        }
    }
    for (selector, name) in [
        ("copy-message", "Copy full commit message"),
        ("copy-commit", "Copy full commit hash"),
    ] {
        assert_eq!(
            COMPACT_NAMES.with(|names| names.borrow().get(selector).copied()),
            Some(name)
        );
    }

    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    for (width, height) in [(461., 490.), (560., 600.)] {
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        assert_inspector_whole(cx, width, &format!("Compare at {width}"));
    }

    cx.simulate_resize(size(px(461.), px(490.)));
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    settle(&app, cx).await;
    for focused in [false, true] {
        if focused {
            cx.update(|window, cx| {
                let filter = app.read(cx).working_filter.clone();
                filter.update(cx, |filter, cx| filter.focus(window, cx));
            });
        }
        draw(cx);
        // The half tile at 18 pt takes the tight form's one row.
        let selection = cx.debug_bounds("working-toolbar").unwrap();
        let (field, text) = cx.read(|cx| {
            let filter = app.read(cx).working_filter.read(cx);
            (filter.input_bounds(), filter.text_bounds().unwrap())
        });
        assert!(
            selection.right() <= px(461.)
                && field.left() >= selection.left()
                && field.right() <= selection.right()
                && within(text, field),
            "focused {focused}: field {field:?}, text {text:?} in {selection:?}"
        );
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The "Changed files" header keeps its count whole inside the inspector
/// the window pins at 18 pt, and its label whole or not at all: in a
/// 461 × 490 half tile, beside a count of 12 or of 3, in History and
/// Compare, the label leaves rather than reading "Change…", the icon and
/// count staying with "Changed files · N" as the count's accessible name,
/// and as the window narrows the label leaves, then the count, never
/// clipping either; wider, the label returns whole.
#[gpui::test]
async fn narrow_large_text_keeps_the_changed_files_count_whole(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &files_script(3, 12)).await;
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    let (gap, inset, whole) = cx.update(|window, _| {
        let rem = window.rem_size();
        (rem * 0.5, rem * 0.75, files_label_width(window))
    });
    let check = |cx: &mut VisualTestContext, width: f32, state: &str| {
        COMPACT_LABELS.with(|labels| labels.borrow_mut().clear());
        cx.simulate_resize(size(px(width), px(490.)));
        draw(cx);
        let header = cx.debug_bounds("changed-files-header").unwrap();
        let files = cx.debug_bounds("commit-inspector-files").unwrap();
        let count = cx.debug_bounds("changed-files-count");
        let label = cx.debug_bounds("changed-files-label");
        // Across the inspector only: the vertical chrome at this height
        // is the compact-chrome task's.
        assert!(
            header.left() >= files.left()
                && header.right() <= files.right()
                && files.right() <= px(width),
            "{state} at {width}: header {header:?} in {files:?}"
        );
        if let Some(count) = count {
            assert!(
                count.left() >= header.left() + inset && count.right() <= header.right() - inset,
                "{state} at {width}: count {count:?} cut in {header:?}"
            );
        }
        if let Some(label) = label {
            let count = count.expect("the label shows only beside the count");
            assert!(
                label.size.width >= whole && label.right() + gap <= count.left(),
                "{state} at {width}: label {label:?} whole ({whole:?}) beside {count:?}"
            );
        }
        // Without its label the count carries the label's words.
        let named =
            COMPACT_LABELS.with(|labels| labels.borrow().get("changed-files-count").cloned());
        let files = cx.read(|cx| app.read(cx).files.len());
        assert_eq!(
            named.map(|name| name.to_string()),
            (count.is_some() && label.is_none()).then(|| format!("Changed files · {files}")),
            "{state} at {width}"
        );
        (label.is_some(), count.is_some())
    };
    for (commit, count) in [(0, "12"), (1, "3")] {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.show_history(window, cx);
                app.select_commit(commit, window, cx);
            })
        });
        settle(&app, cx).await;
        assert_eq!(cx.read(|cx| app.read(cx).files.len().to_string()), count);
        cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
        settle(&app, cx).await;
        assert_eq!(
            check(cx, 461., "Compare"),
            (false, true),
            "Compare, {count} files"
        );
        cx.update(|window, cx| app.update(cx, |app, cx| app.show_history(window, cx)));
        settle(&app, cx).await;
        assert_eq!(
            check(cx, 461., "History"),
            (false, true),
            "History, {count} files"
        );
        let mut probe_pair = |w: u16| -> (bool, bool) {
            cx.simulate_resize(size(px(w as f32), px(490.)));
            draw(cx);
            (
                cx.debug_bounds("changed-files-label").is_some(),
                cx.debug_bounds("changed-files-count").is_some(),
            )
        };
        let p_341 = probe_pair(341);
        let p_721 = probe_pair(721);
        let mut widths = vec![341u16, 461, 721];
        for kind in 0..2 {
            let get = |p: (bool, bool)| if kind == 0 { p.0 } else { p.1 };
            if get(p_341) != get(p_721) {
                let (mut lo, mut hi) = (341u16, 721u16);
                while hi - lo > 1 {
                    let mid = lo + (hi - lo) / 2;
                    if get(probe_pair(mid)) == get(p_341) {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                widths.extend([lo.saturating_sub(2).max(341), lo, hi, (hi + 2).min(721)]);
            }
        }
        widths.sort_unstable();
        widths.dedup();
        let mut shown = Vec::new();
        for width in widths.into_iter().rev() {
            shown.push(check(cx, width as f32, "History"));
        }
        assert!(
            shown
                .windows(2)
                .all(|pair| pair[0].0 >= pair[1].0 && pair[0].1 >= pair[1].1),
            "{count} files: the label and count only leave as the window narrows: {shown:?}"
        );
        assert!(
            shown.contains(&(true, true))
                && shown.contains(&(false, true))
                && shown.contains(&(false, false)),
            "{count} files: the label leaves before the count: {shown:?}"
        );
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// At the default interface size the narrow half tiles keep origin/main's
/// layout: these are the bounds its fixed minimums gave (the rail, a
/// 177 px column and a 240 px inspector at 461 px; a 209 px column at
/// 493 px), measured on origin/main at f695dce, 8 px higher. The page
/// starts at y 199, where it started at 207: the header's profile picker
/// is 28 px tall, as Settings beside it is, so the row of trailing
/// controls the header wraps onto in these windows is 8 px shorter than
/// the 36 px picker made it, and the page below takes those 8 px: the
/// inspector's message panel, at its 45% share of the inspector's
/// height, 3.5 of them, so its file list starts 4.5 px higher. Only
/// the message toolbar differs otherwise: it holds the commit's Actions
/// too, which the labelled Copy message and Hash (as wide as its copied
/// state, the check icon and "Copied") leave no room for on their row, so
/// the three keep only their icons on that one row, Actions at its
/// trailing edge, rather than take a row of the 80 px message area.
#[gpui::test]
async fn default_text_size_keeps_the_narrow_layout(cx: &mut TestAppContext) {
    let (_fixture, app, cx) =
        history_window_from(cx, &history_script(history_paging::PAGE_SIZE + 20, 1)).await;
    let bounds = |x: f32, y: f32, width: f32, height: f32| {
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    };
    // Where the page starts below the tab strip, the wrapped header and
    // the Git action bar.
    let page = 199.;
    for (width, height, column, inspector, files_top) in [
        (461., 490., 177., 222., page + 119.),
        (493., 526., 209., 254., page + 135.5),
    ] {
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        let files_height = height - 26. - files_top;
        let expected = [
            (
                "repository-rail",
                bounds(0., page, 44., height - page - 26.),
            ),
            ("history-scope-toolbar", bounds(44., page, column, 40.)),
            ("columns", bounds(column - 90., page + 5.5, 28., 28.)),
            ("load-more", bounds(column + 6.5, page + 5.5, 28., 28.)),
            (
                "commit-inspector-files",
                bounds(inspector, files_top, 239., files_height),
            ),
            ("commit-message-toolbar", bounds(inspector, page, 239., 34.)),
            ("copy-message", bounds(inspector + 9.5, page + 3., 28., 28.)),
            ("copy-commit", bounds(inspector + 40.5, page + 3., 28., 28.)),
            (
                "commit-recovery-menu",
                bounds(inspector + 201.5, page + 3., 28., 28.),
            ),
            (
                "changed-files-header",
                bounds(inspector, files_top, 238., 36.),
            ),
            (
                "changed-files-count",
                bounds(inspector + 123.5, files_top + 8.5, 16., 19.),
            ),
        ];
        for (selector, expected) in expected {
            assert_eq!(
                cx.debug_bounds(selector),
                Some(expected),
                "{selector} at {width} × {height}"
            );
        }
    }
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    settle(&app, cx).await;
    // The filter, Actions and Refresh share one row so that the file
    // list keeps its heading and first file whole and the composer its
    // title field (`short_working_inspector_keeps_a_whole_file_row_and_
    // whole_controls`); origin/main left the controls 136 px and the list
    // 6 px.
    for (width, height, inspector) in [(461., 490., 221.), (493., 526., 253.)] {
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        assert_eq!(
            cx.debug_bounds("working-toolbar"),
            Some(bounds(inspector, page, 240., 34.)),
            "Changes at {width} × {height}"
        );
        let field = cx.read(|cx| app.read(cx).working_filter.read(cx).input_bounds());
        assert_eq!(
            field,
            bounds(inspector + 20.5, page + 9., 137., 16.),
            "at {width}"
        );
    }
}
